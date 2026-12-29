use egui::{
    CornerRadius, FontId, Frame, Margin, Modifiers, Order, RichText, ScrollArea, Sense, Shadow,
    Shape, Stroke, StrokeKind, TextFormat, text::LayoutJob,
};
use uuid::Uuid;

use crate::app::ActiveApp;
use crate::fuzzy::fuzzy_match;
use crate::model::{Mission, MissionStatus, is_mission_group_done};
use crate::open_in::is_open_target_available;
use crate::storage::AppData;
use crate::updater::UpdateCandidate;

use super::home::APP_LINKS;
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
    GoToApp(ActiveApp),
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
    CopyAndOpenWorktreeIn(String),
    KillPort(u16),
    ApplyUpdate,
    CheckForUpdates,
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
    reset_results_scroll: bool,
    results_scroll_offset: f32,
}

const PALETTE_ROW_HEIGHT: f32 = 36.0;

impl CommandPaletteState {
    pub fn open(&mut self) {
        self.open_with_restore(None);
    }

    pub fn open_with_restore(&mut self, prev_focus: Option<egui::Id>) {
        self.is_open = true;
        self.query.clear();
        self.last_query_for_anim.clear();
        self.selected_index = 0;
        self.reset_results_scroll = true;
        self.results_scroll_offset = 0.0;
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

    let mut matched = Vec::new();
    let enter_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Enter));
    let mut close_requested = false;
    let mut selection_moved = false;
    let mut end_pressed = false;
    let mut query_changed = false;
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
    let modal_shadow_alpha = ((if tokens.is_dark { 140.0 } else { 55.0 }) * open_t).round() as u8;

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
                query_changed = resp.changed();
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

            let entries = build_entries(data, &state.available_open_target_ids, available_update);
            matched = filter_entries(&state.query, entries);
            if query_changed {
                state.selected_index = 0;
            }
            clamp_selection(&mut state.selected_index, matched.len());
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
                } else if !matched.is_empty() && i.consume_key(Modifiers::NONE, egui::Key::PageDown)
                {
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
                    select_last(&mut state.selected_index, matched.len());
                    selection_moved = true;
                    end_pressed = true;
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);

            let mut result_scroll = ScrollArea::vertical()
                .id_salt("command_palette_results")
                .max_height(360.0)
                .auto_shrink([false, true]);
            if query_changed || state.reset_results_scroll {
                result_scroll = result_scroll.vertical_scroll_offset(0.0);
                state.reset_results_scroll = false;
            } else if end_pressed {
                let stride = PALETTE_ROW_HEIGHT + ui.spacing().item_spacing.y;
                result_scroll = result_scroll.vertical_scroll_offset(matched.len() as f32 * stride);
            } else if selection_moved {
                let stride = PALETTE_ROW_HEIGHT + ui.spacing().item_spacing.y;
                let item_top = state.selected_index as f32 * stride;
                let item_bottom = item_top + PALETTE_ROW_HEIGHT;
                let viewport_bottom = state.results_scroll_offset + 360.0;
                if item_top < state.results_scroll_offset {
                    result_scroll = result_scroll.vertical_scroll_offset(item_top);
                } else if item_bottom > viewport_bottom {
                    result_scroll = result_scroll.vertical_scroll_offset(item_bottom - 360.0);
                }
            }
            let result_output =
                result_scroll.show_rows(ui, PALETTE_ROW_HEIGHT, matched.len(), |ui, row_range| {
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

                    for idx in row_range {
                        let (entry, indices, _score) = &matched[idx];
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
                        prepared
                            .content_ui
                            .set_min_height(PALETTE_ROW_HEIGHT - 14.0);
                        let mut title_label_id = None;
                        prepared.content_ui.horizontal(|ui| {
                            let cat_color = match entry.category {
                                "APP" | "ACTION" => tokens.accent_primary,
                                "TASK" => tokens.accent_sky,
                                "REPO" | "OPEN" => tokens.accent_mint,
                                "PLAYBOOK" => tokens.accent_amber,
                                "PORT" => tokens.accent_coral,
                                _ => tokens.text_secondary,
                            };
                            badge_pill(ui, entry.category, cat_color);

                            let title_width = (ui.available_width() - 190.0).max(72.0);
                            let job = highlighted_layout_job(&entry.title, indices, tokens);
                            title_label_id = Some(
                                ui.allocate_ui_with_layout(
                                    egui::vec2(title_width, 18.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| ui.add(egui::Label::new(job).selectable(false).truncate()),
                                )
                                .inner
                                .on_hover_text(&entry.title)
                                .id,
                            );

                            if !entry.subtitle.is_empty() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.set_width(180.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&entry.subtitle)
                                                    .size(11.0)
                                                    .color(tokens.text_muted),
                                            )
                                            .selectable(false)
                                            .truncate(),
                                        )
                                        .on_hover_text(&entry.subtitle);
                                    },
                                );
                            }
                        });

                        let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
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
                            row_resp.scroll_to_me(None);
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
            state.results_scroll_offset = result_output.state.clamped_offset().y;
        });

    if modal_resp.should_close() || close_requested {
        state.close();
        if let Some(prev) = state.take_restore_focus() {
            restore_focus_id(ctx, prev);
        }
        return None;
    }

    if query_changed {
        clicked_action = None;
    }

    if enter_pressed && !matched.is_empty() {
        set_keyboard_focus_visible(ctx, true);
        let action = matched[state.selected_index].0.action.clone();
        state.close();
        return Some(action);
    }

    if let Some(act) = clicked_action {
        state.close();
        return Some(act);
    }

    None
}

fn parse_dynamic_kill_port_query(query: &str) -> Option<u16> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with(':') {
        return crate::ports::parse_port(trimmed).ok();
    }
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    match tokens.as_slice() {
        [verb, raw_port]
            if verb.eq_ignore_ascii_case("kill") || verb.eq_ignore_ascii_case("port") =>
        {
            crate::ports::parse_port(raw_port).ok()
        }
        [verb, noun, raw_port]
            if verb.eq_ignore_ascii_case("kill") && noun.eq_ignore_ascii_case("port") =>
        {
            crate::ports::parse_port(raw_port).ok()
        }
        _ => None,
    }
}

fn filter_entries(query: &str, entries: Vec<PaletteEntry>) -> Vec<(PaletteEntry, Vec<usize>, i32)> {
    let mut matched: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            let title_match = fuzzy_match(query, &entry.title);
            let subtitle_match = fuzzy_match(query, &entry.subtitle);
            match (title_match, subtitle_match) {
                (Some(tm), Some(sm)) => Some((entry, tm.indices, tm.score.max(sm.score - 4))),
                (Some(tm), None) => Some((entry, tm.indices, tm.score)),
                (None, Some(sm)) => Some((entry, Vec::new(), sm.score - 6)),
                (None, None) if !query.trim().is_empty() => {
                    let combined = format!("{} {}", entry.subtitle, entry.title);
                    fuzzy_match(query, &combined).map(|m| (entry, Vec::new(), m.score - 8))
                }
                (None, None) => None,
            }
        })
        .collect();
    if !query.trim().is_empty() {
        // Prefer shorter navigation titles on a tie so "repo" still opens Repos.
        // Keep equally ranked task results in their original order.
        matched.sort_by_key(|(entry, _, score)| {
            let navigation_len = match entry.category {
                "APP" | "VIEW" => entry.title.len(),
                _ => usize::MAX,
            };
            (std::cmp::Reverse(*score), navigation_len)
        });
    }
    if let Some(port) = parse_dynamic_kill_port_query(query) {
        let title = format!("Kill port :{port}");
        let indices = fuzzy_match(query.trim(), &title)
            .map(|m| m.indices)
            .unwrap_or_default();
        matched.insert(
            0,
            (
                PaletteEntry {
                    category: "PORT",
                    title,
                    subtitle: "Terminate listening process".to_string(),
                    action: PaletteAction::KillPort(port),
                },
                indices,
                i32::MAX,
            ),
        );
    }
    matched
}

fn clamp_selection(selected_index: &mut usize, result_count: usize) {
    if result_count == 0 {
        *selected_index = 0;
    } else if *selected_index >= result_count {
        *selected_index = result_count - 1;
    }
}

fn select_last(selected_index: &mut usize, result_count: usize) {
    *selected_index = result_count.saturating_sub(1);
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
    out.extend(APP_LINKS.map(|(app, title, subtitle)| PaletteEntry {
        category: "APP",
        title: title.into(),
        subtitle: subtitle.into(),
        action: PaletteAction::GoToApp(app),
    }));
    out.extend([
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
            category: "UPDATE",
            title: "Check for Updates…".to_string(),
            subtitle: "GitHub Releases".to_string(),
            action: PaletteAction::CheckForUpdates,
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
        let mut ordered_targets: Vec<_> = data
            .settings
            .open_targets
            .iter()
            .filter(|t| t.enabled && available_open_target_ids.contains(&t.id))
            .collect();
        if let Some(last_id) = data.settings.last_open_target_id.as_deref()
            && let Some(pos) = ordered_targets.iter().position(|t| t.id == last_id)
        {
            let preferred = ordered_targets.remove(pos);
            ordered_targets.insert(0, preferred);
        }
        for target in &ordered_targets {
            out.push(PaletteEntry {
                category: "OPEN",
                title: format!("Copy & Open in {}", target.label),
                subtitle: target.subtitle(),
                action: PaletteAction::CopyAndOpenWorktreeIn(target.id.clone()),
            });
        }
        for target in &ordered_targets {
            out.push(PaletteEntry {
                category: "OPEN",
                title: format!("Open Worktree in {}", target.label),
                subtitle: target.subtitle(),
                action: PaletteAction::OpenWorktreeIn(target.id.clone()),
            });
        }
    }

    let mut mission_groups: std::collections::HashMap<uuid::Uuid, Vec<&Mission>> =
        std::collections::HashMap::with_capacity(data.missions.len());
    for m in &data.missions {
        mission_groups.entry(m.group_key()).or_default().push(m);
    }
    let group_status: std::collections::HashMap<_, _> = mission_groups
        .iter()
        .map(|(key, group)| {
            (
                *key,
                (is_mission_group_done(group.iter().copied()), group.len()),
            )
        })
        .collect();
    let repo_names: std::collections::HashMap<uuid::Uuid, &str> = data
        .repos
        .iter()
        .map(|repo| (repo.id, repo.name.trim()))
        .collect();
    for m in &data.missions {
        let base_title = m.display_label(&data.playbooks, "New Task");
        let title = if m.is_follow_up_pass() {
            format!("{base_title} (Pass {})", m.effective_pass_number())
        } else {
            base_title
        };
        let (group_done, group_len) = group_status[&m.group_key()];
        let status = if group_done || (group_len > 1 && m.status == MissionStatus::Done) {
            "Done"
        } else {
            "Active"
        };
        let attached_repo_name = m.attached_repo_display_name();
        let inline_repo_name = m
            .inline_repo
            .as_ref()
            .map(|repo| repo.name.trim())
            .filter(|name| !name.is_empty());
        let saved_repo_name = m
            .repo_id
            .and_then(|id| repo_names.get(&id).copied())
            .filter(|name| !name.is_empty());
        let repo_names = [inline_repo_name, attached_repo_name, saved_repo_name]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let mut subtitle = status.to_string();
        if let Some((badge, label)) = m.attached_target_badge_and_label() {
            subtitle.push_str(&format!(" · {badge} {label}"));
        }
        for repo in repo_names {
            if !subtitle.contains(repo) {
                subtitle.push_str(&format!(" · {repo}"));
            }
        }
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
            title: format!("Set task repo: {name}"),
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
            title: format!("Set task playbook: {name}"),
            subtitle: playbook.category.clone(),
            action: PaletteAction::SwitchPlaybook(playbook.id),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::{CommandPaletteState, PaletteAction, render_command_palette};
    use crate::model::{Mission, MissionMode, RepoProfile};
    use crate::storage::AppData;
    use crate::ui::theme::ThemeTokens;
    use uuid::Uuid;

    fn frame(
        ctx: &egui::Context,
        state: &mut CommandPaletteState,
        data: &AppData,
        events: Vec<egui::Event>,
    ) -> Option<PaletteAction> {
        let mut action = None;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                ui.set_min_size(egui::vec2(1000.0, 800.0));
                action = render_command_palette(ctx, &ThemeTokens::dark(), state, data, None);
            },
        );
        output.textures_delta.clear();
        action
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn end_activates_last_of_more_than_one_hundred_tasks() {
        let ctx = egui::Context::default();
        let mut state = CommandPaletteState::default();
        state.open();
        let mut data = AppData::default();
        let expected = Uuid::new_v4();
        for index in 0..101 {
            let mission = Mission {
                id: if index == 100 {
                    expected
                } else {
                    Uuid::new_v4()
                },
                title: format!("Task {index:03}"),
                ..Default::default()
            };
            data.missions.push(mission);
        }
        let _ = frame(&ctx, &mut state, &data, Vec::new());
        let result = frame(
            &ctx,
            &mut state,
            &data,
            vec![key(egui::Key::End), key(egui::Key::Enter)],
        );
        assert!(matches!(result, Some(PaletteAction::SelectMission(id)) if id == expected));
    }

    #[test]
    fn typing_and_enter_uses_fresh_repo_title_results() {
        let ctx = egui::Context::default();
        let mut state = CommandPaletteState::default();
        state.open();
        let mut data = AppData::default();
        let expected = Uuid::new_v4();
        let mission = Mission {
            id: expected,
            title: "Quick audit".into(),
            mode: MissionMode::Fast,
            inline_repo: Some(RepoProfile {
                name: "inline-shipdeck".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        data.missions.push(mission);
        let _ = frame(&ctx, &mut state, &data, Vec::new());
        let _ = frame(&ctx, &mut state, &data, vec![key(egui::Key::End)]);
        let result = frame(
            &ctx,
            &mut state,
            &data,
            vec![
                egui::Event::Text("inline-shipdeck audit".into()),
                key(egui::Key::Enter),
            ],
        );
        assert!(matches!(result, Some(PaletteAction::SelectMission(id)) if id == expected));
    }

    #[test]
    fn dynamic_port_kill_queries_rank_first_and_reject_invalid_queries() {
        let data = AppData::default();
        let entries = super::build_entries(&data, &[], None);

        for query in [":3000", "kill 3000", "kill :3000", "port 3000", "KILL PORT :3000"] {
            let matched = super::filter_entries(query, entries.clone());
            assert!(!matched.is_empty(), "expected match for {query:?}");
            assert_eq!(matched[0].0.category, "PORT");
            assert_eq!(matched[0].0.title, "Kill port :3000");
            assert_eq!(matched[0].0.subtitle, "Terminate listening process");
            assert!(
                matches!(matched[0].0.action, PaletteAction::KillPort(3000)),
                "expected KillPort(3000) for {query:?}, got {:?}",
                matched[0].0.action
            );
        }

        for invalid in [":0", ":99999", "3000", "kill abc", "port"] {
            let matched = super::filter_entries(invalid, entries.clone());
            assert!(
                !matched
                    .iter()
                    .any(|(entry, _, _)| matches!(entry.action, PaletteAction::KillPort(_))),
                "did not expect KillPort for {invalid:?}"
            );
        }

        let ctx = egui::Context::default();
        let mut state = CommandPaletteState::default();
        state.open();
        let _ = frame(&ctx, &mut state, &data, Vec::new());
        let result = frame(
            &ctx,
            &mut state,
            &data,
            vec![egui::Event::Text(":8080".into()), key(egui::Key::Enter)],
        );
        assert!(matches!(result, Some(PaletteAction::KillPort(8080))));
    }

    #[test]
    fn copy_and_open_entries_list_enabled_available_targets_with_last_used_first() {
        let mut data = AppData::default();
        let mission = Mission {
            title: "Ship feature".into(),
            attached_repo_path: Some(std::path::PathBuf::from("/tmp/repo")),
            ..Default::default()
        };
        data.settings.selected_mission_id = Some(mission.id);
        data.missions.push(mission);
        data.settings.open_targets = vec![
            crate::model::OpenTarget {
                id: "cursor".into(),
                label: "Cursor".into(),
                kind: crate::model::OpenTargetKind::CustomCommand {
                    program: "cursor".into(),
                    args: vec!["{{worktree_path}}".into()],
                },
                enabled: true,
            },
            crate::model::OpenTarget {
                id: "vscode".into(),
                label: "VS Code".into(),
                kind: crate::model::OpenTargetKind::CustomCommand {
                    program: "code".into(),
                    args: vec!["{{worktree_path}}".into()],
                },
                enabled: true,
            },
            crate::model::OpenTarget {
                id: "disabled".into(),
                label: "Disabled".into(),
                kind: crate::model::OpenTargetKind::CustomCommand {
                    program: "disabled".into(),
                    args: vec!["{{worktree_path}}".into()],
                },
                enabled: false,
            },
        ];
        data.settings.last_open_target_id = Some("vscode".into());

        let available = vec!["cursor".to_string(), "vscode".to_string(), "disabled".to_string()];
        let entries = super::build_entries(&data, &available, None);
        let copy_and_open: Vec<_> = entries
            .iter()
            .filter_map(|e| match &e.action {
                PaletteAction::CopyAndOpenWorktreeIn(id) => Some((e.category, e.title.as_str(), id.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            copy_and_open,
            vec![
                ("OPEN", "Copy & Open in VS Code", "vscode"),
                ("OPEN", "Copy & Open in Cursor", "cursor"),
            ]
        );
    }
}
