use egui::{
    CornerRadius, FontId, Frame, Margin, Order, RichText, ScrollArea, Sense, Stroke, TextFormat,
    text::LayoutJob,
};
use uuid::Uuid;

use crate::fuzzy::fuzzy_match;
use crate::storage::AppData;

use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{badge_pill, keycap, shortcut_label};

#[derive(Debug, Clone)]
pub enum PaletteAction {
    NewPrReview,
    CopyPromptAndWrite,
    CopyFullPrompt,
    MarkMissionDone,
    ToggleTheme,
    CycleAgentAutonomy,
    ToggleSprint,
    ExportAgentsMd,
    RestoreSamplePresets,
    GoToRepos,
    GoToTemplates,
    GoToMcpServer,
    RestartMcpServer,
    SelectMission(Uuid),
    SwitchRepo(Uuid),
    SwitchTemplate(Uuid),
}

#[derive(Debug, Clone)]
struct PaletteEntry {
    category: &'static str,
    title: String,
    subtitle: String,
    action: PaletteAction,
}

#[derive(Default)]
pub struct CommandPaletteState {
    pub is_open: bool,
    pub query: String,
    pub selected_index: usize,
    just_opened: bool,
}

impl CommandPaletteState {
    pub fn open(&mut self) {
        self.is_open = true;
        self.query.clear();
        self.selected_index = 0;
        self.just_opened = true;
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.query.clear();
        self.selected_index = 0;
        self.just_opened = false;
    }
}

pub fn render_command_palette(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    state: &mut CommandPaletteState,
    data: &AppData,
) -> Option<PaletteAction> {
    if !state.is_open {
        return None;
    }

    let entries = build_entries(data);
    let mut matched: Vec<(PaletteEntry, Vec<usize>, i32)> = entries
        .into_iter()
        .filter_map(|entry| {
            let title_match = fuzzy_match(&state.query, &entry.title);
            let subtitle_match = fuzzy_match(&state.query, &entry.subtitle);
            match (title_match, subtitle_match) {
                (Some(tm), Some(sm)) => Some((entry, tm.indices, tm.score.max(sm.score - 4))),
                (Some(tm), None) => Some((entry, tm.indices, tm.score)),
                (None, Some(sm)) => Some((entry, Vec::new(), sm.score - 6)),
                (None, None) => None,
            }
        })
        .collect();

    if !state.query.trim().is_empty() {
        matched.sort_by_key(|a| std::cmp::Reverse(a.2));
    }

    if matched.is_empty() {
        state.selected_index = 0;
    } else if state.selected_index >= matched.len() {
        state.selected_index = matched.len() - 1;
    }

    // Handle keyboard navigation exclusively while palette is open
    let mut triggered_action = None;
    let mut close_requested = false;
    let mut selection_moved = false;

    ctx.input(|i| {
        if i.key_pressed(egui::Key::Escape) {
            close_requested = true;
        } else if i.key_pressed(egui::Key::ArrowDown) && !matched.is_empty() {
            state.selected_index = (state.selected_index + 1) % matched.len();
            selection_moved = true;
        } else if i.key_pressed(egui::Key::ArrowUp) && !matched.is_empty() {
            state.selected_index = if state.selected_index == 0 {
                matched.len() - 1
            } else {
                state.selected_index - 1
            };
            selection_moved = true;
        } else if i.key_pressed(egui::Key::Enter) && !matched.is_empty() {
            triggered_action = Some(matched[state.selected_index].0.action.clone());
        }
    });

    if close_requested {
        state.close();
        return None;
    }
    if let Some(act) = triggered_action {
        state.close();
        return Some(act);
    }

    // Dimmed backdrop
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("command_palette_backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, color_with_alpha(egui::Color32::BLACK, 145));
            if resp.clicked() {
                close_requested = true;
            }
        });

    if close_requested {
        state.close();
        return None;
    }

    let mut clicked_action = None;
    egui::Area::new(egui::Id::unique("command_palette_modal"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 92.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(tokens.bg_surface)
                .stroke(Stroke::new(1.5, tokens.border_focus))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(600.0);

                    // Search input
                    ui.horizontal(|ui| {
                        let edit = egui::TextEdit::singleline(&mut state.query)
                            .hint_text("Jump to a PR, repo, template, or action...")
                            .desired_width(515.0)
                            .margin(Margin::symmetric(10, 8));
                        let resp = ui.add(edit);
                        if state.just_opened {
                            resp.request_focus();
                            state.just_opened = false;
                        }
                        keycap(ui, tokens, "ESC");
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);

                    ScrollArea::vertical()
                        .id_salt("command_palette_results")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if matched.is_empty() {
                                ui.add_space(12.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("No matching commands or items.")
                                            .size(12.5)
                                            .color(tokens.text_muted),
                                    );
                                });
                                ui.add_space(12.0);
                                return;
                            }

                            for (idx, (entry, indices, _score)) in matched.iter().enumerate() {
                                let selected = idx == state.selected_index;
                                let fill = if selected {
                                    color_with_alpha(tokens.accent_primary, 40)
                                } else {
                                    tokens.bg_surface
                                };
                                let stroke = if selected {
                                    Stroke::new(1.0, tokens.accent_primary)
                                } else {
                                    Stroke::NONE
                                };

                                let row = Frame::new()
                                    .fill(fill)
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let cat_color = match entry.category {
                                                "ACTION" => tokens.accent_primary,
                                                "PR" => tokens.accent_sky,
                                                "REPO" => tokens.accent_mint,
                                                "TEMPLATE" => tokens.accent_amber,
                                                _ => tokens.text_secondary,
                                            };
                                            badge_pill(ui, entry.category, cat_color);

                                            let job = highlighted_layout_job(
                                                &entry.title,
                                                indices,
                                                tokens,
                                            );
                                            ui.label(job);

                                            if !entry.subtitle.is_empty() {
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(&entry.subtitle)
                                                                .size(11.0)
                                                                .color(tokens.text_muted),
                                                        );
                                                    },
                                                );
                                            }
                                        });
                                    });

                                if selected && selection_moved {
                                    row.response.scroll_to_me(Some(egui::Align::Center));
                                }

                                if row.response.interact(Sense::click()).clicked() {
                                    clicked_action = Some(entry.action.clone());
                                }
                            }
                        });

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Up/Down navigate   |   Enter run   |   Esc close")
                                .size(11.0)
                                .color(tokens.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} result(s)", matched.len()))
                                    .size(11.0)
                                    .color(tokens.text_muted),
                            );
                        });
                    });
                });
        });

    if let Some(act) = clicked_action {
        state.close();
        return Some(act);
    }

    None
}

fn highlighted_layout_job(
    text: &str,
    matched_indices: &[usize],
    tokens: &ThemeTokens,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let normal_fmt = TextFormat {
        font_id: FontId::proportional(13.0),
        color: tokens.text_primary,
        ..Default::default()
    };
    let highlight_fmt = TextFormat {
        font_id: FontId::proportional(13.0),
        color: tokens.accent_primary,
        background: color_with_alpha(tokens.accent_primary, 32),
        ..Default::default()
    };

    for (char_idx, ch) in text.chars().enumerate() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        if matched_indices.contains(&char_idx) {
            job.append(s, 0.0, highlight_fmt.clone());
        } else {
            job.append(s, 0.0, normal_fmt.clone());
        }
    }
    job
}

fn build_entries(data: &AppData) -> Vec<PaletteEntry> {
    let mut out = vec![
        PaletteEntry {
            category: "ACTION",
            title: "New PR Review (Step 1)".to_string(),
            subtitle: shortcut_label("N"),
            action: PaletteAction::NewPrReview,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Copy Prompt for My Agent & Write .md".to_string(),
            subtitle: shortcut_label("Enter"),
            action: PaletteAction::CopyPromptAndWrite,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Copy Full Self-Contained Prompt".to_string(),
            subtitle: format!("Shift+{}", shortcut_label("Enter")),
            action: PaletteAction::CopyFullPrompt,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Mark Current PR Done / Reopen".to_string(),
            subtitle: shortcut_label("D"),
            action: PaletteAction::MarkMissionDone,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Start / Pause Focus Sprint".to_string(),
            subtitle: "Timer".to_string(),
            action: PaletteAction::ToggleSprint,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Cycle Agent Autonomy (Autonomous / Guided / Strict)".to_string(),
            subtitle: "Freedom".to_string(),
            action: PaletteAction::CycleAgentAutonomy,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Toggle Dark / Light Theme".to_string(),
            subtitle: "Appearance".to_string(),
            action: PaletteAction::ToggleTheme,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Export Active Repo AGENTS.md (Copy)".to_string(),
            subtitle: "Clipboard".to_string(),
            action: PaletteAction::ExportAgentsMd,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Restore Sample Presets".to_string(),
            subtitle: "Idempotent".to_string(),
            action: PaletteAction::RestoreSamplePresets,
        },
        PaletteEntry {
            category: "VIEW",
            title: "Open My Repos".to_string(),
            subtitle: format!("{} repos", data.repos.len()),
            action: PaletteAction::GoToRepos,
        },
        PaletteEntry {
            category: "VIEW",
            title: "Open My Templates".to_string(),
            subtitle: format!("{} templates", data.templates.len()),
            action: PaletteAction::GoToTemplates,
        },
        PaletteEntry {
            category: "VIEW",
            title: "Open MCP Server & Logs".to_string(),
            subtitle: format!("Port {}", data.settings.mcp_port),
            action: PaletteAction::GoToMcpServer,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Restart MCP Server".to_string(),
            subtitle: "Background daemon".to_string(),
            action: PaletteAction::RestartMcpServer,
        },
    ];

    for m in &data.missions {
        let title = if !m.title.trim().is_empty() {
            m.title.clone()
        } else if let Some(check) = m.extra_checks.iter().find(|c| !c.trim().is_empty()) {
            check.trim().to_string()
        } else if let Some(tpl) = m
            .template_id
            .and_then(|tid| data.templates.iter().find(|t| t.id == tid))
            && !tpl.name.trim().is_empty()
        {
            tpl.name.clone()
        } else {
            "New PR Review".to_string()
        };
        out.push(PaletteEntry {
            category: "PR",
            title,
            subtitle: m.status.label().to_string(),
            action: PaletteAction::SelectMission(m.id),
        });
    }

    for r in &data.repos {
        out.push(PaletteEntry {
            category: "REPO",
            title: format!("Use Repo: {}", r.name),
            subtitle: r.slug.clone(),
            action: PaletteAction::SwitchRepo(r.id),
        });
    }

    for t in &data.templates {
        out.push(PaletteEntry {
            category: "TEMPLATE",
            title: format!("Use Template: {}", t.name),
            subtitle: format!("{} agents", t.steps.len()),
            action: PaletteAction::SwitchTemplate(t.id),
        });
    }

    out
}
