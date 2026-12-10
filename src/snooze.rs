//! Mission snoozing logic, modeled after T3 Code's thread snooze UX.
//!
//! A snoozed mission stays persisted with a `snoozed_until` timestamp. While
//! `now < snoozed_until` the mission is hidden from the active sidebar list and
//! shown in a collapsible "Snoozed" shelf. The sentinel value returned by
//! [`indefinite_snooze_until`] represents "until I explicitly wake it".

use std::collections::HashSet;

use jiff::{
    Timestamp, ZonedDateTime,
    civil::{Date, Weekday},
    tz::TimeZone,
};

/// Maximum snooze duration accepted by the custom duration picker (100 years).
const MAX_CUSTOM_DURATION_SECONDS: i64 = 100 * 365 * 24 * 60 * 60;

/// Sentinel timestamp used for indefinite snoozes (`9999-01-01T00:00:00Z`),
/// chosen comfortably inside `jiff::Timestamp::MAX` across all time zones.
pub fn indefinite_snooze_until() -> Timestamp {
    jiff::civil::date(9999, 1, 1)
        .at(0, 0, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("the indefinite snooze sentinel is always a valid UTC instant")
        .timestamp()
}

/// Returns true when `ts` is at or beyond the indefinite-snooze sentinel.
pub fn is_indefinite_snooze(ts: Timestamp) -> bool {
    ts >= indefinite_snooze_until()
}

/// One entry in the snooze dropdown menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnoozePreset {
    pub id: String,
    pub label: String,
    pub when_label: String,
    pub snoozed_until: Timestamp,
    pub duration_minutes: Option<i64>,
}

/// Resolves the live preset list relative to `now`, sorted soonest-first and
/// deduplicated by wake minute. `Indefinitely` is always appended last.
pub fn resolve_snooze_presets(now: &ZonedDateTime) -> Vec<SnoozePreset> {
    let now_ts = now.timestamp();
    let today = now.date();
    let tz = now.time_zone().clone();
    let mut presets = Vec::with_capacity(6);

    for (id, label, minutes) in [("after:60", "In 1 hour", 60), ("after:180", "In 3 hours", 180)] {
        if let Ok(wake) = Timestamp::from_second(now_ts.as_second().saturating_add(minutes * 60)) {
            presets.push(SnoozePreset {
                id: id.to_string(),
                label: label.to_string(),
                when_label: format_when_label(wake, now, label, DurationKind::Duration),
                snoozed_until: wake,
                duration_minutes: Some(minutes),
            });
        }
    }

    // Local 18:00 today, omitted once it has already passed.
    if let Some(wake) = resolve_wall(today, 18, 0, &tz)
        && wake.timestamp() > now_ts
    {
        presets.push(SnoozePreset {
            id: "at:today:18:00".to_string(),
            label: "This evening".to_string(),
            when_label: format_when_label(wake.timestamp(), now, "This evening", DurationKind::Fixed),
            snoozed_until: wake.timestamp(),
            duration_minutes: None,
        });
    }

    if let Some(tomorrow) = tomorrow_of(today)
        && let Some(wake) = resolve_wall(tomorrow, 9, 0, &tz)
    {
        presets.push(SnoozePreset {
            id: "at:tomorrow:09:00".to_string(),
            label: "Tomorrow".to_string(),
            when_label: format_when_label(
                wake.timestamp(),
                now,
                "Tomorrow",
                DurationKind::Fixed,
            ),
            snoozed_until: wake.timestamp(),
            duration_minutes: None,
        });
    }

    if let Some((wake, days_ahead)) = next_monday_at_nine(today, &tz) {
        let label = if days_ahead == 1 { "Tomorrow" } else { "Next week" };
        presets.push(SnoozePreset {
            id: "at:monday:09:00".to_string(),
            label: label.to_string(),
            when_label: format_when_label(wake.timestamp(), now, label, DurationKind::NextWeek),
            snoozed_until: wake.timestamp(),
            duration_minutes: None,
        });
    }

    presets.sort_by_key(|preset| preset.snoozed_until.as_second().div_euclid(60));
    let mut seen_minutes = HashSet::new();
    presets.retain(|preset| seen_minutes.insert(preset.snoozed_until.as_second().div_euclid(60)));

    presets.push(SnoozePreset {
        id: "indefinite".to_string(),
        label: "Indefinitely".to_string(),
        when_label: String::new(),
        snoozed_until: indefinite_snooze_until(),
        duration_minutes: None,
    });
    presets
}

/// Resolves the concrete wake timestamp when `preset` is clicked at `now`.
///
/// Duration presets restart from the click time. Fixed wall-time presets are
/// returned only while they are still in the future.
pub fn pick_snooze_preset(preset: &SnoozePreset, now: Timestamp) -> Option<Timestamp> {
    if is_indefinite_snooze(preset.snoozed_until) {
        return Some(preset.snoozed_until);
    }
    if let Some(minutes) = preset.duration_minutes {
        let seconds = minutes.saturating_mul(60);
        let wake = Timestamp::from_second(now.as_second().saturating_add(seconds)).ok()?;
        return (wake < indefinite_snooze_until()).then_some(wake);
    }
    (preset.snoozed_until > now).then_some(preset.snoozed_until)
}

/// Short countdown badge shown on snoozed mission cards (`45m`, `2h`, `3d`, `∞`).
pub fn snooze_wake_label(until: Timestamp, now: Timestamp) -> String {
    if is_indefinite_snooze(until) {
        return "∞".to_string();
    }
    if until <= now {
        return "now".to_string();
    }
    let minutes = (until.as_second().div_euclid(60) - now.as_second().div_euclid(60)).max(1) as u64;
    if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 24 * 60 {
        format!("{}h", minutes.div_ceil(60))
    } else {
        format!("{}d", minutes.div_ceil(24 * 60))
    }
}

/// Human-friendly wake summary (`Today at 6:00 PM`, `Mon, Dec 14 at 9:00 AM`, …).
pub fn format_wake_summary(until: Timestamp, now: &ZonedDateTime) -> String {
    if is_indefinite_snooze(until) {
        return "indefinitely".to_string();
    }
    let wake = until.to_zoned_datetime(now.time_zone().clone());
    let time_label = format_local_time_12h(wake.hour(), wake.minute());
    let wake_date = wake.date();
    let today = now.date();
    if wake_date == today {
        return format!("Today at {time_label}");
    }
    if tomorrow_of(today) == Some(wake_date) {
        return format!("Tomorrow at {time_label}");
    }
    let weekday = weekday_short(wake_date.weekday());
    let month = month_short(wake_date.month());
    if wake_date.year() == today.year() {
        format!("{weekday}, {month} {} at {time_label}", wake_date.day())
    } else {
        format!(
            "{weekday}, {month} {}, {} at {time_label}",
            wake_date.day(),
            wake_date.year()
        )
    }
}

/// Full sentence used in tooltips, avoiding the grammatically awkward
/// `"Snoozed until indefinitely"` form.
pub fn format_snoozed_until_phrase(until: Timestamp, now: &ZonedDateTime) -> String {
    if is_indefinite_snooze(until) {
        "Snoozed indefinitely".to_string()
    } else {
        format!("Snoozed until {}", format_wake_summary(until, now))
    }
}

/// Input mode for the custom snooze modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CustomSnoozeMode {
    #[default]
    DateTime,
    Duration,
}

/// Unit selector for the custom duration snooze.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DurationUnit {
    Minutes,
    #[default]
    Hours,
    Days,
}

impl DurationUnit {
    pub fn seconds(self) -> f64 {
        match self {
            Self::Minutes => 60.0,
            Self::Hours => 3600.0,
            Self::Days => 86_400.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Minutes => "Minutes",
            Self::Hours => "Hours",
            Self::Days => "Days",
        }
    }
}

/// Parses a positive fractional amount and resolves `now + duration`.
pub fn resolve_custom_duration(
    amount_str: &str,
    unit: DurationUnit,
    now: Timestamp,
) -> Result<Timestamp, &'static str> {
    let amount: f64 = amount_str
        .trim()
        .parse()
        .map_err(|_| "Enter a number greater than zero.")?;
    if !amount.is_finite() || amount <= 0.0 {
        return Err("Enter a number greater than zero.");
    }
    let seconds = (amount * unit.seconds()).round();
    if !seconds.is_finite() || seconds < 1.0 || seconds > MAX_CUSTOM_DURATION_SECONDS as f64 {
        return Err("Snooze duration is too long.");
    }
    let target = now.as_second().saturating_add(seconds as i64);
    if target >= indefinite_snooze_until().as_second() {
        return Err("Snooze duration is too long.");
    }
    Timestamp::from_second(target).map_err(|_| "Snooze duration is too long.")
}

/// Parses a `YYYY-MM-DD` date plus an `HH:MM` or `h:mm AM/PM` time and resolves
/// it in the local time zone, rejecting past or non-existent (DST gap) times.
pub fn resolve_custom_date_time(
    date_str: &str,
    time_str: &str,
    now: &ZonedDateTime,
) -> Result<Timestamp, &'static str> {
    let date: Date = date_str
        .trim()
        .parse()
        .map_err(|_| "Enter a valid date (YYYY-MM-DD).")?;
    let (hour, minute) =
        parse_time_input(time_str).ok_or("Enter a valid time (HH:MM or h:mm AM/PM).")?;

    let requested = date.at(hour, minute, 0, 0);
    let wake = requested
        .to_zoned_datetime(now.time_zone().clone())
        .map_err(|_| "That time does not exist in your time zone.")?;
    // Spring-forward DST gaps get silently shifted; reject when the resolved
    // wall clock no longer matches what the user asked for.
    if wake.date() != date || wake.hour() != hour || wake.minute() != minute {
        return Err("That time does not exist in your time zone.");
    }

    let wake_ts = wake.timestamp();
    if wake_ts <= now.timestamp() {
        return Err("Choose a date and time in the future.");
    }
    if wake_ts >= indefinite_snooze_until() {
        return Err("That date is too far in the future.");
    }
    Ok(wake_ts)
}

/// Defaults for the custom date/time inputs: `now + 1 hour` in local time.
pub fn default_custom_date_time(now: &ZonedDateTime) -> (String, String) {
    let wake = Timestamp::from_second(now.timestamp().as_second().saturating_add(3_600))
        .unwrap_or(now.timestamp())
        .to_zoned_datetime(now.time_zone().clone());
    let date = wake.date();
    (
        format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day()),
        format!("{:02}:{:02}", wake.hour(), wake.minute()),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DurationKind {
    Duration,
    Fixed,
    NextWeek,
}

fn format_when_label(
    wake: Timestamp,
    now: &ZonedDateTime,
    label: &str,
    kind: DurationKind,
) -> String {
    let wake = wake.to_zoned_datetime(now.time_zone().clone());
    let time_label = format_local_time_12h(wake.hour(), wake.minute());
    let names_day = matches!(label, "This evening" | "Tomorrow");
    let prepend_weekday =
        !names_day && matches!(kind, DurationKind::Duration | DurationKind::NextWeek);
    if prepend_weekday && wake.date() != now.date() {
        format!("{} {time_label}", weekday_short(wake.date().weekday()))
    } else {
        time_label
    }
}

fn resolve_wall(date: Date, hour: i8, minute: i8, tz: &TimeZone) -> Option<ZonedDateTime> {
    date.at(hour, minute, 0, 0)
        .to_zoned_datetime(tz.clone())
        .ok()
}

fn tomorrow_of(date: Date) -> Option<Date> {
    date.tomorrow().ok()
}

fn next_monday_at_nine(today: Date, tz: &TimeZone) -> Option<(ZonedDateTime, i64)> {
    let days_since_monday = i64::from(today.weekday().to_monday_zero_offset());
    let days_ahead = 7 - days_since_monday;
    let target = today
        .checked_add(jiff::Span::new().days(days_ahead))
        .ok()?;
    resolve_wall(target, 9, 0, tz).map(|wake| (wake, days_ahead))
}

fn format_local_time_12h(hour: i8, minute: i8) -> String {
    let hour = hour.rem_euclid(24);
    let (display_hour, meridiem) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    format!("{display_hour}:{minute:02} {meridiem}")
}

fn weekday_short(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

fn month_short(month: i8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "???",
    }
}

/// Accepts `HH:MM` / `H:MM` (24-hour) and optional `h:mm AM/PM` (case-insensitive).
fn parse_time_input(raw: &str) -> Option<(i8, i8)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (body, meridiem) = if let Some(body) = lower.strip_suffix("am") {
        (body.trim(), Some(false))
    } else if let Some(body) = lower.strip_suffix("pm") {
        (body.trim(), Some(true))
    } else {
        (trimmed, None)
    };

    let mut parts = body.split(':');
    let hour_raw: i32 = parts.next()?.trim().parse().ok()?;
    let minute_raw: i32 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if !(0..=59).contains(&minute_raw) {
        return None;
    }

    let hour24 = if let Some(pm) = meridiem {
        if !(1..=12).contains(&hour_raw) {
            return None;
        }
        if hour_raw == 12 {
            if pm { 12 } else { 0 }
        } else if pm {
            hour_raw + 12
        } else {
            hour_raw
        }
    } else {
        if !(0..=23).contains(&hour_raw) {
            return None;
        }
        hour_raw
    };
    Some((hour24 as i8, minute_raw as i8))
}
