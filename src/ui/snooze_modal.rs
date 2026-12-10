use egui::{CornerRadius, Frame, Margin, Modifiers, Order, RichText, Shadow, Stroke};
use jiff::{Timestamp, ZonedDateTime};
use uuid::Uuid;

use crate::snooze::{
    CustomSnoozeMode, DurationUnit, default_custom_date_time, format_wake_summary,
    resolve_custom_date_time, resolve_custom_duration,
};

use super::motion::{DURATION_MEDIUM, entrance_progress};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, enhance_standard_focus, handle_horizontal_group_arrows,
    restore_focus_id, right_aligned_horizontal, set_keyboard_focus_visible,
};

#[derive(Debug, Clone)]
pub struct CustomSnoozeRequest {
    pub mission_id: Uuid,
    pub mission_title: String,
    pub restore_focus: Option<egui::Id>,
}

#[derive(Debug, Clone)]
pub enum CustomSnoozeOutcome {
    Confirmed {
        mission_id: Uuid,
        snoozed_until: Timestamp,
    },
    Cancelled,
}

#[derive(Default)]
pub struct CustomSnoozeModalState {
    pending: Option<CustomSnoozeRequest>,
    pub mode: CustomSnoozeMode,
    pub date_input: String,
    pub time_input: String,
    pub duration_amount: String,
    pub duration_unit: DurationUnit,
    pub error: Option<String>,
    just_opened: bool,
    open_generation: u64,
}

impl CustomSnoozeModalState {
    pub fn is_open(&self) -> bool {
        self.pending.is_some()
    }

    pub fn open(&mut self, request: CustomSnoozeRequest) {
        let (date_input, time_input) = default_custom_date_time(&ZonedDateTime::now());
        self.pending = Some(request);
        self.mode = CustomSnoozeMode::DateTime;
        self.date_input = date_input;
        self.time_input = time_input;
        self.duration_amount = "2".to_string();
        self.duration_unit = DurationUnit::Hours;
        self.error = None;
        self.just_opened = true;
        self.open_generation = self.open_generation.wrapping_add(1);
    }

    pub fn close(&mut self) -> Option<CustomSnoozeRequest> {
        self.just_opened = false;
        self.error = None;
        self.pending.take()
    }
}

/// Renders the custom snooze modal when open.
///
/// `Escape`, `Cancel`, or clicking outside dismisses it and restores keyboard
/// focus to the clock trigger that opened it.
pub fn render_custom_snooze_modal(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    state: &mut CustomSnoozeModalState,
) -> Option<CustomSnoozeOutcome> {
    let req = state.pending.clone()?;
    let now = ZonedDateTime::now();
    let now_ts = now.timestamp();

    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape));
    if esc_pressed {
        let dismissed = state.close();
        restore_after_close(ctx, dismissed.as_ref());
        return Some(CustomSnoozeOutcome::Cancelled);
    }

    let modal_id = egui::Id::unique("shipdeck_custom_snooze_modal");
    let open_t = entrance_progress(
        ctx,
        egui::Id::unique(("custom_snooze_modal_enter", state.open_generation)),
        DURATION_MEDIUM,
    );

    let backdrop_alpha = (150.0 * open_t).round() as u8;
    let y_offset = (1.0 - open_t) * 14.0;
    let shadow_alpha = ((if tokens.is_dark { 150.0 } else { 60.0 }) * open_t).round() as u8;

    let mut cancel_clicked = false;
    let mut submit_clicked = false;
    let mut date_id = None;
    let mut time_id = None;
    let mut duration_id = None;
    let mut date_time_mode_id = None;
    let mut duration_mode_id = None;
    let mut unit_ids: Vec<(egui::Id, bool)> = Vec::with_capacity(3);

    let modal_resp = egui::Modal::new(modal_id)
        .area(
            egui::Area::new(modal_id)
                .kind(egui::UiKind::Modal)
                .order(Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, y_offset)),
        )
        .backdrop_color(color_with_alpha(egui::Color32::BLACK, backdrop_alpha))
        .frame(
            Frame::new()
                .fill(color_with_alpha(
                    tokens.bg_surface,
                    (255.0 * open_t).round() as u8,
                ))
                .stroke(Stroke::new(
                    1.5,
                    color_with_alpha(tokens.accent_amber, (215.0 * open_t).round() as u8),
                ))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(18))
                .shadow(Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: color_with_alpha(egui::Color32::BLACK, shadow_alpha),
                }),
        )
        .show(ctx, |ui| {
            if open_t < 0.999 {
                ui.multiply_opacity(open_t.clamp(0.05, 1.0));
            }
            ui.set_width(390.0);

            ui.label(
                RichText::new("Custom snooze")
                    .size(16.0)
                    .family(semibold_family())
                    .color(tokens.text_primary),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new("Choose when this mission returns to your active list.")
                        .size(12.0)
                        .color(tokens.text_secondary),
                )
                .wrap(),
            );

            if !req.mission_title.trim().is_empty() {
                ui.add_space(10.0);
                Frame::new()
                    .fill(tokens.bg_input)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                RichText::new(req.mission_title.trim())
                                    .size(12.5)
                                    .strong()
                                    .color(tokens.text_primary),
                            )
                            .wrap(),
                        );
                    });
            }

            ui.add_space(12.0);

            // Mode segmented toggle.
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let half = (ui.available_width() - 3.0) * 0.5;
                        let date_time_resp = ui.add(
                            StyledButton::new(tokens, "Date & time", ButtonTone::Ghost)
                                .font_size(12.0)
                                .selected(state.mode == CustomSnoozeMode::DateTime)
                                .selected_accent(tokens.accent_amber)
                                .corner_radius(7)
                                .min_size(egui::vec2(half.max(60.0), 28.0)),
                        );
                        date_time_mode_id = Some(date_time_resp.id);
                        if date_time_resp.clicked() {
                            state.mode = CustomSnoozeMode::DateTime;
                            state.error = None;
                        }

                        let duration_resp = ui.add(
                            StyledButton::new(tokens, "Duration", ButtonTone::Ghost)
                                .font_size(12.0)
                                .selected(state.mode == CustomSnoozeMode::Duration)
                                .selected_accent(tokens.accent_amber)
                                .corner_radius(7)
                                .min_size(egui::vec2(half.max(60.0), 28.0)),
                        );
                        duration_mode_id = Some(duration_resp.id);
                        if duration_resp.clicked() {
                            state.mode = CustomSnoozeMode::Duration;
                            state.error = None;
                        }

                        if let (Some(a), Some(b)) = (date_time_mode_id, duration_mode_id) {
                            handle_horizontal_group_arrows(ui, &[(a, true), (b, true)]);
                        }
                    });
                });

            ui.add_space(12.0);

            match state.mode {
                CustomSnoozeMode::DateTime => {
                    ui.columns(2, |cols| {
                        let date_resp = render_labeled_input(
                            &mut cols[0],
                            tokens,
                            "Date (YYYY-MM-DD)",
                            "Date",
                            "YYYY-MM-DD",
                            &mut state.date_input,
                            ("custom_snooze_date", req.mission_id),
                            f32::INFINITY,
                        );
                        date_id = Some(date_resp.id);
                        if date_resp.changed() {
                            state.error = None;
                        }
                        if state.just_opened {
                            date_resp.request_focus();
                            state.just_opened = false;
                        }
                        if date_resp.lost_focus()
                            && cols[0].input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            submit_clicked = true;
                        }

                        let time_resp = render_labeled_input(
                            &mut cols[1],
                            tokens,
                            "Time (HH:MM)",
                            "Time",
                            "14:30 or 2:30 PM",
                            &mut state.time_input,
                            ("custom_snooze_time", req.mission_id),
                            f32::INFINITY,
                        );
                        time_id = Some(time_resp.id);
                        if time_resp.changed() {
                            state.error = None;
                        }
                        if time_resp.lost_focus()
                            && cols[1].input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            submit_clicked = true;
                        }
                    });

                    ui.add_space(8.0);
                    render_preview_line(
                        ui,
                        tokens,
                        resolve_custom_date_time(&state.date_input, &state.time_input, &now).ok(),
                        &now,
                        "Example: 2026-12-10 and 14:30 (or 2:30 PM)",
                    );
                }
                CustomSnoozeMode::Duration => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.vertical(|ui| {
                            ui.set_width(120.0);
                            let amount_resp = render_labeled_input(
                                ui,
                                tokens,
                                "Snooze for",
                                "Snooze duration amount",
                                "2",
                                &mut state.duration_amount,
                                ("custom_snooze_amount", req.mission_id),
                                120.0,
                            );
                            duration_id = Some(amount_resp.id);
                            if amount_resp.changed() {
                                state.error = None;
                            }
                            if amount_resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                submit_clicked = true;
                            }
                        });

                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Unit")
                                    .size(11.0)
                                    .strong()
                                    .color(tokens.text_muted),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for unit in [
                                    DurationUnit::Minutes,
                                    DurationUnit::Hours,
                                    DurationUnit::Days,
                                ] {
                                    let resp = ui.add(
                                        StyledButton::new(
                                            tokens,
                                            unit.label(),
                                            ButtonTone::Ghost,
                                        )
                                        .font_size(11.0)
                                        .selected(state.duration_unit == unit)
                                        .selected_accent(tokens.accent_amber)
                                        .corner_radius(6)
                                        .padding(egui::vec2(7.0, 3.0)),
                                    );
                                    unit_ids.push((resp.id, resp.enabled()));
                                    if resp.clicked() {
                                        state.duration_unit = unit;
                                        state.error = None;
                                    }
                                }
                                if !unit_ids.is_empty() {
                                    handle_horizontal_group_arrows(ui, &unit_ids);
                                }
                            });
                        });
                    });

                    ui.add_space(8.0);
                    let preview = resolve_custom_duration(
                        &state.duration_amount,
                        state.duration_unit,
                        now_ts,
                    )
                    .ok();
                    render_preview_line(ui, tokens, preview, &now, "Example: 2 Hours");
                }
            }

            if let Some(msg) = &state.error {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(msg)
                            .size(11.5)
                            .strong()
                            .color(tokens.accent_coral),
                    )
                    .wrap(),
                );
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                right_aligned_horizontal(ui, "custom_snooze_modal_actions", |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui
                        .add(
                            StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                .font_size(12.5)
                                .corner_radius(8)
                                .min_size(egui::vec2(84.0, 30.0)),
                        )
                        .clicked()
                    {
                        cancel_clicked = true;
                    }
                    if ui
                        .add(
                            StyledButton::new(tokens, "Snooze", ButtonTone::Primary)
                                .font_size(12.5)
                                .strong()
                                .corner_radius(8)
                                .min_size(egui::vec2(96.0, 30.0)),
                        )
                        .clicked()
                    {
                        submit_clicked = true;
                    }
                });
            });
        });

    if submit_clicked {
        let resolved = match state.mode {
            CustomSnoozeMode::DateTime => resolve_custom_date_time(
                &state.date_input,
                &state.time_input,
                &ZonedDateTime::now(),
            ),
            CustomSnoozeMode::Duration => resolve_custom_duration(
                &state.duration_amount,
                state.duration_unit,
                Timestamp::now(),
            ),
        };
        match resolved {
            Ok(snoozed_until) => {
                let mission_id = state.close().map(|request| request.mission_id)?;
                return Some(CustomSnoozeOutcome::Confirmed {
                    mission_id,
                    snoozed_until,
                });
            }
            Err(msg) => {
                state.error = Some(msg.to_string());
                if let Some(id) = date_id.or(time_id).or(duration_id) {
                    set_keyboard_focus_visible(ctx, true);
                    restore_focus_id(ctx, id);
                }
            }
        }
    }

    if cancel_clicked || modal_resp.should_close() {
        let dismissed = state.close();
        restore_after_close(ctx, dismissed.as_ref());
        return Some(CustomSnoozeOutcome::Cancelled);
    }

    None
}

#[allow(clippy::too_many_arguments)]
fn render_labeled_input(
    ui: &mut egui::Ui,
    tokens: &ThemeTokens,
    visible_label: &str,
    accessible_label: &str,
    hint: &str,
    buffer: &mut String,
    id_salt: impl egui::AsIdSalt,
    desired_width: f32,
) -> egui::Response {
    ui.label(
        RichText::new(visible_label)
            .size(11.0)
            .strong()
            .color(tokens.text_muted),
    );
    ui.add_space(4.0);
    let resp = ui.add(
        egui::TextEdit::singleline(buffer)
            .id_salt(id_salt)
            .hint_text(hint)
            .desired_width(desired_width)
            .margin(Margin::symmetric(7, 4)),
    );
    let label = accessible_label.to_string();
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::TextInput, ui.is_enabled(), &label)
    });
    enhance_standard_focus(ui, &resp, 6, tokens);
    resp
}

fn render_preview_line(
    ui: &mut egui::Ui,
    tokens: &ThemeTokens,
    preview: Option<Timestamp>,
    now: &ZonedDateTime,
    hint: &str,
) {
    match preview {
        Some(until) => {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("Wakes {}", format_wake_summary(until, now)))
                        .size(11.5)
                        .strong()
                        .color(tokens.accent_sky),
                )
                .wrap(),
            );
        }
        None => {
            ui.add(
                egui::Label::new(
                    RichText::new(hint)
                        .size(11.0)
                        .color(tokens.text_muted),
                )
                .wrap(),
            );
        }
    }
}

fn restore_after_close(ctx: &egui::Context, req: Option<&CustomSnoozeRequest>) {
    if let Some(req) = req
        && let Some(id) = req.restore_focus
    {
        restore_focus_id(ctx, id);
    }
}
