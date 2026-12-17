use egui::{
    CornerRadius, FontId, Frame, Margin, Modifiers, Order, RichText, ScrollArea, Sense, Shadow,
    Shape, Stroke, StrokeKind, TextFormat, text::LayoutJob,
};
use uuid::Uuid;

use crate::fuzzy::fuzzy_match;
use crate::model::{MissionStatus, is_mission_group_done_in};
use crate::open_in::is_open_target_available;
use crate::storage::AppData;
use crate::updater::UpdateCandidate;

use super::motion::{
    DURATION_MEDIUM, DURATION_MICRO, anim_bool, anim_rect, entrance_progress,
    paint_left_accent_bar, reset_anim_rect,
};
use super::theme::{ThemeTokens, blend_color, color_with_alpha};
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, restore_focus_id, set_keyboard_focus_visible,
    shortcut_label,
};

#[derive(Debug, Clone)]
pub enum PaletteAction {
    GoToHome,
    GoToMissions,
    GoToPortsConfig,
    FindInPage,
    NewPrReview,
    StartNextPass,
    DuplicateCurrentPr,
    CopyPromptAndWrite,
    CopyFullPrompt,
    MarkMissionDone,
    ToggleTheme,
    ToggleSprint,
    CycleWorkspaceFocus,
    ExportAgentsMd,
    NewRepo,
    NewPlaybook,
    GoToRepos,
    GoToPlaybooks,
    SelectMission(Uuid),
    SwitchRepo(Uuid),
    SwitchPlaybook(Uuid),
    OpenWorktreeIn(String),
    ApplyUpdate,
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
    open_generation: u64,
    last_query_for_anim: String,
    restore_focus_id: Option<egui::Id>,
    available_open_targets_gen: u64,
    available_open_target_ids: Vec<String>,
}

impl CommandPaletteState {
    pub fn open(&mut self) {
        self.open_with_restore(None);
    }

    pub fn open_with_restore(&mut self, prev_focus: Option<egui::Id>) {
        self.is_open = true;
        self.query.clear();
        self.last_query_for_anim.clear();
        self.selected_index = 0;
        self.just_opened = true;
        self.open_generation = self.open_generation.wrapping_add(1);
        self.restore_focus_id = prev_focus;
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.query.clear();
        self.selected_index = 0;
        self.just_opened = false;
    }

    pub fn take_restore_focus(&mut self) -> Option<egui::Id> {
        self.restore_focus_id.take()
    }
}

pub fn render_command_palette(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    state: &mut CommandPaletteState,
    data: &AppData,
    available_update: Option<&UpdateCandidate>,
) -> Option<PaletteAction> {
    if !state.is_open {
        return None;
    }

    if state.available_open_targets_gen != state.open_generation {
        state.available_open_target_ids = data
            .settings
            .open_targets
            .iter()
            .filter(|t| t.enabled && is_open_target_available(t))
            .map(|t| t.id.clone())
            .collect();
        state.available_open_targets_gen = state.open_generation;
    }

    let entries = build_entries(data, &state.available_open_target_ids, available_update);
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

    ctx.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, egui::Key::Escape) {
            close_requested = true;
        } else if !matched.is_empty()
            && (i.consume_key(Modifiers::NONE, egui::Key::ArrowUp)
                || i.consume_key(Modifiers::SHIFT, egui::Key::Tab))
        {
            state.selected_index = if state.selected_index == 0 {
                matched.len() - 1
            } else {
                state.selected_index - 1
            };
            selection_moved = true;
        } else if !matched.is_empty()
            && (i.consume_key(Modifiers::NONE, egui::Key::ArrowDown)
                || i.consume_key(Modifiers::NONE, egui::Key::Tab))
        {
            state.selected_index = (state.selected_index + 1) % matched.len();
            selection_moved = true;
        } else if !matched.is_empty() && i.consume_key(Modifiers::NONE, egui::Key::PageDown) {
            state.selected_index = (state.selected_index + 5).min(matched.len() - 1);
            selection_moved = true;
        } else if !matched.is_empty() && i.consume_key(Modifiers::NONE, egui::Key::PageUp) {
            state.selected_index = state.selected_index.saturating_sub(5);
            selection_moved = true;
        } else if !matched.is_empty()
            && state.query.is_empty()
            && i.consume_key(Modifiers::NONE, egui::Key::Home)
        {
            state.selected_index = 0;
            selection_moved = true;
        } else if !matched.is_empty()
            && state.query.is_empty()
            && i.consume_key(Modifiers::NONE, egui::Key::End)
        {
            state.selected_index = matched.len() - 1;
            selection_moved = true;
        } else if !matched.is_empty() && i.consume_key(Modifiers::NONE, egui::Key::Enter) {
            triggered_action = Some(matched[state.selected_index].0.action.clone());
        }
    });

    if close_requested {
        state.close();
        if let Some(prev) = state.take_restore_focus() {
            restore_focus_id(ctx, prev);
        }
        return None;
    }
    if let Some(act) = triggered_action {
        set_keyboard_focus_visible(ctx, true);
        state.close();
        return Some(act);
    }

    let mut clicked_action = None;
    let modal_id = egui::Id::unique("command_palette_modal");
    let open_t = entrance_progress(
        ctx,
        egui::Id::unique(("command_palette_enter", state.open_generation)),
        DURATION_MEDIUM,
    );
    let sel_rect_anim_id = egui::Id::unique(("command_palette_sel_rect", state.open_generation));
    if state.last_query_for_anim != state.query {
        state.last_query_for_anim = state.query.clone();
        reset_anim_rect(ctx, sel_rect_anim_id);
    }

    let backdrop_alpha = (145.0 * open_t).round() as u8;
    let modal_y = 78.0 + 14.0 * open_t;
    let modal_shadow_alpha =
        ((if tokens.is_dark { 140.0 } else { 55.0 }) * open_t).round() as u8;

    let modal_resp = egui::Modal::new(modal_id)
        .area(
            egui::Area::new(modal_id)
                .kind(egui::UiKind::Modal)
                .order(Order::Foreground)
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, modal_y)),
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
                    color_with_alpha(tokens.border_focus, (255.0 * open_t).round() as u8),
                ))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .shadow(Shadow {
                    offset: [0, 10],
                    blur: 28,
                    spread: 0,
                    color: color_with_alpha(egui::Color32::BLACK, modal_shadow_alpha),
                }),
        )
        .show(ctx, |ui| {
            if open_t < 0.999 {
                ui.multiply_opacity(open_t.clamp(0.05, 1.0));
            }
            ui.set_width(600.0);

            // Search input + clickable ESC button
            ui.horizontal(|ui| {
                let edit = egui::TextEdit::singleline(&mut state.query)
                    .hint_text("Search tasks, repos, playbooks, actions...")
                    .desired_width(515.0)
                    .margin(Margin::symmetric(10, 8))
                    .lock_focus(true);
                let resp = ui.add(edit);
                if state.just_opened || !resp.has_focus() {
                    resp.request_focus();
                    state.just_opened = false;
                }
                if ui
                    .add(
                        StyledButton::new(tokens, "ESC", ButtonTone::Secondary)
                            .font_size(10.5)
                            .monospace()
                            .fill_override(tokens.bg_input)
                            .corner_radius(5)
                            .padding(egui::vec2(6.0, 3.0))
                            .accessible_label("Close command palette"),
                    )
                    .on_hover_text("Close (Esc)")
                    .clicked()
                {
                    close_requested = true;
                }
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
                                RichText::new("No matches.")
                                    .size(12.5)
                                    .color(tokens.text_muted),
                            );
                        });
                        ui.add_space(12.0);
                        return;
                    }

                    // Reserve background slots so the active row highlight glides smoothly across items.
                    let sel_fill_slot = ui.painter().add(Shape::Noop);
                    let sel_stroke_slot = ui.painter().add(Shape::Noop);
                    let mut selected_target_rect = None;
                    let mut selected_row_pressed = false;
                    let mut selected_row_hovered = false;

                    for (idx, (entry, indices, _score)) in matched.iter().enumerate() {
                        let selected = idx == state.selected_index;
                        let radius = CornerRadius::same(7);
                        let mut prepared = Frame::new()
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(Stroke::new(1.0, egui::Color32::TRANSPARENT))
                            .corner_radius(radius)
                            .inner_margin(Margin::symmetric(10, 6))
                            .begin(ui);

                        prepared
                            .content_ui
                            .set_min_width(prepared.content_ui.available_width());
                        let mut title_label_id = None;
                        prepared.content_ui.horizontal(|ui| {
                            let cat_color = match entry.category {
                                "APP" | "ACTION" => tokens.accent_primary,
                                "TASK" => tokens.accent_sky,
                                "REPO" => tokens.accent_mint,
                                "TEMPLATE" => tokens.accent_amber,
                                _ => tokens.text_secondary,
                            };
                            badge_pill(ui, entry.category, cat_color);

                            let job = highlighted_layout_job(&entry.title, indices, tokens);
                            title_label_id =
                                Some(ui.add(egui::Label::new(job).selectable(false)).id);

                            if !entry.subtitle.is_empty() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&entry.subtitle)
                                                    .size(11.0)
                                                    .color(tokens.text_muted),
                                            )
                                            .selectable(false),
                                        );
                                    },
                                );
                            }
                        });

                        let outer_rect =
                            prepared.frame.outer_rect(prepared.content_ui.min_rect());
                        let row_resp = ui.allocate_rect(outer_rect, Sense::CLICK);
                        let hovered = row_resp.hovered();
                        let pressed = row_resp.is_pointer_button_down_on();
                        let hover_t = anim_bool(
                            ui.ctx(),
                            egui::Id::unique(("cmd_palette_row_hover", state.open_generation, idx)),
                            hovered && !selected,
                            DURATION_MICRO,
                        );

                        if selected {
                            selected_target_rect = Some(row_resp.rect);
                            selected_row_pressed = pressed;
                            selected_row_hovered = hovered;
                            prepared.frame.fill = egui::Color32::TRANSPARENT;
                            prepared.frame.stroke = Stroke::NONE;
                        } else if pressed {
                            prepared.frame.fill = color_with_alpha(
                                tokens.accent_primary,
                                if tokens.is_dark { 62 } else { 48 },
                            );
                            prepared.frame.stroke = Stroke::new(1.1, tokens.accent_primary);
                        } else {
                            prepared.frame.fill = blend_color(
                                egui::Color32::TRANSPARENT,
                                tokens.hover_surface(),
                                hover_t,
                            );
                            prepared.frame.stroke = if hover_t > 0.02 {
                                Stroke::new(
                                    1.0,
                                    color_with_alpha(
                                        tokens.accent_primary,
                                        (130.0 * hover_t).round() as u8,
                                    ),
                                )
                            } else {
                                Stroke::NONE
                            };
                        }
                        prepared.paint(ui);

                        row_resp.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Button, true, selected, "")
                        });
                        let row_resp = if let Some(lbl_id) = title_label_id {
                            row_resp.labelled_by(lbl_id)
                        } else {
                            row_resp
                        };

                        if hovered {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }

                        if selected && selection_moved {
                            row_resp.scroll_to_me(Some(egui::Align::Center));
                        }

                        if row_resp.clicked() {
                            clicked_action = Some(entry.action.clone());
                        }
                    }

                    if let Some(target_rect) = selected_target_rect {
                        let gliding = anim_rect(ui.ctx(), sel_rect_anim_id, target_rect, 0.11);
                        let radius = CornerRadius::same(7);
                        let fill_alpha = if selected_row_pressed {
                            if tokens.is_dark { 62 } else { 48 }
                        } else if selected_row_hovered {
                            50
                        } else {
                            40
                        };
                        ui.painter().set(
                            sel_fill_slot,
                            Shape::rect_filled(
                                gliding,
                                radius,
                                color_with_alpha(tokens.accent_primary, fill_alpha),
                            ),
                        );
                        ui.painter().set(
                            sel_stroke_slot,
                            Shape::rect_stroke(
                                gliding,
                                radius,
                                Stroke::new(1.1, tokens.accent_primary),
                                StrokeKind::Inside,
                            ),
                        );
                        paint_left_accent_bar(ui.painter(), gliding, tokens.accent_primary, 1.0);
                    }
                });
        });

    if modal_resp.should_close() || close_requested {
        state.close();
        if let Some(prev) = state.take_restore_focus() {
            restore_focus_id(ctx, prev);
        }
        return None;
    }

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

fn build_entries(
    data: &AppData,
    available_open_target_ids: &[String],
    available_update: Option<&UpdateCandidate>,
) -> Vec<PaletteEntry> {
    let mut out = Vec::new();
    if let Some(update) = available_update {
        out.push(PaletteEntry {
            category: "UPDATE",
            title: "Restart to Update ShipDeck".to_string(),
            subtitle: update.button_label(),
            action: PaletteAction::ApplyUpdate,
        });
    }
    out.extend([
        PaletteEntry {
            category: "APP",
            title: "Apps".to_string(),
            subtitle: "Home".to_string(),
            action: PaletteAction::GoToHome,
        },
        PaletteEntry {
            category: "APP",
            title: "Tasks".to_string(),
            subtitle: "Tasks".to_string(),
            action: PaletteAction::GoToMissions,
        },
        PaletteEntry {
            category: "APP",
            title: "PortsConfig".to_string(),
            subtitle: "Ports".to_string(),
            action: PaletteAction::GoToPortsConfig,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Find in Page".to_string(),
            subtitle: shortcut_label("F"),
            action: PaletteAction::FindInPage,
        },
        PaletteEntry {
            category: "ACTION",
            title: "New Task".to_string(),
            subtitle: shortcut_label("N"),
            action: PaletteAction::NewPrReview,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Start Next Pass".to_string(),
            subtitle: "Finish pass & carry requirements".to_string(),
            action: PaletteAction::StartNextPass,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Duplicate Task".to_string(),
            subtitle: "Combine all passes into one new task".to_string(),
            action: PaletteAction::DuplicateCurrentPr,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Copy Prompt".to_string(),
            subtitle: shortcut_label("Enter"),
            action: PaletteAction::CopyPromptAndWrite,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Copy Full Prompt".to_string(),
            subtitle: format!("Shift+{}", shortcut_label("Enter")),
            action: PaletteAction::CopyFullPrompt,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Toggle Task Done".to_string(),
            subtitle: shortcut_label("D"),
            action: PaletteAction::MarkMissionDone,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Toggle Sprint Timer".to_string(),
            subtitle: String::new(),
            action: PaletteAction::ToggleSprint,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Cycle Focus Region".to_string(),
            subtitle: "F6".to_string(),
            action: PaletteAction::CycleWorkspaceFocus,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Toggle Theme".to_string(),
            subtitle: String::new(),
            action: PaletteAction::ToggleTheme,
        },
        PaletteEntry {
            category: "ACTION",
            title: "Copy AGENTS.md".to_string(),
            subtitle: String::new(),
            action: PaletteAction::ExportAgentsMd,
        },
        PaletteEntry {
            category: "ACTION",
            title: "New Repo".to_string(),
            subtitle: "Save a repo profile".to_string(),
            action: PaletteAction::NewRepo,
        },
        PaletteEntry {
            category: "ACTION",
            title: "New Playbook".to_string(),
            subtitle: "Create reusable task guidance".to_string(),
            action: PaletteAction::NewPlaybook,
        },
        PaletteEntry {
            category: "VIEW",
            title: "Repos".to_string(),
            subtitle: format!("{}", data.repos.len()),
            action: PaletteAction::GoToRepos,
        },
        PaletteEntry {
            category: "VIEW",
            title: "Playbooks".to_string(),
            subtitle: format!("{}", data.playbooks.len()),
            action: PaletteAction::GoToPlaybooks,
        },
    ]);

    if let Some(selected_id) = data.settings.selected_mission_id
        && let Some(mission) = data.missions.iter().find(|m| m.id == selected_id)
        && (mission.worktree_path.is_some() || mission.attached_repo_path.is_some())
    {
        for target in data
            .settings
            .open_targets
            .iter()
            .filter(|t| t.enabled && available_open_target_ids.contains(&t.id))
        {
            out.push(PaletteEntry {
                category: "OPEN",
                title: format!("Open Worktree in {}", target.label),
                subtitle: target.subtitle(),
                action: PaletteAction::OpenWorktreeIn(target.id.clone()),
            });
        }
    }

    for m in &data.missions {
        let base_title = m.display_label(&data.playbooks, "New Task");
        let title = if m.is_follow_up_pass() {
            format!("{base_title} (Pass {})", m.effective_pass_number())
        } else {
            base_title
        };
        let is_multi_pass = data
            .missions
            .iter()
            .filter(|other| other.group_key() == m.group_key())
            .count()
            > 1;
        let status = if is_mission_group_done_in(&data.missions, m.group_key())
            || (is_multi_pass && m.status == MissionStatus::Done)
        {
            "Done"
        } else {
            "Active"
        };
        let subtitle = match m.attached_target_badge_and_label() {
            Some((badge, label)) => format!("{status} · {badge} {label}"),
            None => status.to_string(),
        };
        out.push(PaletteEntry {
            category: "TASK",
            title,
            subtitle,
            action: PaletteAction::SelectMission(m.id),
        });
    }

    for r in &data.repos {
        let name = if r.name.trim().is_empty() {
            "Untitled Repo"
        } else {
            r.name.trim()
        };
        out.push(PaletteEntry {
            category: "REPO",
            title: format!("Repo: {name}"),
            subtitle: r.slug.clone(),
            action: PaletteAction::SwitchRepo(r.id),
        });
    }

    for playbook in &data.playbooks {
        let name = if playbook.name.trim().is_empty() {
            "Untitled Playbook"
        } else {
            playbook.name.trim()
        };
        out.push(PaletteEntry {
            category: "PLAYBOOK",
            title: format!("Playbook: {name}"),
            subtitle: playbook.category.clone(),
            action: PaletteAction::SwitchPlaybook(playbook.id),
        });
    }

    out
}
