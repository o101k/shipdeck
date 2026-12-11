use std::sync::mpsc::{self, Receiver, TryRecvError};

use jiff::ZonedDateTime;
use egui::emath::TSTransform;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui};

use crate::ports::{KillPortError, KillPortOutcome, kill_port, parse_port};

use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, entrance_progress, paint_pulsing_status_dot, remove_entrance_progress,
    shake_offset_x, with_slide_fade,
};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, claim_focus_slot, claim_form_entry_focus,
    enhance_standard_focus, request_focus_slot, section_card,
};

const FOCUS_SLOT_PORTS_INPUT: &str = "ports_config_port_input";
const COMMON_PORTS: &[u16] = &[3000, 5173, 8000, 8080, 5432];

/// Single stable entrance id for the validation error banner. Its state is cleared whenever the
/// error is cleared or re-triggered (see [`PortsConfigState::clear_validation_error`] and
/// [`PortsConfigState::set_validation_error`]), so the entrance still replays for every new error
/// without leaking one `ctx.data` entry per error trigger.
fn ports_err_enter_id() -> egui::Id {
    egui::Id::unique("ports_err_enter")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortActionKind {
    Killed,
    NotFound,
    Error,
}

#[derive(Debug, Clone)]
pub struct PortActionLog {
    pub timestamp: String,
    pub port: u16,
    pub kind: PortActionKind,
    pub message: String,
}

type KillWorkerResult = (u16, Result<KillPortOutcome, KillPortError>);

#[derive(Default)]
pub struct PortsConfigState {
    pub port_input: String,
    pub validation_error: Option<String>,
    pub last_feedback: Option<PortActionLog>,
    pub history: Vec<PortActionLog>,
    pub busy_port: Option<u16>,
    pub last_killed_port: Option<u16>,
    error_trigger: u64,
    pending_rx: Option<Receiver<KillWorkerResult>>,
}

impl PortsConfigState {
    /// Clears the validation error and releases its entrance animation state from `ctx.data`.
    fn clear_validation_error(&mut self, ctx: &egui::Context) {
        if self.validation_error.take().is_some() {
            remove_entrance_progress(ctx, ports_err_enter_id());
        }
    }

    /// Shows a validation error, bumping the shake trigger and restarting the banner entrance.
    fn set_validation_error(&mut self, ctx: &egui::Context, err: String) {
        self.validation_error = Some(err);
        self.error_trigger = self.error_trigger.wrapping_add(1).max(1);
        remove_entrance_progress(ctx, ports_err_enter_id());
    }

    /// Spawns a background worker thread to kill the requested port without blocking the UI.
    pub fn start_kill_port(&mut self, ctx: &egui::Context, port: u16) {
        self.clear_validation_error(ctx);
        self.busy_port = Some(port);

        let (tx, rx) = mpsc::channel();
        self.pending_rx = Some(rx);

        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = kill_port(port);
            let _ = tx.send((port, result));
            repaint_ctx.request_repaint();
        });
    }

    /// Polls any in-flight kill-port worker and returns an optional `(toast_message, toast_color)`.
    pub fn poll_worker(&mut self, tokens: &ThemeTokens) -> Option<(String, Color32)> {
        let rx = self.pending_rx.as_ref()?;
        match rx.try_recv() {
            Ok((port, outcome)) => {
                self.pending_rx = None;
                self.busy_port = None;
                let ts = ZonedDateTime::now().strftime("%H:%M:%S").to_string();
                let (kind, message, color) = match outcome {
                    Ok(ok) => {
                        self.last_killed_port = Some(port);
                        (PortActionKind::Killed, ok.message, tokens.accent_mint)
                    }
                    Err(KillPortError::NoProcessFound(p)) => (
                        PortActionKind::NotFound,
                        format!("No listening process found on port {p}."),
                        tokens.accent_amber,
                    ),
                    Err(err) => (PortActionKind::Error, err.to_string(), tokens.accent_coral),
                };

                let entry = PortActionLog {
                    timestamp: ts,
                    port,
                    kind,
                    message: message.clone(),
                };
                self.last_feedback = Some(entry.clone());
                self.history.insert(0, entry);
                if self.history.len() > 25 {
                    self.history.truncate(25);
                }
                Some((message, color))
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.pending_rx = None;
                self.busy_port = None;
                let msg = "Port kill task ended unexpectedly.".to_string();
                Some((msg, tokens.accent_coral))
            }
        }
    }
}

pub struct PortsConfigActions {
    pub back_to_home: bool,
    pub kill_port: Option<u16>,
    pub toast: Option<(String, Color32)>,
}

impl PortsConfigActions {
    fn empty() -> Self {
        Self {
            back_to_home: false,
            kill_port: None,
            toast: None,
        }
    }
}

pub fn render_ports_config(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut PortsConfigState,
) -> PortsConfigActions {
    let mut actions = PortsConfigActions::empty();
    let is_busy = state.busy_port.is_some();

    // Header: PortsConfig + Back to Apps
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(
            RichText::new("PortsConfig")
                .size(20.0)
                .family(semibold_family())
                .color(tokens.text_primary),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "Apps", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .accessible_label("Back to Apps")
                        .font_size(12.0)
                        .corner_radius(8)
                        .min_size(egui::vec2(88.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_home = true;
            }
        });
    });

    ui.add_space(12.0);

    searchable_scroll_area(
        ScrollArea::vertical()
            .id_salt("ports_config_scroll")
            .auto_shrink([false, false]),
        ui,
        "ports_config_scroll",
        FindAxis::Vertical,
        |ui| {
            // 1. Primary Kill Port card
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Kill Port")
                            .size(15.0)
                            .strong()
                            .color(tokens.text_primary),
                    );
                    if let Some(port) = state.busy_port {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            badge_pill(ui, &format!("KILLING :{port}"), tokens.accent_amber);
                        });
                    }
                });

                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let port_lbl = ui.label(
                        RichText::new("Port")
                            .size(12.5)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    let port_resp = ui
                        .add_enabled(
                            !is_busy,
                            egui::TextEdit::singleline(&mut state.port_input)
                                .hint_text("3000")
                                .desired_width(140.0)
                                .margin(Margin::symmetric(10, 6)),
                        )
                        .labelled_by(port_lbl.id);
                    enhance_standard_focus(ui, &port_resp, 6, tokens);
                    claim_form_entry_focus(ui, &port_resp);
                    claim_focus_slot(ui, &port_resp, FOCUS_SLOT_PORTS_INPUT);

                    if port_resp.changed() {
                        state.clear_validation_error(ui.ctx());
                    }

                    let submit_on_enter = !is_busy
                        && port_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));

                    let btn_label = if is_busy { "Killing…" } else { "Kill" };
                    let kill_clicked = ui
                        .add_enabled(
                            !is_busy,
                            StyledButton::new(
                                tokens,
                                btn_label,
                                ButtonTone::SolidAccent(tokens.accent_coral),
                            )
                            .font_size(12.5)
                            .strong()
                            .corner_radius(8)
                            .min_size(egui::vec2(86.0, 32.0)),
                        )
                        .clicked();

                    if kill_clicked || submit_on_enter {
                        match parse_port(&state.port_input) {
                            Ok(port) => {
                                state.clear_validation_error(ui.ctx());
                                actions.kill_port = Some(port);
                            }
                            Err(err) => {
                                state.set_validation_error(ui.ctx(), err);
                                request_focus_slot(ui.ctx(), FOCUS_SLOT_PORTS_INPUT);
                                actions.toast = Some((
                                    "Invalid port (1–65535)".to_string(),
                                    tokens.accent_coral,
                                ));
                            }
                        }
                    }
                });

                // Validation error with smooth entrance & micro-shake
                if let Some(err) = &state.validation_error {
                    ui.add_space(6.0);
                    let enter_t = entrance_progress(ui.ctx(), ports_err_enter_id(), DURATION_FAST);
                    let shake_x = shake_offset_x(
                        ui.ctx(),
                        egui::Id::unique("ports_err_shake"),
                        state.error_trigger,
                    );
                    with_slide_fade(ui, enter_t, egui::vec2(0.0, -4.0), |ui| {
                        if shake_x.abs() > 0.05 {
                            ui.with_visual_transform(
                                TSTransform::from_translation(egui::vec2(shake_x, 0.0)),
                                |ui| {
                                    ui.label(
                                        RichText::new(err).size(11.5).color(tokens.accent_coral),
                                    );
                                },
                            );
                        } else {
                            ui.scope(|ui| {
                                ui.label(RichText::new(err).size(11.5).color(tokens.accent_coral));
                            });
                        }
                    });
                }

                ui.add_space(10.0);

                // Quick-fill common port pills
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    let parsed_cur = parse_port(&state.port_input).ok();
                    for &port in COMMON_PORTS {
                        let selected = parsed_cur == Some(port);
                        if ui
                            .add_enabled(
                                !is_busy,
                                StyledButton::new(
                                    tokens,
                                    format!(":{port}"),
                                    ButtonTone::Secondary,
                                )
                                .font_size(11.0)
                                .monospace()
                                .selected(selected)
                                .selected_accent(tokens.accent_sky)
                                .corner_radius(14)
                                .padding(egui::vec2(9.0, 3.5))
                                .accessible_label(format!("Use port {port}")),
                            )
                            .clicked()
                        {
                            state.port_input = port.to_string();
                            state.clear_validation_error(ui.ctx());
                            request_focus_slot(ui.ctx(), FOCUS_SLOT_PORTS_INPUT);
                        }
                    }
                });

                // Inline outcome banner from the latest kill attempt
                if let Some(feedback) = &state.last_feedback {
                    ui.add_space(12.0);
                    let (banner_col, status_tag) = match feedback.kind {
                        PortActionKind::Killed => (tokens.accent_mint, "KILLED"),
                        PortActionKind::NotFound => (tokens.accent_amber, "IDLE"),
                        PortActionKind::Error => (tokens.accent_coral, "ERROR"),
                    };
                    Frame::new()
                        .fill(color_with_alpha(banner_col, 24))
                        .stroke(Stroke::new(1.0, color_with_alpha(banner_col, 110)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (dot_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 12.0),
                                    Sense::hover(),
                                );
                                paint_pulsing_status_dot(
                                    ui,
                                    dot_rect.center(),
                                    3.4,
                                    banner_col,
                                    false,
                                );
                                badge_pill(ui, status_tag, banner_col);
                                ui.label(
                                    RichText::new(&feedback.message)
                                        .size(12.0)
                                        .color(tokens.text_primary),
                                );
                            });
                        });
                }
            });

            // 2. History card (shown once there is session history)
            if !state.history.is_empty() {
                ui.add_space(12.0);
                section_card(ui, tokens, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("History")
                                .size(15.0)
                                .strong()
                                .color(tokens.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    StyledButton::new(tokens, "Clear", ButtonTone::Secondary)
                                        .font_size(11.5)
                                        .corner_radius(6),
                                )
                                .clicked()
                            {
                                state.history.clear();
                                state.last_feedback = None;
                            }
                        });
                    });
                    ui.add_space(8.0);

                    for item in &state.history {
                        let col = match item.kind {
                            PortActionKind::Killed => tokens.accent_mint,
                            PortActionKind::NotFound => tokens.accent_amber,
                            PortActionKind::Error => tokens.accent_coral,
                        };
                        Frame::new()
                            .fill(tokens.bg_surface_elevated)
                            .stroke(Stroke::new(1.0, tokens.border_subtle))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.label(
                                        RichText::new(&item.timestamp)
                                            .size(11.0)
                                            .monospace()
                                            .color(tokens.text_muted),
                                    );
                                    badge_pill(ui, &format!(":{}", item.port), col);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&item.message)
                                                .size(12.0)
                                                .color(tokens.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                        ui.add_space(5.0);
                    }
                });
            }
        },
    );

    actions
}
