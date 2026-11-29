use chrono::{DateTime, Utc};
use egui::emath::TSTransform;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui};

use crate::mcp::daemon::ServerStatus;
use crate::mcp::endpoint_url;
use crate::mcp::monitor::McpSnapshot;
use crate::storage::AppData;

use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, anim_color, entrance_progress, motion_enabled,
    paint_pulsing_status_dot, pulse_wave, shake_offset_x, with_slide_fade,
};
use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, claim_focus_slot, claim_form_entry_focus,
    enhance_checkbox_focus, enhance_standard_focus, request_focus_slot, right_aligned_horizontal,
    section_card,
};

const FOCUS_SLOT_MCP_PORT: &str = "mcp_port_input";
const FOCUS_SLOT_MCP_LOG_FILTER: &str = "mcp_log_filter_input";

pub struct McpServerViewState {
    pub port_input: String,
    pub port_error: Option<String>,
    pub auto_scroll: bool,
    pub log_filter: String,
    synced_port: u16,
    port_error_trigger: u64,
}

impl Default for McpServerViewState {
    fn default() -> Self {
        Self {
            port_input: String::new(),
            port_error: None,
            auto_scroll: true,
            log_filter: String::new(),
            synced_port: 0,
            port_error_trigger: 0,
        }
    }
}

pub struct McpServerActions {
    pub back_to_pr: bool,
    pub start: bool,
    pub stop: bool,
    pub restart: bool,
    pub clear_logs: bool,
    pub apply_port: Option<u16>,
    pub copy_text: Option<String>,
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
}

impl McpServerActions {
    fn empty() -> Self {
        Self {
            back_to_pr: false,
            start: false,
            stop: false,
            restart: false,
            clear_logs: false,
            apply_port: None,
            copy_text: None,
            dirty: false,
            toast: None,
        }
    }
}

pub fn render_mcp_server(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    snapshot: &McpSnapshot,
    state: &mut McpServerViewState,
) -> McpServerActions {
    let mut actions = McpServerActions::empty();

    if state.synced_port != data.settings.mcp_port {
        state.port_input = data.settings.mcp_port.to_string();
        state.synced_port = data.settings.mcp_port;
    }

    // Header: MCP Server + <- Back to PR
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("MCP Server")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "<- Back to PR", ButtonTone::Secondary)
                        .font_size(12.0)
                        .corner_radius(8)
                        .min_size(egui::vec2(110.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
            }
        });
    });

    ui.add_space(10.0);

    let effective_port = match &snapshot.status {
        Some(ServerStatus::Running(info)) => info.port,
        _ => data.settings.mcp_port,
    };

    ScrollArea::vertical()
        .id_salt("mcp_server_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 1. Status & Controls card
            render_status_card(ui, tokens, snapshot, &mut actions);
            ui.add_space(10.0);

            // 2. Settings card
            render_settings_card(ui, tokens, data, snapshot, state, &mut actions);
            ui.add_space(10.0);

            // 3. Connect Your Agent card
            render_connect_card(ui, tokens, effective_port, &mut actions);
            ui.add_space(10.0);

            // 4. Live Server Logs card
            render_logs_card(ui, tokens, snapshot, state, &mut actions);
        });

    actions
}

fn render_status_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    snapshot: &McpSnapshot,
    actions: &mut McpServerActions,
) {
    let is_busy = snapshot.busy.is_some();

    section_card(ui, tokens, |ui| {
        // Title row with live status pill
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Background Server Status")
                    .size(15.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            ui.add_space(6.0);

            let (status_label, status_color, pulse_active) = match &snapshot.status {
                Some(ServerStatus::Running(_)) => ("Running", tokens.accent_mint, true),
                Some(ServerStatus::Stopped) => ("Stopped", tokens.text_muted, false),
                Some(ServerStatus::PortBusy(_)) => ("Port Busy", tokens.accent_coral, true),
                None => ("Checking…", tokens.accent_amber, true),
            };
            let animated_status_col = anim_color(
                ui.ctx(),
                egui::Id::unique("mcp_status_pill_color"),
                status_color,
                DURATION_MEDIUM,
            );
            status_dot_pill(ui, status_label, animated_status_col, pulse_active);

            if let Some(busy_text) = &snapshot.busy {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.scope(|ui| {
                        if motion_enabled(ui.ctx()) {
                            let phase = pulse_wave(ui.ctx(), 1.2);
                            let alpha =
                                0.68 + 0.32 * (0.5 + 0.5 * (phase * std::f32::consts::TAU).sin());
                            ui.multiply_opacity(alpha);
                        }
                        badge_pill(ui, busy_text, tokens.accent_sky);
                    });
                });
            }
        });

        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Runs as a lightweight background daemon on 127.0.0.1 so your coding agents can pull missions and submit reports even when SquadDeck is closed.",
            )
            .size(12.0)
            .color(tokens.text_secondary),
        );

        ui.add_space(10.0);

        // Metrics / metadata grid
        Frame::new()
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(1.0, tokens.border_subtle))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match &snapshot.status {
                    Some(ServerStatus::Running(info)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(16.0, 4.0);
                            meta_kv(ui, tokens, "Port", &info.port.to_string());
                            meta_kv(ui, tokens, "PID", &info.pid.to_string());
                            meta_kv(ui, tokens, "Version", &format!("v{}", info.version));
                            if let Some(started) = info.started_at {
                                meta_kv(ui, tokens, "Uptime", &format_uptime(started));
                            }
                            meta_kv(
                                ui,
                                tokens,
                                "Requests",
                                &info.requests_served.to_string(),
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Data dir:")
                                    .size(11.0)
                                    .strong()
                                    .color(tokens.text_muted),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&info.data_dir)
                                        .size(11.0)
                                        .monospace()
                                        .color(tokens.text_secondary),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&info.data_dir);
                        });
                    }
                    Some(ServerStatus::Stopped) => {
                        ui.label(
                            RichText::new(format!(
                                "Not running on port {}. Click Start to launch the background server.",
                                snapshot.port
                            ))
                            .size(12.0)
                            .color(tokens.text_muted),
                        );
                    }
                    Some(ServerStatus::PortBusy(p)) => {
                        ui.label(
                            RichText::new(format!(
                                "Port {p} is already in use by another program. Change the port below and click Save & Restart."
                            ))
                            .size(12.0)
                            .color(tokens.accent_coral),
                        );
                    }
                    None => {
                        ui.label(
                            RichText::new("Probing local MCP server status…")
                                .size(12.0)
                                .color(tokens.text_muted),
                        );
                    }
                }
            });

        if let Some(err) = &snapshot.last_error {
            ui.add_space(8.0);
            Frame::new()
                .fill(color_with_alpha(tokens.accent_coral, 24))
                .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_coral, 110)))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(err).size(12.0).color(tokens.accent_coral));
                });
        }

        ui.add_space(10.0);

        // Controls row: Start / Stop / Restart
        let is_running = matches!(snapshot.status, Some(ServerStatus::Running(_)));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if !is_running {
                let start_label = snapshot.busy.as_deref().unwrap_or("Start Server");
                let start_resp = ui.add_enabled(
                    !is_busy,
                    StyledButton::new(
                        tokens,
                        start_label,
                        ButtonTone::SolidAccent(tokens.accent_mint),
                    )
                    .font_size(12.5)
                    .strong()
                    .corner_radius(8)
                    .min_size(egui::vec2(115.0, 32.0)),
                );
                claim_form_entry_focus(ui, &start_resp);
                if start_resp.clicked() {
                    actions.start = true;
                }
            }

            if is_running {
                let stop_resp = ui.add_enabled(
                    !is_busy,
                    StyledButton::new(
                        tokens,
                        "Stop",
                        ButtonTone::SoftAccent(tokens.accent_coral),
                    )
                    .font_size(12.5)
                    .strong()
                    .corner_radius(8)
                    .min_size(egui::vec2(82.0, 32.0)),
                );
                claim_form_entry_focus(ui, &stop_resp);
                if stop_resp.clicked() {
                    actions.stop = true;
                }
            }

            let restart_label = if is_busy {
                snapshot.busy.as_deref().unwrap_or("Working…")
            } else {
                "Restart"
            };
            if ui
                .add_enabled(
                    !is_busy,
                    StyledButton::new(tokens, restart_label, ButtonTone::Secondary)
                        .font_size(12.5)
                        .strong()
                        .text_color(tokens.text_primary)
                        .corner_radius(8)
                        .min_size(egui::vec2(96.0, 32.0)),
                )
                .clicked()
            {
                actions.restart = true;
            }
        });
    });
}

fn render_settings_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    snapshot: &McpSnapshot,
    state: &mut McpServerViewState,
    actions: &mut McpServerActions,
) {
    let is_busy = snapshot.busy.is_some();

    section_card(ui, tokens, |ui| {
        ui.label(
            RichText::new("Server Settings")
                .size(15.0)
                .strong()
                .color(tokens.text_primary),
        );
        ui.add_space(8.0);

        let autostart_cb = ui.checkbox(
            &mut data.settings.mcp_autostart,
            RichText::new("Auto-start background server when SquadDeck opens")
                .size(12.5)
                .color(tokens.text_primary),
        );
        enhance_checkbox_focus(ui, &autostart_cb, tokens);
        if autostart_cb.changed() {
            actions.dirty = true;
        }

        ui.add_space(10.0);

        ui.horizontal(|ui| {
            let port_lbl = ui.label(
                RichText::new("Localhost Port")
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            let port_resp = ui
                .add(
                    egui::TextEdit::singleline(&mut state.port_input)
                        .desired_width(90.0)
                        .margin(Margin::symmetric(8, 5)),
                )
                .labelled_by(port_lbl.id);
            enhance_standard_focus(ui, &port_resp, 6, tokens);
            claim_focus_slot(ui, &port_resp, FOCUS_SLOT_MCP_PORT);
            if port_resp.changed() {
                state.port_error = None;
            }
            let submit_port = !is_busy
                && port_resp.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));

            let save_clicked = ui
                .add_enabled(
                    !is_busy,
                    StyledButton::new(tokens, "Save & Restart", ButtonTone::Primary)
                        .font_size(12.0)
                        .strong()
                        .corner_radius(7)
                        .min_size(egui::vec2(120.0, 28.0)),
                )
                .clicked();

            if save_clicked || submit_port {
                match state.port_input.trim().parse::<u16>() {
                    Ok(p) if p >= 1024 => {
                        state.port_error = None;
                        actions.apply_port = Some(p);
                    }
                    _ => {
                        state.port_error =
                            Some("Enter a valid port between 1024 and 65535.".to_string());
                        state.port_error_trigger = state.port_error_trigger.wrapping_add(1).max(1);
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_MCP_PORT);
                        actions.toast = Some((
                            "Port must be a number between 1024 and 65535.".to_string(),
                            tokens.accent_coral,
                        ));
                    }
                }
            }
            ui.label(
                RichText::new("(1024–65535)")
                    .size(11.0)
                    .color(tokens.text_muted),
            );
        });
        if let Some(err) = &state.port_error {
            ui.add_space(6.0);
            let enter_t = entrance_progress(
                ui.ctx(),
                egui::Id::unique(("mcp_port_err_enter", state.port_error_trigger)),
                DURATION_FAST,
            );
            let shake_x = shake_offset_x(
                ui.ctx(),
                egui::Id::unique("mcp_port_err_shake"),
                state.port_error_trigger,
            );
            with_slide_fade(ui, enter_t, egui::vec2(0.0, -4.0), |ui| {
                if shake_x.abs() > 0.05 {
                    ui.with_visual_transform(
                        TSTransform::from_translation(egui::vec2(shake_x, 0.0)),
                        |ui| {
                            ui.label(RichText::new(err).size(11.5).color(tokens.accent_coral));
                        },
                    );
                } else {
                    ui.scope(|ui| {
                        ui.label(RichText::new(err).size(11.5).color(tokens.accent_coral));
                    });
                }
            });
        }
    });
}

fn render_connect_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    port: u16,
    actions: &mut McpServerActions,
) {
    let url = endpoint_url(port);
    let claude_cmd = format!("claude mcp add --transport http squaddeck {url}");
    let json_snippet = format!(
        "{{\n  \"mcpServers\": {{\n    \"squaddeck\": {{\n      \"url\": \"{url}\"\n    }}\n  }}\n}}"
    );
    let exe_display = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "squaddeck".to_string());
    let stdio_cmd = format!("{exe_display} mcp stdio");

    section_card(ui, tokens, |ui| {
        ui.label(
            RichText::new("Connect Your Agent")
                .size(15.0)
                .strong()
                .color(tokens.text_primary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Add SquadDeck once to your AI coding tool. It exposes list_missions, get_mission, get_repo_context, submit_report, and set_mission_status.",
            )
            .size(12.0)
            .color(tokens.text_secondary),
        );

        ui.add_space(10.0);

        // Endpoint URL
        snippet_block(
            ui,
            tokens,
            "Streamable HTTP Endpoint",
            "Copy URL",
            &url,
            actions,
            "Copied MCP endpoint URL",
        );

        ui.add_space(8.0);

        // Claude Code CLI
        snippet_block(
            ui,
            tokens,
            "Claude Code CLI",
            "Copy",
            &claude_cmd,
            actions,
            "Copied Claude Code setup command",
        );

        ui.add_space(8.0);

        // Cursor / Windsurf / JSON config
        snippet_block(
            ui,
            tokens,
            "Cursor / Windsurf / MCP JSON Config",
            "Copy",
            &json_snippet,
            actions,
            "Copied MCP JSON config",
        );

        ui.add_space(8.0);

        // stdio fallback
        snippet_block(
            ui,
            tokens,
            "stdio Fallback Command",
            "Copy",
            &stdio_cmd,
            actions,
            "Copied stdio command",
        );
    });
}

fn render_logs_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    snapshot: &McpSnapshot,
    state: &mut McpServerViewState,
    actions: &mut McpServerActions,
) {
    let is_busy = snapshot.busy.is_some();

    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Live Server Logs")
                    .size(15.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            let log_path_str = snapshot.log_path.display().to_string();
            if !log_path_str.is_empty() {
                let file_name = snapshot
                    .log_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("server.log");
                ui.label(
                    RichText::new(file_name)
                        .size(11.0)
                        .monospace()
                        .color(tokens.text_muted),
                )
                .on_hover_text(&log_path_str);
            }

            right_aligned_horizontal(ui, "mcp_logs_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                let scroll_cb = ui.checkbox(
                    &mut state.auto_scroll,
                    RichText::new("Auto-scroll")
                        .size(11.5)
                        .color(tokens.text_secondary),
                );
                enhance_checkbox_focus(ui, &scroll_cb, tokens);

                if ui
                    .add(
                        StyledButton::new(tokens, "Copy Logs", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    actions.copy_text = Some(snapshot.log_lines.join("\n"));
                    actions.toast = Some(("Copied server logs".to_string(), tokens.accent_sky));
                }

                if ui
                    .add_enabled(
                        !is_busy,
                        StyledButton::new(tokens, "Clear", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(6),
                    )
                    .clicked()
                {
                    actions.clear_logs = true;
                }
            });
        });

        ui.add_space(6.0);

        ui.horizontal(|ui| {
            let filter_resp = ui.add(
                egui::TextEdit::singleline(&mut state.log_filter)
                    .hint_text("Filter logs (e.g. tool, WARN, ERROR)...")
                    .desired_width(260.0)
                    .margin(Margin::symmetric(8, 4)),
            );
            enhance_standard_focus(ui, &filter_resp, 6, tokens);
            claim_focus_slot(ui, &filter_resp, FOCUS_SLOT_MCP_LOG_FILTER);
            if !state.log_filter.is_empty()
                && ui
                    .add(
                        StyledButton::new(tokens, "×", ButtonTone::Ghost)
                            .font_size(12.0)
                            .text_color(tokens.text_muted)
                            .selected_accent(tokens.accent_coral)
                            .corner_radius(6)
                            .min_size(egui::vec2(22.0, 22.0))
                            .padding(egui::vec2(4.0, 2.0))
                            .accessible_label("Clear log filter"),
                    )
                    .on_hover_text("Clear log filter")
                    .clicked()
            {
                state.log_filter.clear();
                request_focus_slot(ui.ctx(), FOCUS_SLOT_MCP_LOG_FILTER);
            }
        });

        ui.add_space(8.0);

        let filter_lower = state.log_filter.trim().to_ascii_lowercase();
        let visible_lines: Vec<&String> = snapshot
            .log_lines
            .iter()
            .filter(|line| {
                filter_lower.is_empty() || line.to_ascii_lowercase().contains(&filter_lower)
            })
            .collect();

        Frame::new()
            .fill(tokens.bg_input)
            .stroke(Stroke::new(1.0, tokens.border_subtle))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ScrollArea::vertical()
                    .id_salt("mcp_server_logs_scroll")
                    .max_height(260.0)
                    .min_scrolled_height(180.0)
                    .auto_shrink([false, false])
                    .stick_to_bottom(state.auto_scroll)
                    .show(ui, |ui| {
                        if visible_lines.is_empty() {
                            ui.add_space(16.0);
                            let empty_msg = if snapshot.log_lines.is_empty() {
                                "No server logs yet. Start the MCP server or connect an agent to see live activity."
                            } else {
                                "No log lines match the current filter."
                            };
                            ui.label(
                                RichText::new(empty_msg)
                                    .size(12.0)
                                    .color(tokens.text_muted),
                            );
                        } else {
                            for line in visible_lines {
                                let color = log_line_color(tokens, line);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line.as_str())
                                            .size(11.5)
                                            .monospace()
                                            .color(color),
                                    )
                                    .wrap(),
                                );
                            }
                        }
                    });
            });
    });
}

fn snippet_block(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    title: &str,
    btn_label: &str,
    content: &str,
    actions: &mut McpServerActions,
    toast_msg: &str,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .size(11.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    StyledButton::new(tokens, btn_label, ButtonTone::Secondary)
                        .font_size(11.0)
                        .corner_radius(6)
                        .padding(egui::vec2(8.0, 4.0)),
                )
                .on_hover_text(format!("Copy {title}"))
                .clicked()
            {
                actions.copy_text = Some(content.to_string());
                actions.toast = Some((toast_msg.to_string(), tokens.accent_sky));
            }
        });
    });
    ui.add_space(3.0);
    Frame::new()
        .fill(tokens.bg_input)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(content)
                        .size(11.5)
                        .monospace()
                        .color(tokens.text_primary),
                )
                .wrap(),
            );
        });
}

fn status_dot_pill(ui: &mut Ui, label: &str, color: Color32, pulse_active: bool) {
    Frame::new()
        .fill(color_with_alpha(color, 32))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 110)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), Sense::hover());
                paint_pulsing_status_dot(ui, dot_rect.center(), 3.2, color, pulse_active);
                ui.label(RichText::new(label).size(10.5).strong().color(color));
            });
        });
}

fn meta_kv(ui: &mut Ui, tokens: &ThemeTokens, key: &str, val: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new(format!("{key}:"))
                .size(11.5)
                .color(tokens.text_muted),
        );
        ui.label(
            RichText::new(val)
                .size(11.5)
                .strong()
                .monospace()
                .color(tokens.text_primary),
        );
    });
}

fn log_line_color(tokens: &ThemeTokens, line: &str) -> Color32 {
    if line.contains(" ERROR ") {
        tokens.accent_coral
    } else if line.contains(" WARN ") {
        tokens.accent_amber
    } else {
        tokens.text_secondary
    }
}

fn format_uptime(started_at: DateTime<Utc>) -> String {
    let secs = (Utc::now() - started_at).num_seconds().max(0);
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let rem_secs = secs % 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m {rem_secs}s")
    } else {
        format!("{rem_secs}s")
    }
}
