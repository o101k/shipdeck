//! Search all passes without changing their read state. Tasks owns review and follow-up.
use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

use egui::{Label, Margin, RichText, ScrollArea, Ui};
use uuid::Uuid;

use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::theme::{ThemeTokens, semibold_family};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, claim_form_entry_focus,
    enhance_standard_focus, interactive_card, section_card,
};
use crate::model::{AgentReport, Mission, ReportVerdict};
use crate::storage::AppData;

type Destination = (Uuid, Uuid);

#[derive(Clone, Copy)]
struct Row {
    task: usize,
    report: usize,
    destination: Destination,
}

#[derive(Default)]
pub struct ReportsState {
    query: String,
    unread_only: bool,
    source: Option<SystemTime>,
    counts: Option<(usize, usize, usize)>,
    index: Vec<(Row, String)>,
    rows: Vec<Row>,
    selected: usize,
    revision: u64,
    scroll_offset: f32,
    copied_until: f64,
}

impl ReportsState {
    pub(crate) fn find_revision(&self) -> u64 {
        self.revision
    }

    // Task edits happen outside this view. Invalidate on entry and on an external
    // store replacement, including an edit with no change in report count.
    pub(crate) fn invalidate(&mut self) {
        self.counts = None;
        self.index.clear();
    }

    pub(crate) fn sync_source(&mut self, source: Option<SystemTime>) {
        if self.source != source {
            self.source = source;
            self.invalidate();
        }
    }

    fn refresh(&mut self, data: &AppData, filter_changed: bool) -> bool {
        // The inbox can append reports in memory before a disk write.
        let counts = (
            data.missions.len(),
            data.missions.iter().map(|m| m.reports.len()).sum(),
            data.missions
                .iter()
                .filter(|m| m.has_unread_reports && !m.reports.is_empty())
                .count(),
        );
        if !filter_changed && self.counts == Some(counts) {
            return false;
        }
        let previous = self.rows.get(self.selected).map(|row| row.destination);
        if self.counts != Some(counts) {
            self.counts = Some(counts);
            self.index.clear();
            for (task, mission) in data.missions.iter().enumerate() {
                for (report, item) in mission.reports.iter().enumerate() {
                    let row = Row {
                        task,
                        report,
                        destination: (mission.id, item.id),
                    };
                    self.index.push((row, String::new()));
                }
            }
            self.index.sort_by_key(|(row, _)| {
                let m = &data.missions[row.task];
                std::cmp::Reverse((
                    m.has_unread_reports,
                    m.reports[row.report].created_at,
                    row.report,
                ))
            });
        }

        self.rows.clear();
        let query = self.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        for (row, text) in &mut self.index {
            let mission = &data.missions[row.task];
            // Build case-folded text only during a search, once per report
            // rather than once per keystroke. Release it when the filter clears.
            if terms.is_empty() {
                *text = String::new();
            }
            if self.unread_only && !mission.has_unread_reports {
                continue;
            }
            if !terms.is_empty() && text.is_empty() {
                *text = report_text(data, mission, &mission.reports[row.report]).to_lowercase();
            }
            if terms.iter().all(|term| text.contains(term)) {
                self.rows.push(*row);
            }
        }
        self.selected = if filter_changed {
            0
        } else {
            self.rows
                .iter()
                .position(|row| Some(row.destination) == previous)
                .unwrap_or(0)
        };
        self.changed();
        true
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.copied_until = 0.0;
    }
}

fn context(data: &AppData, m: &Mission) -> String {
    let pass = m.effective_pass_number();
    let repo = m
        .resolve_repo(&data.repos)
        .map(|r| r.name.trim())
        .filter(|name| !name.is_empty())
        .or_else(|| m.attached_repo_display_name());
    match repo {
        Some(name) => format!("Pass {pass} · {name}"),
        None => format!("Pass {pass}"),
    }
}

fn agent(report: &AgentReport) -> &str {
    match report.agent.trim() {
        "" => "Agent",
        name => name,
    }
}

// The search surface and clipboard contain exactly what the preview shows.
// Do not pull in the brief, local checkout paths, task notes or unrelated passes.
fn report_text(data: &AppData, m: &Mission, report: &AgentReport) -> String {
    let mut text = format!(
        "{}\n{} · {} · {}",
        m.display_label(&data.playbooks, "Task"),
        context(data, m),
        agent(report),
        report.verdict.label()
    );
    for value in [&m.branch, &m.pr_ref] {
        if !value.trim().is_empty() {
            let _ = write!(text, "\n{}", value.trim());
        }
    }
    if !report.summary.trim().is_empty() {
        let _ = write!(text, "\n\n{}", report.summary.trim());
    }
    for finding in &report.findings {
        let _ = write!(
            text,
            "\n\n[{}] {}",
            finding.severity.label(),
            finding.title.trim()
        );
        if let Some(file) = finding
            .file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = write!(text, "\n{file}");
            if let Some(line) = finding.line {
                let _ = write!(text, ":{line}");
            }
        }
        if !finding.details.trim().is_empty() {
            let _ = write!(text, "\n{}", finding.details.trim());
        }
    }
    if !report.suggested_verifications.is_empty() {
        text.push_str("\n\nSuggested checks");
        for suggestion in &report.suggested_verifications {
            let _ = write!(text, "\n- {}", suggestion.check);
            if let Some(old) = &suggestion.replaces {
                let _ = write!(text, " (replaces {old})");
            }
        }
    }
    text
}

pub fn render_reports(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut ReportsState,
    data: &AppData,
) -> Option<Destination> {
    let mut open = None;
    let mut enter = false;
    let mut delta: isize = 0;
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Reports").size(20.0).family(semibold_family()));
        let id = ui.make_persistent_id("report_search");
        if ui.memory(|m| m.has_focus(id)) {
            ui.input_mut(|i| {
                enter = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    delta = 1;
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    delta = -1;
                }
            });
        }
        let search = ui.add(egui::TextEdit::singleline(&mut state.query)
            .id(id)
            .hint_text("Search by task, repo, PR, agent or finding…")
            .margin(Margin::symmetric(10, 6))
            .desired_width((ui.available_width() - 240.0).clamp(160.0, 520.0)))
            .accessible_name("Search reports");
        enhance_standard_focus(ui, &search, 6, tokens);
        claim_form_entry_focus(ui, &search);
        changed = search.changed();
        if ui.add(StyledButton::new(tokens, "Unread passes", ButtonTone::Secondary)
            .selected(state.unread_only))
            .on_hover_text("Show all reports on passes with unread reports. Opening the pass in Tasks marks it read.")
            .clicked() {
            state.unread_only = !state.unread_only;
            changed = true;
        }
        if (!state.query.is_empty() || state.unread_only) &&
            ui.add(StyledButton::new(tokens, "Clear", ButtonTone::Ghost)).clicked() {
            state.query.clear();
            state.unread_only = false;
            search.request_focus();
            changed = true;
        }
    });
    let mut reveal = state.refresh(data, changed);
    let count = state.rows.len();
    if count == 0 {
        ui.add_space(10.0);
        ui.label(if state.counts.is_some_and(|(_, total, _)| total == 0) {
            "No reports yet. Log a report in Tasks or include report-back in your next brief."
        } else if state.unread_only && state.query.trim().is_empty() {
            "No passes with unread reports."
        } else {
            "No matching reports. Clear the filters or try fewer words."
        });
        return None;
    }
    if delta != 0 {
        state.selected = state.selected.saturating_add_signed(delta).min(count - 1);
        state.changed();
        reveal = true;
    }
    if enter {
        return Some(state.rows[state.selected].destination);
    }

    ui.label(
        RichText::new(format!(
            "{count} {} · Unread passes first · ↑ ↓ to preview · Enter to open",
            if count == 1 { "report" } else { "reports" }
        ))
        .size(12.0)
        .color(tokens.text_secondary),
    );
    ui.add_space(4.0);
    if ui.available_width() >= 680.0 {
        ui.columns_const(|[left, right]| {
            open = report_list(left, tokens, state, data, reveal);
            if preview(right, tokens, state, data) {
                open = Some(state.rows[state.selected].destination);
            }
        });
    } else {
        let height = ui.available_height() * 0.4;
        ui.scope(|ui| {
            ui.set_max_height(height);
            open = report_list(ui, tokens, state, data, reveal);
        });
        if preview(ui, tokens, state, data) {
            open = Some(state.rows[state.selected].destination);
        }
    }
    open
}

fn report_list(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut ReportsState,
    data: &AppData,
    reveal: bool,
) -> Option<Destination> {
    const HEIGHT: f32 = 78.0;
    let stride = HEIGHT + ui.spacing().item_spacing.y;
    let mut scroll = ScrollArea::vertical()
        .id_salt("report_list")
        .auto_shrink([false, false]);
    if reveal {
        let top = state.selected as f32 * stride;
        let bottom = top + HEIGHT;
        scroll = scroll.vertical_scroll_offset(
            state
                .scroll_offset
                .min(top)
                .max(bottom - ui.available_height()),
        );
    }
    let mut open = None;
    let out = scroll.show_rows(ui, HEIGHT, state.rows.len(), |ui, visible| {
        for index in visible {
            let row = state.rows[index];
            let m = &data.missions[row.task];
            let r = &m.reports[row.report];
            let title = m.display_label(&data.playbooks, "Task");
            let detail = format!("{} · {}", context(data, m), agent(r));
            ui.push_id(row.destination, |ui| {
                ui.horizontal(|ui| {
                    let size = egui::vec2(ui.available_width() - 42.0, HEIGHT);
                    ui.allocate_ui_with_layout(
                        size,
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let style = InteractiveCardStyle::new(tokens.accent_sky)
                                .inner_margin(Margin::symmetric(10, 7))
                                .selected_stroke_width(1.0)
                                .selected(state.selected == index);
                            let resp = interactive_card(
                                ui,
                                tokens,
                                style,
                                &format!("Preview {title}, {detail}"),
                                |ui| {
                                    ui.set_min_height(HEIGHT - 16.0);
                                    row_labels(
                                        ui,
                                        tokens,
                                        m.has_unread_reports,
                                        r,
                                        &title,
                                        &detail,
                                    );
                                },
                            );
                            if resp.clicked() {
                                state.selected = index;
                                state.changed();
                            }
                        },
                    );
                    if ui
                        .add(
                            StyledButton::icon(tokens, UiIcon::arrow_right(), ButtonTone::Ghost)
                                .min_size(egui::vec2(32.0, 32.0))
                                .padding(egui::vec2(4.0, 4.0))
                                .accessible_label(format!("Open {title}, {detail} in Tasks")),
                        )
                        .on_hover_text("Open this report in Tasks")
                        .clicked()
                    {
                        open = Some(row.destination);
                    }
                });
            });
        }
    });
    state.scroll_offset = out.state.clamped_offset().y;
    open
}

fn row_labels(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    unread: bool,
    r: &AgentReport,
    title: &str,
    detail: &str,
) {
    let accent = match r.verdict {
        ReportVerdict::Approve => tokens.accent_mint,
        ReportVerdict::RequestChanges => tokens.accent_amber,
        ReportVerdict::Blocked => tokens.accent_coral,
        ReportVerdict::Comment => tokens.accent_sky,
    };

    let muted = |text: &str| {
        Label::new(RichText::new(text).size(12.0).color(tokens.text_secondary))
            .selectable(false)
            .truncate()
    };
    ui.horizontal(|ui| {
        if unread {
            badge_pill(ui, "Unread pass", tokens.accent_sky);
        }
        ui.label(
            RichText::new(r.verdict.short_label())
                .size(12.0)
                .color(accent),
        );
        ui.add(muted(detail));
    });
    ui.add(
        Label::new(RichText::new(title).strong())
            .selectable(false)
            .truncate(),
    );
    let summary = r
        .summary
        .trim()
        .lines()
        .next()
        .or_else(|| r.findings.first().map(|f| f.title.as_str()))
        .unwrap_or("No summary");
    ui.add(muted(summary));
}

fn preview(ui: &mut Ui, tokens: &ThemeTokens, state: &mut ReportsState, data: &AppData) -> bool {
    let row = state.rows[state.selected];
    let m = &data.missions[row.task];
    let r = &m.reports[row.report];
    let text = report_text(data, m, r);
    let mut open = false;
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            open = ui
                .add(StyledButton::new(
                    tokens,
                    "Open in Tasks",
                    ButtonTone::Primary,
                ))
                .clicked();
            let now = ui.input(|i| i.time);
            let label = if now < state.copied_until {
                "Copied"
            } else {
                "Copy report"
            };
            if ui
                .add(
                    StyledButton::new(tokens, label, ButtonTone::Secondary)
                        .accessible_label("Copy report"),
                )
                .clicked()
            {
                ui.ctx().copy_text(text.clone());
                state.copied_until = now + 1.5;
                ui.ctx().request_repaint_after(Duration::from_millis(1500));
            }
            let local = r.created_at.to_zoned_datetime(jiff::tz::TimeZone::system());
            ui.label(
                RichText::new(local.strftime("%Y-%m-%d %H:%M").to_string())
                    .size(11.5)
                    .color(tokens.text_secondary),
            );
        });
        ui.separator();
        searchable_scroll_area(
            ScrollArea::vertical()
                .id_salt(("report_preview", row.destination))
                .auto_shrink([false, false]),
            ui,
            "report_preview",
            FindAxis::Vertical,
            |ui| {
                let (title, body) = text.split_once('\n').unwrap_or((&text, ""));
                ui.add(Label::new(RichText::new(title).size(16.0).strong()).wrap());
                ui.add(Label::new(body).selectable(true).wrap());
            },
        );
    });
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        FindingSeverity, RepoProfile, ReportFinding, ThemeMode, VerificationSuggestion,
    };
    use egui_kittest::{Harness, kittest::Queryable};

    fn fixture() -> AppData {
        let repo = RepoProfile {
            name: "Billing".into(),
            ..Default::default()
        };
        let report = AgentReport {
            agent: "Claude".into(),
            verdict: ReportVerdict::RequestChanges,
            summary: "Retry fails".into(),
            findings: vec![ReportFinding {
                title: "Duplicate row".into(),
                severity: FindingSeverity::Major,
                file: Some("db.rs".into()),
                line: Some(42),
                details: "After résumé import".into(),
            }],
            suggested_verifications: vec![VerificationSuggestion {
                check: "Verify idempotence".into(),
                replaces: Some("Smoke".into()),
            }],
            ..Default::default()
        };
        let task = Mission {
            title: "Receipts".into(),
            repo_id: Some(repo.id),
            pr_ref: "PR-129".into(),
            branch: "feat/retry".into(),
            has_unread_reports: true,
            reports: vec![report, AgentReport::default()],
            notes: "Private notes".into(),
            worktree_path: Some("/private/path".into()),
            ..Default::default()
        };
        let next = Mission {
            title: task.title.clone(),
            series_id: Some(task.id),
            pass_number: 2,
            reports: vec![AgentReport::default()],
            ..Default::default()
        };
        AppData {
            missions: vec![next, task],
            repos: vec![repo],
            ..Default::default()
        }
    }

    #[test]
    fn preserves_exact_report_on_live_updates_and_invalidates_on_replacement() {
        let mut data = fixture();
        let mut state = ReportsState::default();
        let key = (data.missions[1].id, data.missions[1].reports[0].id);
        assert!(state.refresh(&data, false));
        assert_eq!(state.rows[1].destination, key);
        assert_eq!(state.rows[2].task, 0);
        assert!(!state.refresh(&data, false));
        state.selected = 1;
        data.missions[1].reports.push(AgentReport::default());
        assert!(state.refresh(&data, false));
        assert_eq!(state.rows[state.selected].destination, key);
        state.unread_only = true;
        state.refresh(&data, true);
        assert_eq!(state.rows.len(), 3);
        state.query = "BILLING claude retry 129 résumé db.rs:42 major idempotence".into();
        state.refresh(&data, true);
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].destination, key);
        data.missions[1].reports[0] = AgentReport::default();
        state.sync_source(Some(SystemTime::UNIX_EPOCH));
        assert!(state.refresh(&data, false));
        assert!(state.rows.is_empty());
    }

    #[test]
    fn preview_copy_and_keyboard_open_keep_pass_association() {
        let data = fixture();
        let task = &data.missions[1];
        let key = (task.id, task.reports[0].id);
        let mut h = Harness::builder()
            .with_size(egui::vec2(980.0, 620.0))
            .with_accessibility_check(true)
            .build_ui_state(
                move |ui, (state, opened)| {
                    let tokens = super::super::theme::apply_theme(ui.ctx(), ThemeMode::Dark);
                    if let Some(destination) = render_reports(ui, &tokens, state, &data) {
                        *opened = Some(destination);
                    }
                },
                (ReportsState::default(), None),
            );
        h.run();
        h.get_by_label("Search reports").click();
        h.run();
        h.key_press(egui::Key::ArrowDown);
        h.run();
        let state = &h.state().0;
        assert_eq!(state.rows[state.selected].destination, key);
        h.get_by_label("Copy report").click();
        let mut copied = String::new();
        for _ in 0..4 {
            h.step();
            for command in &h.output().platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    copied.clone_from(text);
                }
            }
        }
        for value in [
            "Receipts",
            "Pass 1",
            "Billing",
            "Claude",
            "Retry fails",
            "db.rs:42",
            "After résumé import",
            "Verify idempotence (replaces Smoke)",
        ] {
            assert!(copied.contains(value), "{copied:?} missing {value}");
        }
        assert!(!copied.contains("Private notes") && !copied.contains("/private/path"));
        assert!(h.state().1.is_none());
        h.get_by_label("Search reports").click();
        h.run();
        h.input_mut()
            .events
            .push(egui::Event::Text("Claude db.rs".into()));
        h.run();
        assert_eq!(h.state().0.rows.len(), 1);
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.state().1, Some(key));
    }

    #[test]
    fn long_history_virtualizes_rows_and_opens_a_different_report_directly() {
        let mut data = fixture();
        data.missions.truncate(1);
        let m = &mut data.missions[0];
        m.reports = (0..1000)
            .map(|i| AgentReport {
                agent: format!("Agent {i}"),
                ..Default::default()
            })
            .collect();
        let key = (m.id, m.reports[998].id);
        let mut h = Harness::builder()
            .with_size(egui::vec2(475.0, 720.0))
            .with_context_setup(crate::ui::theme::install_fonts)
            .with_accessibility_check(true)
            .build_ui_state(
                move |ui, (state, opened)| {
                    if let Some(key) = render_reports(ui, &ThemeTokens::light(), state, &data) {
                        *opened = Some(key);
                    }
                },
                (ReportsState::default(), None),
            );
        h.run();
        assert_eq!(h.state().0.rows.len(), 1000);
        let visible = h.query_all_by_label_contains("Preview Receipts").count();
        assert!((2..=6).contains(&visible), "{visible} visible");
        let direct = h.get_by_label("Open Receipts, Pass 2 · Agent 998 in Tasks");
        assert!(direct.rect().right() <= 475.0);
        assert!(h.get_by_label("Copy report").rect().bottom() <= 720.0);
        direct.click();
        h.run();
        assert_eq!(h.state().1, Some(key));
    }

    #[test]
    #[ignore = "manual timing on synthetic report history"]
    fn profile_report_search() {
        use std::time::Instant;
        let mut data = AppData::default();
        let mut state = ReportsState::default();
        for n in 0..1000 {
            let mut task = Mission {
                title: format!("Task {n}"),
                branch: "work/PR-1234".into(),
                has_unread_reports: n % 5 == 0,
                ..Default::default()
            };
            for j in 0..2 {
                task.reports.push(AgentReport {
                    agent: if j == 0 { "Claude" } else { "Codex" }.into(),
                    summary: "Checked import flow. Passed smoke tests, skipped production checks. "
                        .repeat(5),
                    findings: vec![
                        ReportFinding {
                            file: Some("src/billing.rs".into()),
                            line: Some(42),
                            title: "Incorrect tax rounding".into(),
                            details: "Round to closest cent for negative amounts. ".repeat(3),
                            ..Default::default()
                        };
                        2
                    ],
                    ..Default::default()
                });
            }
            data.missions.push(task);
        }
        for query in ["", "c", "codex 1234 billing.rs"] {
            state.query = query.into();
            let mut samples = vec![];
            for _ in 0..21 {
                if query.is_empty() {
                    state.invalidate();
                }
                let start = Instant::now();
                state.refresh(&data, true);
                samples.push(start.elapsed());
            }
            eprintln!("first {:?}", samples[0]);
            samples.sort();
            eprintln!(
                "query {query:?} matched {} median {:?} p90 {:?}",
                state.rows.len(),
                samples[10],
                samples[18]
            );
        }
        let start = Instant::now();
        for _ in 0..1000 {
            assert!(!state.refresh(&data, false));
        }
        eprintln!("idle average {:?}", start.elapsed() / 1000);
    }
}
