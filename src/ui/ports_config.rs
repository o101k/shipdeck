use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use jiff::ZonedDateTime;
use egui::emath::TSTransform;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui};

use crate::ports::{
    KillPortError, KillPortOutcome, ListeningPort, WorkspacePortHint, kill_listener,
    list_listening_ports, match_workspace_label, open_localhost_port, parse_port,
};

use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, entrance_progress, motion_enabled, paint_pulsing_status_dot,
    remove_entrance_progress, shake_offset_x, with_slide_fade,
};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, claim_focus_slot, claim_form_entry_focus,
    enhance_standard_focus, request_focus_slot, section_card,
};

const FOCUS_SLOT_PORTS_INPUT: &str = "ports_config_port_input";
const COMMON_PORTS: &[u16] = &[3000, 5173, 8000, 8080, 5432];
const AUTO_SCAN_INTERVAL: Duration = Duration::from_secs(4);
const FILTER_THRESHOLD: usize = 5;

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

pub struct PortsConfigState {
    pub port_input: String,
    pub validation_error: Option<String>,
    pub last_feedback: Option<PortActionLog>,
    pub history: Vec<PortActionLog>,
    pub busy_port: Option<u16>,
    pub last_killed_port: Option<u16>,
    pub listening_ports: Vec<ListeningPort>,
    pub scan_in_flight: bool,
    pub scan_error: Option<String>,
    pub port_filter: String,
    pub auto_scan_enabled: bool,
    error_trigger: u64,
    pending_rx: Option<Receiver<KillWorkerResult>>,
    last_scan_at: Option<Instant>,
    scan_rx: Option<Receiver<Result<Vec<ListeningPort>, String>>>,
}

impl Default for PortsConfigState {
    fn default() -> Self {
        Self {
            port_input: String::new(),
            validation_error: None,
            last_feedback: None,
            history: Vec::new(),
            busy_port: None,
            last_killed_port: None,
            listening_ports: Vec::new(),
            scan_in_flight: false,
            scan_error: None,
            port_filter: String::new(),
            auto_scan_enabled: true,
            error_trigger: 0,
            pending_rx: None,
            last_scan_at: None,
            scan_rx: None,
        }
    }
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
        self.start_kill_listener(ctx, port, None);
    }

    pub(crate) fn start_kill_listener(&mut self, ctx: &egui::Context, port: u16, pid: Option<u32>) {
        if self.pending_rx.is_some() {
            return;
        }
        self.clear_validation_error(ctx);
        self.busy_port = Some(port);

        let (tx, rx) = mpsc::channel();
        self.pending_rx = Some(rx);

        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = kill_listener(port, pid);
            let _ = tx.send((port, result));
            repaint_ctx.request_repaint();
        });
    }

    /// Spawns a background worker thread to scan listening TCP ports without blocking the UI.
    pub fn start_scan_ports(&mut self, ctx: &egui::Context) {
        if self.scan_in_flight {
            return;
        }
        self.scan_in_flight = true;

        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);

        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = list_listening_ports();
            let _ = tx.send(result);
            repaint_ctx.request_repaint();
        });
    }

    /// Polls any in-flight listening-port scan and updates `listening_ports` / `scan_error`.
    pub fn poll_scan(&mut self) {
        let Some(rx) = self.scan_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(ports)) => {
                self.scan_rx = None;
                self.scan_in_flight = false;
                self.scan_error = None;
                self.listening_ports = ports;
                self.last_scan_at = Some(Instant::now());
            }
            Ok(Err(err)) => {
                self.scan_rx = None;
                self.scan_in_flight = false;
                self.scan_error = Some(err);
                self.last_scan_at = Some(Instant::now());
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.scan_rx = None;
                self.scan_in_flight = false;
                self.scan_error = Some("Port scan task ended unexpectedly.".to_string());
                self.last_scan_at = Some(Instant::now());
            }
        }
    }

    /// Polls any in-flight port-scan or kill-port worker and returns an optional
    /// `(toast_message, toast_color)`.
    pub fn poll_worker(&mut self, tokens: &ThemeTokens) -> Option<(String, Color32)> {
        self.poll_scan();
        let rx = self.pending_rx.as_ref()?;
        match rx.try_recv() {
            Ok((port, outcome)) => {
                self.pending_rx = None;
                self.busy_port = None;
                let ts = ZonedDateTime::now().strftime("%H:%M:%S").to_string();
                let (kind, message, color) = match outcome {
                    Ok(ok) => {
                        self.last_killed_port = Some(port);
                        self.last_scan_at = None;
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
    pub kill_port: Option<(u16, Option<u32>)>,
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
    render_ports_config_with_workspaces(ui, tokens, state, &[])
}

pub fn render_ports_config_with_workspaces(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut PortsConfigState,
    workspaces: &[WorkspacePortHint],
) -> PortsConfigActions {
    state.poll_scan();
    if state.auto_scan_enabled && motion_enabled(ui.ctx()) && !state.scan_in_flight {
        match state.last_scan_at {
            None => state.start_scan_ports(ui.ctx()),
            Some(ts) => {
                let elapsed = ts.elapsed();
                if elapsed >= AUTO_SCAN_INTERVAL {
                    state.start_scan_ports(ui.ctx());
                } else {
                    ui.ctx()
                        .request_repaint_after(AUTO_SCAN_INTERVAL - elapsed);
                }
            }
        }
    }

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
                                actions.kill_port = Some((port, None));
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

            // 2. Live Listening Ports inspector card
            ui.add_space(12.0);
            render_listening_ports_card(ui, tokens, state, workspaces, is_busy, &mut actions);

            // 3. History card (shown once there is session history)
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

fn render_listening_ports_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut PortsConfigState,
    workspaces: &[WorkspacePortHint],
    is_busy: bool,
    actions: &mut PortsConfigActions,
) {
    let total_ports = state.listening_ports.len();
    let filter_active = !state.port_filter.trim().is_empty();

    let filtered_indices: Vec<(usize, Option<&str>)> = state
        .listening_ports
        .iter()
        .enumerate()
        .filter_map(|(idx, entry)| {
            let ws_label = match_workspace_label(entry.cwd.as_deref(), workspaces);
            if matches_port_filter(entry, ws_label, &state.port_filter) {
                Some((idx, ws_label))
            } else {
                None
            }
        })
        .collect();

    let count_text = if filter_active {
        format!("{}/{}", filtered_indices.len(), total_ports)
    } else {
        total_ports.to_string()
    };

    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new("Listening Ports")
                    .size(15.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            badge_pill(ui, &count_text, tokens.accent_sky);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let refresh_label = if state.scan_in_flight {
                    "Scanning…"
                } else {
                    "Refresh"
                };
                if ui
                    .add_enabled(
                        !state.scan_in_flight,
                        StyledButton::new(tokens, refresh_label, ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(6)
                            .accessible_label("Refresh listening ports"),
                    )
                    .clicked()
                {
                    state.start_scan_ports(ui.ctx());
                }
                if state.scan_in_flight && motion_enabled(ui.ctx()) {
                    ui.add(egui::Spinner::new().size(12.0).color(tokens.accent_sky));
                }
            });
        });

        if total_ports > FILTER_THRESHOLD || filter_active {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let filter_lbl = ui.label(
                    RichText::new("Filter")
                        .size(11.5)
                        .strong()
                        .color(tokens.text_secondary),
                );
                let filter_resp = ui
                    .add(
                        egui::TextEdit::singleline(&mut state.port_filter)
                            .hint_text("Filter by port, process, or workspace…")
                            .desired_width(240.0)
                            .margin(Margin::symmetric(8, 4)),
                    )
                    .labelled_by(filter_lbl.id);
                enhance_standard_focus(ui, &filter_resp, 6, tokens);

                if !state.port_filter.is_empty()
                    && ui
                        .add(
                            StyledButton::new(tokens, "Clear", ButtonTone::Ghost)
                                .font_size(11.0)
                                .corner_radius(6)
                                .accessible_label("Clear port filter"),
                        )
                        .clicked()
                {
                    state.port_filter.clear();
                }
            });
        }

        if let Some(err) = &state.scan_error {
            ui.add_space(8.0);
            Frame::new()
                .fill(color_with_alpha(tokens.accent_coral, 24))
                .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_coral, 110)))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        badge_pill(ui, "ERROR", tokens.accent_coral);
                        ui.add(
                            egui::Label::new(
                                RichText::new(err)
                                    .size(11.5)
                                    .color(tokens.text_primary),
                            )
                            .wrap(),
                        );
                    });
                });
        }

        ui.add_space(8.0);

        if total_ports == 0 {
            if state.scan_in_flight {
                ui.label(
                    RichText::new("Scanning for listening TCP ports…")
                        .size(12.0)
                        .color(tokens.text_muted),
                );
            } else if state.scan_error.is_none() {
                ui.label(
                    RichText::new("No listening TCP ports detected.")
                        .size(12.0)
                        .color(tokens.text_muted),
                );
            }
            return;
        }

        if filtered_indices.is_empty() {
            ui.label(
                RichText::new("No listening ports match the current filter.")
                    .size(12.0)
                    .color(tokens.text_muted),
            );
            return;
        }

        for (idx, ws_label) in filtered_indices {
            let entry = &state.listening_ports[idx];
            let port = entry.port;
            let pid = entry.pid;
            let proc_display = if entry.process_name.is_empty() {
                "process"
            } else {
                entry.process_name.as_str()
            };
            let is_killing_this = state.busy_port == Some(port);

            ui.push_id((port, pid), |ui| {
                Frame::new()
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;

                            let port_badge =
                                monospace_badge_pill(ui, &format!(":{port}"), tokens.accent_sky);
                            ui.add_space((56.0 - port_badge.rect.width()).max(0.0));
                            if !entry.address.is_empty() {
                                port_badge.on_hover_text(format!("{}:{port}", entry.address));
                            }

                            let process_width = (ui.available_width() * 0.32).min(200.0);
                            ui.allocate_ui(egui::vec2(process_width, 18.0), |ui| {
                                ui.set_min_width(process_width);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(proc_display)
                                            .size(12.5)
                                            .strong()
                                            .color(tokens.text_primary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(proc_display);
                            });
                            let pid_label = ui.label(
                                RichText::new(format!("PID {pid}"))
                                    .size(11.0)
                                    .monospace()
                                    .color(tokens.text_muted),
                            );
                            ui.add_space((98.0 - pid_label.rect.width()).max(0.0));

                            if let Some(label) = ws_label {
                                let ws_resp = Frame::new()
                                    .fill(color_with_alpha(tokens.accent_mint, 34))
                                    .stroke(Stroke::new(
                                        1.0,
                                        color_with_alpha(tokens.accent_mint, 120),
                                    ))
                                    .corner_radius(CornerRadius::same(5))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(label)
                                                .size(10.0)
                                                .strong()
                                                .color(tokens.accent_mint),
                                        );
                                    })
                                    .response;
                                if let Some(cwd) = &entry.cwd {
                                    ws_resp.on_hover_text(cwd.display().to_string());
                                }
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let kill_label = if is_killing_this {
                                        "Killing…"
                                    } else {
                                        "Kill"
                                    };
                                    if ui
                                        .add_enabled(
                                            !is_busy,
                                            StyledButton::new(
                                                tokens,
                                                kill_label,
                                                ButtonTone::SoftAccent(tokens.accent_coral),
                                            )
                                            .font_size(11.5)
                                            .strong()
                                            .corner_radius(6)
                                            .padding(egui::vec2(8.0, 3.0))
                                            .accessible_label(format!(
                                                "Kill port {port} (PID {pid})"
                                            )),
                                        )
                                        .clicked()
                                    {
                                        actions.kill_port = Some((port, Some(pid)));
                                    }

                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "Open",
                                                ButtonTone::Secondary,
                                            )
                                            .font_size(11.5)
                                            .corner_radius(6)
                                            .padding(egui::vec2(8.0, 3.0))
                                            .accessible_label(format!("Open localhost:{port}")),
                                        )
                                        .on_hover_text(format!("Open http://localhost:{port}"))
                                        .clicked()
                                    {
                                        match open_localhost_port(port) {
                                            Ok(()) => {
                                                actions.toast = Some((
                                                    format!("Opened http://localhost:{port}"),
                                                    tokens.accent_sky,
                                                ));
                                            }
                                            Err(err) => {
                                                actions.toast = Some((err, tokens.accent_coral));
                                            }
                                        }
                                    }
                                },
                            );
                        });
                    });
            });
            ui.add_space(5.0);
        }
    });
}

fn monospace_badge_pill(ui: &mut Ui, text: &str, color: Color32) -> egui::Response {
    Frame::new()
        .fill(color_with_alpha(color, 34))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 120)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(10.5)
                    .monospace()
                    .strong()
                    .color(color),
            );
        })
        .response
}

fn matches_port_filter(entry: &ListeningPort, workspace_label: Option<&str>, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }
    let port_str = entry.port.to_string();
    let colon_port = format!(":{port_str}");
    if port_str.contains(&needle) || colon_port.contains(&needle) {
        return true;
    }
    if entry.process_name.to_ascii_lowercase().contains(&needle) {
        return true;
    }
    if entry.pid.to_string().contains(&needle) {
        return true;
    }
    if entry.address.to_ascii_lowercase().contains(&needle) {
        return true;
    }
    if let Some(ws) = workspace_label
        && ws.to_ascii_lowercase().contains(&needle)
    {
        return true;
    }
    if let Some(cwd) = &entry.cwd
        && cwd.to_string_lossy().to_ascii_lowercase().contains(&needle)
    {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn ports_config_state_default_enables_auto_scan() {
        let state = PortsConfigState::default();
        assert!(state.auto_scan_enabled);
        assert!(state.listening_ports.is_empty());
        assert!(!state.scan_in_flight);
        assert!(state.scan_error.is_none());
    }

    #[test]
    fn matches_port_filter_checks_port_process_pid_and_workspace() {
        let entry = ListeningPort {
            port: 5173,
            pid: 4242,
            process_name: "vite".to_string(),
            address: "127.0.0.1".to_string(),
            cwd: Some(PathBuf::from("/work/web-app")),
        };

        assert!(matches_port_filter(&entry, Some("Web App"), ""));
        assert!(matches_port_filter(&entry, Some("Web App"), "5173"));
        assert!(matches_port_filter(&entry, Some("Web App"), ":5173"));
        assert!(matches_port_filter(&entry, Some("Web App"), "VITE"));
        assert!(matches_port_filter(&entry, Some("Web App"), "4242"));
        assert!(matches_port_filter(&entry, Some("Web App"), "web app"));
        assert!(!matches_port_filter(&entry, Some("Web App"), "postgres"));
    }

    #[test]
    fn poll_scan_populates_ports_and_handles_errors() {
        let (tx, rx) = mpsc::channel();
        let mut state = PortsConfigState {
            scan_in_flight: true,
            scan_rx: Some(rx),
            scan_error: Some("stale error".to_string()),
            ..Default::default()
        };

        let sample = vec![ListeningPort {
            port: 3000,
            pid: 101,
            process_name: "node".to_string(),
            address: "*".to_string(),
            cwd: None,
        }];
        tx.send(Ok(sample.clone())).expect("send scan result");
        state.poll_scan();

        assert!(!state.scan_in_flight);
        assert!(state.scan_error.is_none());
        assert_eq!(state.listening_ports, sample);
        assert!(state.last_scan_at.is_some());

        // Now simulate a failed scan
        let (tx, rx) = mpsc::channel();
        state.scan_in_flight = true;
        state.scan_rx = Some(rx);
        tx.send(Err("lsof failed".to_string()))
            .expect("send scan error");
        state.poll_scan();

        assert!(!state.scan_in_flight);
        assert_eq!(state.scan_error.as_deref(), Some("lsof failed"));
    }

    #[test]
    fn poll_worker_resets_last_scan_at_after_successful_kill() {
        let (tx, rx) = mpsc::channel();
        let mut state = PortsConfigState {
            busy_port: Some(3000),
            pending_rx: Some(rx),
            last_scan_at: Some(Instant::now()),
            ..Default::default()
        };
        tx.send((
            3000,
            Ok(KillPortOutcome {
                port: 3000,
                killed_pids: vec![123],
                message: "Killed process on port 3000 (PID 123).".to_string(),
            }),
        ))
        .expect("send kill outcome");

        let tokens = ThemeTokens::dark();
        let toast = state.poll_worker(&tokens);
        assert!(toast.is_some());
        assert_eq!(state.last_killed_port, Some(3000));
        assert!(state.last_scan_at.is_none());
    }

    #[test]
    fn render_listening_ports_shows_workspace_badges_filter_and_kill_action() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct TestState {
            ports: PortsConfigState,
            workspaces: Vec<WorkspacePortHint>,
            last_kill_port: Option<(u16, Option<u32>)>,
        }

        let listening_ports = (0..6u16)
            .map(|i| ListeningPort {
                port: 3000 + i,
                pid: 1000 + u32::from(i),
                process_name: if i == 0 {
                    "vite".to_string()
                } else {
                    format!("svc-{i}")
                },
                address: "127.0.0.1".to_string(),
                cwd: if i == 0 {
                    Some(PathBuf::from("/work/demo-app/web"))
                } else {
                    None
                },
            })
            .collect();

        let app = TestState {
            ports: PortsConfigState {
                listening_ports,
                auto_scan_enabled: false,
                ..Default::default()
            },
            workspaces: vec![WorkspacePortHint {
                label: "Demo App".to_string(),
                path: PathBuf::from("/work/demo-app"),
            }],
            last_kill_port: None,
        };

        let tokens = ThemeTokens::dark();
        let mut fonts_installed = false;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(820.0, 720.0))
            .with_accessibility_check(true)
            .build_ui_state(
                move |ui, state| {
                    if !fonts_installed {
                        crate::ui::theme::install_fonts(ui.ctx());
                        fonts_installed = true;
                    }
                    let actions = render_ports_config_with_workspaces(
                        ui,
                        &tokens,
                        &mut state.ports,
                        &state.workspaces,
                    );
                    if let Some(p) = actions.kill_port {
                        state.last_kill_port = Some(p);
                    }
                },
                app,
            );

        harness.run();
        assert!(harness.query_by_label("Listening Ports").is_some());
        assert!(harness.query_by_label("Demo App").is_some());
        assert!(harness.query_by_label("Filter").is_some());
        assert!(harness.query_by_label("Open localhost:3000").is_some());

        assert_eq!(
            harness.get_by_label("PID 1000").rect().left(),
            harness.get_by_label("PID 1001").rect().left()
        );
        harness.get_by_label("Kill port 3000 (PID 1000)").click();
        harness.run();
        assert_eq!(harness.state().last_kill_port, Some((3000, Some(1000))));
    }
}

