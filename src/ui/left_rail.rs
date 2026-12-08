use egui::{
    Color32, CornerRadius, Frame, Margin, Modifiers, Order, Panel, RichText, ScrollArea, Sense,
    Shadow, Shape, Stroke, StrokeKind, Ui,
};
use uuid::Uuid;

use crate::model::{Mission, MissionStatus, OrchestrationTemplate, RepoProfile};

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::motion::{
    DURATION_FAST, DURATION_MICRO, DURATION_SLOW, anim_bool, anim_rect, click_pulse,
    entrance_progress, paint_click_ring, paint_left_accent_bar, transition_progress,
    with_slide_fade,
};
use super::theme::{ThemeTokens, blend_color, color_with_alpha};
use super::widgets::{
    ButtonTone, StyledButton, claim_focus_slot, consume_escape_in_workspace,
    enhance_standard_focus, finalize_interactive_response, handle_horizontal_group_arrows,
    restore_focus_id, right_aligned_horizontal, set_focus_region_bounds,
    set_keyboard_focus_visible, shortcut_label,
};

pub const FOCUS_SLOT_NEW_PR_BTN: &str = "left_rail_new_pr_btn";
pub const FOCUS_SLOT_FIRST_PR_CARD: &str = "left_rail_first_pr_card";
const PR_ACTIONS_MENU_ITEM_COUNT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarFilter {
    #[default]
    Active,
    Done,
    All,
}

#[derive(Default)]
pub struct LeftRailState {
    pub renaming_mission_id: Option<Uuid>,
    pub rename_buf: String,
    rename_just_started: bool,
    pub open_menu_mission_id: Option<Uuid>,
    menu_open_generation: u64,
    menu_focus_index: Option<usize>,
    menu_opened_this_frame: bool,
    menu_trigger_id: Option<egui::Id>,
    pub menu_cursor_pos: Option<egui::Pos2>,
}

impl LeftRailState {
    pub fn start_rename(&mut self, mission: &Mission) {
        self.close_menu();
        self.renaming_mission_id = Some(mission.id);
        self.rename_buf = mission.title.clone();
        self.rename_just_started = true;
    }

    pub fn cancel_rename(&mut self) {
        self.renaming_mission_id = None;
        self.rename_buf.clear();
        self.rename_just_started = false;
    }

    pub fn is_menu_open(&self) -> bool {
        self.open_menu_mission_id.is_some()
    }

    pub fn open_menu(
        &mut self,
        mission_id: Uuid,
        trigger_id: egui::Id,
        initial_focus_index: Option<usize>,
    ) {
        self.open_menu_mission_id = Some(mission_id);
        self.menu_open_generation = self.menu_open_generation.wrapping_add(1);
        self.menu_focus_index = initial_focus_index;
        self.menu_opened_this_frame = true;
        self.menu_trigger_id = Some(trigger_id);
        self.menu_cursor_pos = None;
    }

    pub fn open_menu_at_cursor(
        &mut self,
        mission_id: Uuid,
        restore_id: egui::Id,
        cursor_pos: egui::Pos2,
    ) {
        self.open_menu_mission_id = Some(mission_id);
        self.menu_open_generation = self.menu_open_generation.wrapping_add(1);
        self.menu_focus_index = None;
        self.menu_opened_this_frame = true;
        self.menu_trigger_id = Some(restore_id);
        self.menu_cursor_pos = Some(cursor_pos);
    }

    pub fn close_menu(&mut self) -> Option<egui::Id> {
        self.open_menu_mission_id = None;
        self.menu_focus_index = None;
        self.menu_opened_this_frame = false;
        self.menu_cursor_pos = None;
        self.menu_trigger_id.take()
    }
}

pub struct LeftRailActions {
    pub new_pr_review: bool,
    pub select_mission: Option<Uuid>,
    pub toggle_mission_done: Option<(Uuid, egui::Pos2)>,
    pub rename_mission: Option<(Uuid, String)>,
    pub duplicate_mission: Option<Uuid>,
    pub request_delete: Option<DeleteRequest>,
    pub open_repos: bool,
    pub open_templates: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_left_rail(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    missions: &[Mission],
    repos: &[RepoProfile],
    templates: &[OrchestrationTemplate],
    selected_mission_id: Option<Uuid>,
    filter: &mut SidebarFilter,
    state: &mut LeftRailState,
    in_repos_view: bool,
    in_templates_view: bool,
) -> LeftRailActions {
    let mut actions = LeftRailActions {
        new_pr_review: false,
        select_mission: None,
        toggle_mission_done: None,
        rename_mission: None,
        duplicate_mission: None,
        request_delete: None,
        open_repos: false,
        open_templates: false,
    };

    if let Some(renaming_id) = state.renaming_mission_id
        && !missions.iter().any(|m| m.id == renaming_id)
    {
        state.cancel_rename();
    }
    if let Some(menu_id) = state.open_menu_mission_id
        && (state.renaming_mission_id.is_some() || !missions.iter().any(|m| m.id == menu_id))
    {
        state.close_menu();
    }

    let mut active_menu_anchor: Option<(Uuid, String, egui::Rect, egui::Id)> = None;

    let panel_resp = Panel::left("squaddeck_left_rail")
        .exact_size(250.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::same(12)),
        )
        .show(ui, |ui| {
            // 1. Primary CTA Button: + New PR
            let new_pr_resp = ui
                .add(
                    StyledButton::new(tokens, "+ New Mission", ButtonTone::Primary)
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(ui.available_width(), 36.0)),
                )
                .on_hover_text(format!("New Mission ({})", shortcut_label("N")));
            claim_focus_slot(ui, &new_pr_resp, FOCUS_SLOT_NEW_PR_BTN);
            if new_pr_resp.clicked() {
                actions.new_pr_review = true;
            }

            ui.add_space(12.0);

            // 2. Missions header + compact filter chips (Active, Done, All)
            ui.label(
                RichText::new("Missions")
                    .size(11.0)
                    .strong()
                    .color(tokens.text_muted),
            );
            ui.add_space(6.0);

            let active_count = missions
                .iter()
                .filter(|m| m.status != MissionStatus::Done)
                .count();
            let done_count = missions
                .iter()
                .filter(|m| m.status == MissionStatus::Done)
                .count();
            let all_count = missions.len();

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                // Reserve background slots so the active filter pill glides smoothly behind the chips.
                let pill_fill_slot = ui.painter().add(Shape::Noop);
                let pill_stroke_slot = ui.painter().add(Shape::Noop);
                let mut active_rect = None;
                let mut filter_items = Vec::with_capacity(3);
                for (label, count, f) in [
                    ("Active", active_count, SidebarFilter::Active),
                    ("Done", done_count, SidebarFilter::Done),
                    ("All", all_count, SidebarFilter::All),
                ] {
                    let is_active = *filter == f;
                    let f_resp = ui.add(
                        StyledButton::new(
                            tokens,
                            format!("{label} {count}"),
                            ButtonTone::Ghost,
                        )
                        .font_size(11.0)
                        .selected(is_active)
                        .managed_selected_bg(true)
                        .corner_radius(12)
                        .padding(egui::vec2(9.0, 4.0)),
                    );
                    if is_active {
                        active_rect = Some(f_resp.rect);
                    }
                    filter_items.push((f_resp.id, f_resp.enabled()));
                    if f_resp.clicked() {
                        *filter = f;
                    }
                }
                if let Some(target_rect) = active_rect {
                    let gliding = anim_rect(
                        ui.ctx(),
                        egui::Id::unique("left_rail_filter_pill_rect"),
                        target_rect,
                        DURATION_FAST,
                    );
                    let radius = CornerRadius::same(12);
                    ui.painter().set(
                        pill_fill_slot,
                        Shape::rect_filled(
                            gliding,
                            radius,
                            color_with_alpha(
                                tokens.accent_primary,
                                if tokens.is_dark { 40 } else { 28 },
                            ),
                        ),
                    );
                    ui.painter().set(
                        pill_stroke_slot,
                        Shape::rect_stroke(
                            gliding,
                            radius,
                            Stroke::new(1.25, tokens.accent_primary),
                            StrokeKind::Inside,
                        ),
                    );
                }
                handle_horizontal_group_arrows(ui, &filter_items);
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // Reserve space at bottom for the 2 pinned navigation buttons
            let footer_reserve = 94.0;
            let list_height = (ui.available_height() - footer_reserve).max(120.0);

            let filter_key = match *filter {
                SidebarFilter::Active => 0u64,
                SidebarFilter::Done => 1u64,
                SidebarFilter::All => 2u64,
            };
            let list_transition = transition_progress(
                ui.ctx(),
                egui::Id::unique("left_rail_filter_list_transition"),
                filter_key,
                DURATION_FAST,
            );

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), list_height),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ScrollArea::vertical()
                        .id_salt("left_rail_prs_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            with_slide_fade(
                                ui,
                                list_transition,
                                egui::vec2(0.0, 8.0),
                                |ui| {
                            let filtered: Vec<&Mission> = missions
                                .iter()
                                .filter(|m| match filter {
                                    SidebarFilter::Active => m.status != MissionStatus::Done,
                                    SidebarFilter::Done => m.status == MissionStatus::Done,
                                    SidebarFilter::All => true,
                                })
                                .collect();

                            let showing_pr_view = !in_repos_view && !in_templates_view;
                            let displayed_mission_id =
                                showing_pr_view.then_some(selected_mission_id).flatten();

                            let hidden_selected = displayed_mission_id.and_then(|sel_id| {
                                if filtered.iter().any(|m| m.id == sel_id) {
                                    None
                                } else {
                                    missions.iter().find(|m| m.id == sel_id)
                                }
                            });
                            if let Some(sel_mission) = hidden_selected {
                                let title_text =
                                    sel_mission.display_label(templates, "New Mission");
                                let is_open_done = sel_mission.status == MissionStatus::Done;
                                let open_group = if is_open_done { "Done" } else { "Active" };
                                let s_color = if is_open_done {
                                    tokens.accent_mint
                                } else {
                                    tokens.accent_sky
                                };
                                let radius = CornerRadius::same(8);
                                let mut prepared = Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0, Color32::TRANSPARENT))
                                    .corner_radius(radius)
                                    .inner_margin(Margin {
                                        left: 12,
                                        right: 9,
                                        top: 6,
                                        bottom: 7,
                                    })
                                    .begin(ui);
                                prepared
                                    .content_ui
                                    .set_min_width(prepared.content_ui.available_width());
                                prepared.content_ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("Currently open ({open_group})"))
                                                .size(10.0)
                                                .strong()
                                                .color(tokens.text_muted),
                                        )
                                        .selectable(false),
                                    );
                                });
                                prepared.content_ui.add_space(4.0);
                                prepared.content_ui.horizontal_top(|ui| {
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(8.0, 15.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot_rect.center(), 3.4, s_color);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::TOP),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new("Show")
                                                        .size(10.5)
                                                        .strong()
                                                        .color(s_color),
                                                )
                                                .selectable(false),
                                            );
                                            ui.with_layout(
                                                egui::Layout::top_down(egui::Align::LEFT),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&title_text)
                                                                .size(11.5)
                                                                .strong()
                                                                .color(tokens.text_primary),
                                                        )
                                                        .wrap()
                                                        .selectable(false),
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });
                                if let Some((badge, label)) =
                                    sel_mission.attached_target_badge_and_label()
                                {
                                    prepared.content_ui.add_space(4.0);
                                    render_attached_target_line(
                                        &mut prepared.content_ui,
                                        tokens,
                                        badge,
                                        &label,
                                    );
                                }
                                let outer_rect =
                                    prepared.frame.outer_rect(prepared.content_ui.min_rect());
                                let pin_resp = ui.allocate_rect(outer_rect, Sense::click());
                                let hovered = pin_resp.enabled() && pin_resp.hovered();
                                let pressed =
                                    pin_resp.enabled() && pin_resp.is_pointer_button_down_on();
                                let pin_tint = match (pressed, hovered, tokens.is_dark) {
                                    (true, _, true) => 0.22,
                                    (true, _, false) => 0.14,
                                    (false, true, true) => 0.14,
                                    (false, true, false) => 0.09,
                                    (false, false, true) => 0.08,
                                    (false, false, false) => 0.05,
                                };
                                let base_surface = if hovered || pressed {
                                    tokens.bg_surface_elevated
                                } else {
                                    tokens.bg_surface
                                };
                                prepared.frame.fill = blend_color(base_surface, s_color, pin_tint);
                                prepared.frame.stroke = Stroke::new(
                                    1.0,
                                    color_with_alpha(
                                        s_color,
                                        if hovered || pressed { 185 } else { 110 },
                                    ),
                                );
                                prepared.paint(ui);
                                paint_left_accent_bar(
                                    ui.painter(),
                                    pin_resp.rect,
                                    s_color,
                                    0.85,
                                );
                                let pin_acc_label =
                                    format!("Current mission (hidden by filter): {title_text}");
                                pin_resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        true,
                                        &pin_acc_label,
                                    )
                                });
                                finalize_interactive_response(ui, &pin_resp, radius, tokens, false);
                                let pin_resp = pin_resp.on_hover_text(format!(
                                    "Open from {open_group} — click to switch to {open_group}"
                                ));
                                if pin_resp.secondary_clicked() {
                                    if state.renaming_mission_id.is_some() {
                                        state.cancel_rename();
                                    }
                                    let cursor_pos =
                                        pointer_cursor_pos(ui, pin_resp.rect.center());
                                    state.open_menu_at_cursor(
                                        sel_mission.id,
                                        pin_resp.id,
                                        cursor_pos,
                                    );
                                } else if pin_resp.clicked() {
                                    state.close_menu();
                                    *filter = if is_open_done {
                                        SidebarFilter::Done
                                    } else {
                                        SidebarFilter::Active
                                    };
                                    actions.select_mission = Some(sel_mission.id);
                                }
                                if state.open_menu_mission_id == Some(sel_mission.id) {
                                    active_menu_anchor = Some((
                                        sel_mission.id,
                                        title_text.clone(),
                                        egui::Rect::NOTHING,
                                        pin_resp.id,
                                    ));
                                }
                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(6.0);
                            }

                            if filtered.is_empty() {
                                let empty_msg = match filter {
                                    SidebarFilter::Active => "No active missions",
                                    SidebarFilter::Done => "No done missions",
                                    SidebarFilter::All => "No missions",
                                };
                                ui.add_space(20.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(empty_msg)
                                            .size(12.0)
                                            .color(tokens.text_muted),
                                    );
                                });
                                return;
                            }

                            for (card_idx, mission) in filtered.into_iter().enumerate() {
                                // Show the PR as selected in the sidebar only when it is actively
                                // displayed in the central panel (not when viewing Repos / Templates).
                                let is_selected = displayed_mission_id == Some(mission.id);
                                let is_renaming = state.renaming_mission_id == Some(mission.id);
                                let is_done = mission.status == MissionStatus::Done;
                                let s_color = if is_done {
                                    tokens.accent_mint
                                } else {
                                    tokens.accent_sky
                                };
                                let title_text = mission.display_label(templates, "New Mission");
                                let is_fast = mission.is_fast_mode();
                                let attached_repo_name = mission.attached_repo_display_name();
                                let attached_target = mission.attached_target_badge_and_label();
                                let inline_repo_name = if is_fast {
                                    mission
                                        .inline_repo
                                        .as_ref()
                                        .map(|r| r.name.trim())
                                        .filter(|s| !s.is_empty())
                                } else {
                                    None
                                };
                                let has_fast_repo_label =
                                    inline_repo_name.is_some() || attached_repo_name.is_some();
                                let repo_name = if is_fast {
                                    inline_repo_name
                                        .or(attached_repo_name)
                                        .unwrap_or("Fast")
                                } else {
                                    mission
                                        .repo_id
                                        .and_then(|id| repos.iter().find(|r| r.id == id))
                                        .map(|r| r.name.as_str())
                                        .filter(|s| !s.trim().is_empty())
                                        .or(attached_repo_name)
                                        .unwrap_or("No repo")
                                };
                                let status_text = if is_done { "Done" } else { "Active" };
                                let title_color = if is_selected || is_renaming {
                                    tokens.text_primary
                                } else {
                                    blend_color(tokens.text_secondary, tokens.text_primary, 0.5)
                                };

                                let radius = CornerRadius::same(9);
                                let mut prepared = Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(
                                        if is_selected || is_renaming { 1.6 } else { 1.0 },
                                        Color32::TRANSPARENT,
                                    ))
                                    .corner_radius(radius)
                                    .inner_margin(Margin {
                                        left: 13,
                                        right: 10,
                                        top: 8,
                                        bottom: 8,
                                    })
                                    .begin(ui);

                                prepared
                                    .content_ui
                                    .set_min_width(prepared.content_ui.available_width());

                                if is_renaming {
                                    let esc_pressed = consume_escape_in_workspace(&prepared.content_ui);
                                    let mut save_clicked = false;
                                    let mut cancel_clicked = false;
                                    let mut enter_pressed = false;

                                    // Line 1: status dot + inline PR name TextEdit
                                    prepared.content_ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(8.0, 14.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(dot_rect.center(), 3.6, s_color);
                                        let edit_resp = ui.add(
                                            egui::TextEdit::singleline(&mut state.rename_buf)
                                                .id_salt(("left_rail_pr_rename", mission.id))
                                                .hint_text("Mission name...")
                                                .desired_width(f32::INFINITY)
                                                .margin(Margin::symmetric(6, 3)),
                                        );
                                        edit_resp.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::TextInput,
                                                ui.is_enabled(),
                                                "Mission name",
                                            )
                                        });
                                        enhance_standard_focus(ui, &edit_resp, 5, tokens);
                                        if state.rename_just_started {
                                            edit_resp.request_focus();
                                            state.rename_just_started = false;
                                        }
                                        if edit_resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
                                            enter_pressed = true;
                                        }
                                    });

                                    prepared.content_ui.add_space(5.0);

                                    // Inline Save / Cancel controls
                                    prepared.content_ui.horizontal(|ui| {
                                        right_aligned_horizontal(
                                            ui,
                                            ("left_rail_pr_rename_actions", mission.id),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if ui
                                                    .add(
                                                        StyledButton::new(
                                                            tokens,
                                                            "Cancel",
                                                            ButtonTone::Secondary,
                                                        )
                                                        .font_size(10.5)
                                                        .corner_radius(6)
                                                        .padding(egui::vec2(7.0, 2.0))
                                                        .accessible_label("Cancel mission rename"),
                                                    )
                                                    .clicked()
                                                {
                                                    cancel_clicked = true;
                                                }
                                                if ui
                                                    .add(
                                                        StyledButton::new(
                                                            tokens,
                                                            "Save",
                                                            ButtonTone::SoftAccent(
                                                                tokens.accent_primary,
                                                            ),
                                                        )
                                                        .font_size(10.5)
                                                        .strong()
                                                        .selected(true)
                                                        .corner_radius(6)
                                                        .padding(egui::vec2(8.0, 2.0))
                                                        .accessible_label("Save mission name"),
                                                    )
                                                    .clicked()
                                                {
                                                    save_clicked = true;
                                                }
                                            },
                                        );
                                    });

                                    prepared.content_ui.add_space(5.0);

                                    // Line 2: repo name pill
                                    prepared.content_ui.horizontal(|ui| {
                                        Frame::new()
                                            .fill(tokens.bg_input)
                                            .stroke(Stroke::new(
                                                0.8,
                                                color_with_alpha(
                                                    tokens.accent_primary,
                                                    if tokens.is_dark { 95 } else { 75 },
                                                ),
                                            ))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(repo_name)
                                                            .size(10.5)
                                                            .color(tokens.text_secondary),
                                                    )
                                                    .selectable(false),
                                                );
                                            });
                                    });

                                    let outer_rect =
                                        prepared.frame.outer_rect(prepared.content_ui.min_rect());
                                    let card_rect =
                                        ui.allocate_rect(outer_rect, Sense::empty()).rect;
                                    prepared.frame.fill = blend_color(
                                        tokens.bg_surface_elevated,
                                        tokens.accent_primary,
                                        if tokens.is_dark { 0.24 } else { 0.15 },
                                    );
                                    prepared.frame.stroke =
                                        Stroke::new(1.6, tokens.accent_primary);
                                    prepared.frame.shadow = Shadow {
                                        offset: [0, 2],
                                        blur: 10,
                                        spread: 0,
                                        color: color_with_alpha(
                                            tokens.accent_primary,
                                            if tokens.is_dark { 46 } else { 28 },
                                        ),
                                    };
                                    prepared.paint(ui);
                                    paint_left_accent_bar(
                                        ui.painter(),
                                        card_rect,
                                        tokens.accent_primary,
                                        1.0,
                                    );

                                    if esc_pressed || cancel_clicked {
                                        state.cancel_rename();
                                    } else if save_clicked || enter_pressed {
                                        actions.rename_mission = Some((
                                            mission.id,
                                            state.rename_buf.trim().to_string(),
                                        ));
                                        state.cancel_rename();
                                    }

                                    ui.add_space(6.0);
                                    continue;
                                }

                                let mut menu_slot_rect = None;

                                // Line 1: colored status dot + wrapped full title (+ reserved slot for actions menu when selected)
                                prepared.content_ui.horizontal_top(|ui| {
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(8.0, 16.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot_rect.center(), 3.6, s_color);

                                    if is_selected {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::TOP),
                                            |ui| {
                                                let (menu_slot, _) = ui.allocate_exact_size(
                                                    egui::vec2(20.0, 20.0),
                                                    Sense::hover(),
                                                );
                                                menu_slot_rect = Some(menu_slot);

                                                ui.add_space(3.0);

                                                ui.with_layout(
                                                    egui::Layout::top_down(egui::Align::LEFT),
                                                    |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&title_text)
                                                                    .size(12.5)
                                                                    .strong()
                                                                    .color(title_color),
                                                            )
                                                            .wrap()
                                                            .selectable(false),
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    } else {
                                        ui.with_layout(
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&title_text)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(title_color),
                                                    )
                                                    .wrap()
                                                    .selectable(false),
                                                );
                                            },
                                        );
                                    }
                                });

                                prepared.content_ui.add_space(4.0);

                                // Line 2: repo name pill
                                prepared.content_ui.horizontal(|ui| {
                                    let (pill_fill, pill_stroke, pill_text_col) = if is_fast {
                                        (
                                            color_with_alpha(
                                                tokens.accent_mint,
                                                if tokens.is_dark { 26 } else { 18 },
                                            ),
                                            Stroke::new(
                                                0.9,
                                                color_with_alpha(
                                                    tokens.accent_mint,
                                                    if tokens.is_dark { 125 } else { 105 },
                                                ),
                                            ),
                                            if has_fast_repo_label {
                                                tokens.text_secondary
                                            } else {
                                                tokens.accent_mint
                                            },
                                        )
                                    } else {
                                        (
                                            tokens.bg_input,
                                            if is_selected {
                                                Stroke::new(
                                                    0.8,
                                                    color_with_alpha(
                                                        tokens.accent_primary,
                                                        if tokens.is_dark { 95 } else { 75 },
                                                    ),
                                                )
                                            } else {
                                                Stroke::NONE
                                            },
                                            tokens.text_secondary,
                                        )
                                    };
                                    Frame::new()
                                        .fill(pill_fill)
                                        .stroke(pill_stroke)
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(6, 2))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(repo_name)
                                                        .size(10.5)
                                                        .color(pill_text_col),
                                                )
                                                .selectable(false),
                                            );
                                        });
                                    if is_fast && has_fast_repo_label {
                                        Frame::new()
                                            .fill(color_with_alpha(
                                                tokens.accent_mint,
                                                if tokens.is_dark { 30 } else { 20 },
                                            ))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(5, 2))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new("FAST")
                                                            .size(9.5)
                                                            .strong()
                                                            .color(tokens.accent_mint),
                                                    )
                                                    .selectable(false),
                                                );
                                            });
                                    }
                                });

                                // Line 3 (optional): attached local repo worktree / current branch badge
                                if let Some((badge, label)) = &attached_target {
                                    prepared.content_ui.add_space(4.0);
                                    render_attached_target_line(
                                        &mut prepared.content_ui,
                                        tokens,
                                        badge,
                                        label,
                                    );
                                }

                                let outer_rect =
                                    prepared.frame.outer_rect(prepared.content_ui.min_rect());
                                let card_resp = ui.allocate_rect(outer_rect, Sense::click());
                                let hovered = card_resp.enabled() && card_resp.hovered();
                                let pressed =
                                    card_resp.enabled() && card_resp.is_pointer_button_down_on();
                                let card_anim_id = egui::Id::unique(("pr_card_anim", mission.id));
                                let hover_t = anim_bool(
                                    ui.ctx(),
                                    card_anim_id.with("hover"),
                                    hovered,
                                    DURATION_MICRO,
                                );
                                let press_t = anim_bool(
                                    ui.ctx(),
                                    card_anim_id.with("press"),
                                    pressed,
                                    0.075,
                                );
                                let sel_t = anim_bool(
                                    ui.ctx(),
                                    card_anim_id.with("sel"),
                                    is_selected,
                                    DURATION_FAST,
                                );
                                let click_t = click_pulse(
                                    ui.ctx(),
                                    card_anim_id.with("click"),
                                    card_resp.clicked(),
                                    DURATION_SLOW,
                                );

                                let unsel_fill =
                                    blend_color(tokens.bg_surface, tokens.hover_surface(), hover_t);
                                let sel_base = blend_color(
                                    tokens.bg_surface_elevated,
                                    tokens.accent_primary,
                                    if tokens.is_dark { 0.22 } else { 0.14 },
                                );
                                let sel_hover = blend_color(
                                    tokens.bg_surface_elevated,
                                    tokens.accent_primary,
                                    if tokens.is_dark { 0.30 } else { 0.20 },
                                );
                                let sel_fill = blend_color(sel_base, sel_hover, hover_t);
                                let press_fill = blend_color(
                                    tokens.bg_surface_elevated,
                                    tokens.accent_primary,
                                    if tokens.is_dark { 0.36 } else { 0.25 },
                                );
                                prepared.frame.fill = blend_color(
                                    blend_color(unsel_fill, sel_fill, sel_t),
                                    press_fill,
                                    press_t,
                                );
                                let active_t = sel_t.max(hover_t).max(press_t);
                                let stroke_w =
                                    1.0 + 0.6 * sel_t.max(press_t) + 0.2 * hover_t * (1.0 - sel_t);
                                prepared.frame.stroke = Stroke::new(
                                    stroke_w,
                                    blend_color(
                                        tokens.border_subtle,
                                        tokens.accent_primary,
                                        active_t,
                                    ),
                                );
                                if sel_t > 0.05 || hover_t > 0.05 {
                                    let glow_alpha = ((if tokens.is_dark { 46.0 } else { 28.0 })
                                        * (sel_t * 0.65 + hover_t * 0.35).min(1.0))
                                        .round() as u8;
                                    prepared.frame.shadow = Shadow {
                                        offset: [0, 2],
                                        blur: 10,
                                        spread: 0,
                                        color: color_with_alpha(tokens.accent_primary, glow_alpha),
                                    };
                                }
                                prepared.paint(ui);

                                // Animated sleek vertical active indicator pill on the left edge
                                paint_left_accent_bar(
                                    ui.painter(),
                                    card_resp.rect,
                                    tokens.accent_primary,
                                    sel_t,
                                );
                                if let Some(p) = click_t {
                                    paint_click_ring(
                                        ui.painter(),
                                        card_resp.rect,
                                        radius,
                                        tokens.accent_primary,
                                        p,
                                    );
                                }

                                let card_acc_label = if let Some((badge, label)) = &attached_target {
                                    format!(
                                        "Mission: {title_text} ({repo_name}, {badge} {label}, {status_text})"
                                    )
                                } else {
                                    format!("Mission: {title_text} ({repo_name}, {status_text})")
                                };
                                card_resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        ui.is_enabled(),
                                        is_selected,
                                        &card_acc_label,
                                    )
                                });
                                finalize_interactive_response(ui, &card_resp, radius, tokens, false);
                                let card_resp = if let Some((badge, label)) = &attached_target {
                                    let kind_text = match *badge {
                                        "WT" => "Worktree",
                                        "GIT" => "Branch",
                                        _ => "Local folder",
                                    };
                                    let path_line = mission
                                        .worktree_path
                                        .as_deref()
                                        .or(mission.attached_repo_path.as_deref())
                                        .map(|p| format!("\n{}", p.display()))
                                        .unwrap_or_default();
                                    card_resp.on_hover_text(format!(
                                        "{kind_text}: {label}{path_line}"
                                    ))
                                } else {
                                    card_resp
                                };
                                if card_idx == 0 {
                                    claim_focus_slot(ui, &card_resp, FOCUS_SLOT_FIRST_PR_CARD);
                                }

                                // Render inline PR Actions Menu button AFTER the card interaction
                                // via `new_child` so it sits on top in hit-testing, follows the card
                                // cleanly in left-to-right Tab order, and does NOT rewind the cursor.
                                let mut menu_interacted = false;
                                let mut trigger_anchor: Option<(egui::Rect, egui::Id)> = None;
                                if let Some(slot) = menu_slot_rect {
                                    let mut menu_ui = ui.new_child(
                                        egui::UiBuilder::new().max_rect(slot).layout(
                                            egui::Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                        ),
                                    );
                                    menu_ui.multiply_opacity(sel_t.clamp(0.15, 1.0));
                                    let menu_btn_id =
                                        egui::Id::unique(("pr_actions_menu_btn", mission.id));
                                    let is_menu_open =
                                        state.open_menu_mission_id == Some(mission.id);
                                    let menu_resp = pr_actions_menu_trigger(
                                        &mut menu_ui,
                                        tokens,
                                        menu_btn_id,
                                        &title_text,
                                        is_menu_open,
                                    );
                                    trigger_anchor = Some((menu_resp.rect, menu_btn_id));

                                    if menu_resp.secondary_clicked() {
                                        menu_interacted = true;
                                        if state.renaming_mission_id.is_some() {
                                            state.cancel_rename();
                                        }
                                        let cursor_pos = pointer_cursor_pos(
                                            &menu_ui,
                                            menu_resp.rect.left_bottom(),
                                        );
                                        state.open_menu_at_cursor(
                                            mission.id,
                                            menu_btn_id,
                                            cursor_pos,
                                        );
                                    } else if menu_resp.clicked() {
                                        menu_interacted = true;
                                        let pointer_clicked = menu_resp
                                            .clicked_by(egui::PointerButton::Primary)
                                            && menu_ui.input(|i| {
                                                i.pointer.primary_clicked()
                                                    || i.pointer.any_released()
                                                    || i.events.iter().any(|e| {
                                                        matches!(
                                                            e,
                                                            egui::Event::PointerButton { .. }
                                                        )
                                                    })
                                            });
                                        if is_menu_open && state.menu_cursor_pos.is_none() {
                                            state.close_menu();
                                            if !pointer_clicked {
                                                set_keyboard_focus_visible(menu_ui.ctx(), true);
                                                restore_focus_id(menu_ui.ctx(), menu_btn_id);
                                            }
                                        } else {
                                            let initial_focus =
                                                if pointer_clicked { None } else { Some(0) };
                                            state.open_menu(
                                                mission.id,
                                                menu_btn_id,
                                                initial_focus,
                                            );
                                            if !pointer_clicked {
                                                set_keyboard_focus_visible(menu_ui.ctx(), true);
                                            }
                                        }
                                    } else if !is_menu_open && menu_resp.has_focus() {
                                        let (arrow_down, arrow_up) = menu_ui.input_mut(|i| {
                                            (
                                                i.consume_key(
                                                    Modifiers::NONE,
                                                    egui::Key::ArrowDown,
                                                ),
                                                i.consume_key(Modifiers::NONE, egui::Key::ArrowUp),
                                            )
                                        });
                                        if arrow_down {
                                            menu_interacted = true;
                                            state.open_menu(mission.id, menu_btn_id, Some(0));
                                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                                        } else if arrow_up {
                                            menu_interacted = true;
                                            state.open_menu(
                                                mission.id,
                                                menu_btn_id,
                                                Some(PR_ACTIONS_MENU_ITEM_COUNT - 1),
                                            );
                                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                                        }
                                    }
                                }

                                if !menu_interacted && card_resp.secondary_clicked() {
                                    if state.renaming_mission_id.is_some() {
                                        state.cancel_rename();
                                    }
                                    let restore_id = trigger_anchor
                                        .map(|(_, id)| id)
                                        .unwrap_or(card_resp.id);
                                    let cursor_pos =
                                        pointer_cursor_pos(ui, card_resp.rect.center());
                                    state.open_menu_at_cursor(mission.id, restore_id, cursor_pos);
                                } else if !menu_interacted && card_resp.double_clicked() {
                                    actions.select_mission = Some(mission.id);
                                    state.start_rename(mission);
                                } else if !menu_interacted && card_resp.clicked() {
                                    if state.renaming_mission_id.is_some() {
                                        state.cancel_rename();
                                    }
                                    if state.open_menu_mission_id != Some(mission.id) {
                                        state.close_menu();
                                    }
                                    actions.select_mission = Some(mission.id);
                                }

                                if state.open_menu_mission_id == Some(mission.id) {
                                    let (anchor_rect, restore_id) =
                                        trigger_anchor.unwrap_or((egui::Rect::NOTHING, card_resp.id));
                                    active_menu_anchor = Some((
                                        mission.id,
                                        title_text.clone(),
                                        anchor_rect,
                                        restore_id,
                                    ));
                                }
                                ui.add_space(6.0);
                            }
                                },
                            );
                        });
                },
            );

            // 3. Pinned bottom navigation buttons in natural top-to-bottom visual & Tab order:
            // Repos -> Templates
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.separator();

                if nav_button(
                    ui,
                    tokens,
                    &format!("Repos ({})", repos.len()),
                    in_repos_view,
                )
                .clicked()
                {
                    state.close_menu();
                    actions.open_repos = true;
                }

                if nav_button(
                    ui,
                    tokens,
                    &format!("Templates ({})", templates.len()),
                    in_templates_view,
                )
                .clicked()
                {
                    state.close_menu();
                    actions.open_templates = true;
                }
            });
        });

    if let Some((menu_mission_id, menu_title, trigger_rect, trigger_id)) = active_menu_anchor {
        render_pr_actions_menu_popup(
            ui.ctx(),
            tokens,
            missions,
            filter,
            state,
            &mut actions,
            menu_mission_id,
            &menu_title,
            trigger_rect,
            trigger_id,
        );
    } else if state.open_menu_mission_id.is_some() {
        state.close_menu();
    }

    set_focus_region_bounds(ui.ctx(), None, Some(panel_resp.response.rect.right()));

    actions
}

fn pointer_cursor_pos(ui: &Ui, fallback: egui::Pos2) -> egui::Pos2 {
    ui.input(|i| {
        i.pointer
            .interact_pos()
            .or_else(|| i.pointer.latest_pos())
            .unwrap_or(fallback)
    })
}

fn pr_actions_menu_trigger(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: egui::Id,
    title_text: &str,
    is_open: bool,
) -> egui::Response {
    let desired = egui::vec2(20.0, 20.0);
    let (_, rect) = ui.allocate_space(desired);
    let resp = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    let acc_label = format!("Mission actions: {title_text}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &acc_label));
    ui.ctx().accesskit_node_builder(resp.id, |builder| {
        builder.set_expanded(is_open);
        builder.set_has_popup(egui::accesskit::HasPopup::Menu);
    });

    let radius = CornerRadius::same(6);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), id.with("hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), id.with("press"), pressed, 0.075);
    let open_t = anim_bool(ui.ctx(), id.with("open"), is_open, DURATION_FAST);

    let bg_alpha = ((if tokens.is_dark { 38.0 } else { 24.0 })
        * open_t.max(hover_t * 0.7).max(press_t))
    .round() as u8;
    let fill = if bg_alpha > 0 {
        color_with_alpha(tokens.accent_primary, bg_alpha)
    } else {
        Color32::TRANSPARENT
    };
    let stroke_t = open_t.max(press_t).max(hover_t * 0.65);
    let stroke = if stroke_t > 0.02 {
        Stroke::new(
            1.0,
            color_with_alpha(
                tokens.accent_primary,
                ((if tokens.is_dark { 170.0 } else { 135.0 }) * stroke_t).round() as u8,
            ),
        )
    } else {
        Stroke::NONE
    };
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);

        let dot_color = blend_color(
            tokens.text_muted,
            if is_open || pressed {
                tokens.accent_primary
            } else {
                tokens.text_primary
            },
            open_t.max(hover_t).max(press_t),
        );
        let c = rect.center() + egui::vec2(0.0, press_t * 0.8);
        for dy in [-4.0_f32, 0.0, 4.0] {
            ui.painter()
                .circle_filled(egui::Pos2::new(c.x, c.y + dy), 1.35, dot_color);
        }
    }

    finalize_interactive_response(ui, &resp, radius, tokens, false);
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
    }
    resp.on_hover_text("Mission actions")
}

#[allow(clippy::too_many_arguments)]
fn render_pr_actions_menu_popup(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    missions: &[Mission],
    filter: &mut SidebarFilter,
    state: &mut LeftRailState,
    actions: &mut LeftRailActions,
    mission_id: Uuid,
    menu_title: &str,
    trigger_rect: egui::Rect,
    trigger_id: egui::Id,
) {
    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape));
    if esc_pressed {
        state.close_menu();
        set_keyboard_focus_visible(ctx, true);
        restore_focus_id(ctx, trigger_id);
        return;
    }

    let is_done = missions
        .iter()
        .find(|m| m.id == mission_id)
        .is_some_and(|m| m.status == MissionStatus::Done);
    let (toggle_label, toggle_accent) = if is_done {
        ("Reopen", tokens.accent_amber)
    } else {
        ("Mark Done", tokens.accent_mint)
    };

    let menu_w = 126.0;
    let estimated_menu_h = 145.0;
    let content_rect = ctx.content_rect();
    let (x, y) = if let Some(cursor_pos) = state.menu_cursor_pos {
        let x = cursor_pos
            .x
            .clamp(4.0, (content_rect.right() - menu_w - 4.0).max(4.0));
        let y = if cursor_pos.y + estimated_menu_h <= content_rect.bottom() - 4.0 {
            cursor_pos.y.max(4.0)
        } else {
            (cursor_pos.y - estimated_menu_h).max(4.0)
        };
        (x, y)
    } else {
        let x = (trigger_rect.right() - menu_w)
            .clamp(8.0, (content_rect.right() - menu_w - 8.0).max(8.0));
        let y = if trigger_rect.bottom() + 4.0 + estimated_menu_h <= content_rect.bottom() - 8.0 {
            trigger_rect.bottom() + 4.0
        } else {
            (trigger_rect.top() - estimated_menu_h - 4.0).max(8.0)
        };
        (x, y)
    };

    let open_t = entrance_progress(
        ctx,
        egui::Id::unique(("pr_actions_menu_enter", state.menu_open_generation)),
        DURATION_FAST,
    );
    let y_slide = if state.menu_cursor_pos.is_some() {
        0.0
    } else {
        (1.0 - open_t) * 5.0
    };
    let shadow_alpha = ((if tokens.is_dark { 130.0 } else { 45.0 }) * open_t).round() as u8;

    let menu_area_id = egui::Id::unique(("pr_actions_menu_popup", mission_id));
    let toggle_done_item_id = egui::Id::unique(("pr_actions_menu_toggle_done", mission_id));
    let edit_item_id = egui::Id::unique(("pr_actions_menu_edit_name", mission_id));
    let dup_item_id = egui::Id::unique(("pr_actions_menu_duplicate", mission_id));
    let del_item_id = egui::Id::unique(("pr_actions_menu_delete", mission_id));
    let item_ids: [egui::Id; PR_ACTIONS_MENU_ITEM_COUNT] = [
        toggle_done_item_id,
        edit_item_id,
        dup_item_id,
        del_item_id,
    ];

    let mut toggle_done_origin: Option<egui::Pos2> = None;
    let mut edit_clicked = false;
    let mut dup_clicked = false;
    let mut del_clicked = false;

    let area_resp = egui::Area::new(menu_area_id)
        .kind(egui::UiKind::Menu)
        .order(Order::Foreground)
        .fixed_pos(egui::Pos2::new(x, y + y_slide))
        .show(ctx, |ui| {
            if open_t < 0.999 {
                ui.multiply_opacity(open_t.clamp(0.05, 1.0));
            }
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(
                    1.0,
                    blend_color(
                        tokens.border_subtle,
                        tokens.accent_primary,
                        if tokens.is_dark { 0.45 } else { 0.35 },
                    ),
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(5))
                .shadow(Shadow {
                    offset: [0, 8],
                    blur: 20,
                    spread: 0,
                    color: color_with_alpha(Color32::BLACK, shadow_alpha),
                })
                .show(ui, |ui| {
                    ui.set_width(menu_w - 10.0);
                    ui.spacing_mut().item_spacing.y = 3.0;

                    let toggle_resp = pr_actions_menu_item(
                        ui,
                        tokens,
                        toggle_done_item_id,
                        toggle_label,
                        toggle_accent,
                    );
                    if toggle_resp.clicked() {
                        toggle_done_origin = Some(toggle_resp.rect.center());
                    }
                    if pr_actions_menu_item(
                        ui,
                        tokens,
                        edit_item_id,
                        "Rename",
                        tokens.accent_primary,
                    )
                    .clicked()
                    {
                        edit_clicked = true;
                    }
                    if pr_actions_menu_item(
                        ui,
                        tokens,
                        dup_item_id,
                        "Duplicate",
                        tokens.accent_sky,
                    )
                    .clicked()
                    {
                        dup_clicked = true;
                    }

                    let (_, sep_rect) = ui.allocate_space(egui::vec2(ui.available_width(), 5.0));
                    if ui.is_rect_visible(sep_rect) {
                        let sep_y = sep_rect.center().y;
                        ui.painter().line_segment(
                            [
                                egui::Pos2::new(sep_rect.left() + 4.0, sep_y),
                                egui::Pos2::new(sep_rect.right() - 4.0, sep_y),
                            ],
                            Stroke::new(1.0, tokens.border_subtle),
                        );
                    }

                    if pr_actions_menu_danger_item(ui, tokens, del_item_id, "Delete").clicked() {
                        del_clicked = true;
                    }
                });
        });

    ctx.accesskit_node_builder(menu_area_id, |builder| {
        builder.set_role(egui::accesskit::Role::Menu);
        builder.set_label(format!("Mission actions menu: {menu_title}"));
    });

    if let Some(origin) = toggle_done_origin {
        let from_trigger = state.menu_cursor_pos.is_none();
        state.close_menu();
        if is_done && from_trigger {
            restore_focus_id(ctx, trigger_id);
        }
        actions.toggle_mission_done = Some((mission_id, origin));
        return;
    }

    if edit_clicked {
        state.close_menu();
        if let Some(m) = missions.iter().find(|m| m.id == mission_id) {
            let visible_in_filter = match *filter {
                SidebarFilter::Active => m.status != MissionStatus::Done,
                SidebarFilter::Done => m.status == MissionStatus::Done,
                SidebarFilter::All => true,
            };
            if !visible_in_filter {
                *filter = if m.status == MissionStatus::Done {
                    SidebarFilter::Done
                } else {
                    SidebarFilter::Active
                };
            }
            actions.select_mission = Some(m.id);
            state.start_rename(m);
        }
        return;
    }

    if dup_clicked {
        state.close_menu();
        actions.duplicate_mission = Some(mission_id);
        return;
    }

    if del_clicked {
        state.close_menu();
        actions.request_delete = Some(
            DeleteRequest::new(
                DeleteTarget::Mission { mission_id },
                "Delete mission?",
                menu_title,
                "Permanently removes this mission and its requirements.",
            )
            .with_restore_focus(trigger_id),
        );
        return;
    }

    if let Some(focus_idx) = state.menu_focus_index.take() {
        let target = item_ids[focus_idx.min(item_ids.len() - 1)];
        ctx.memory_mut(|m| {
            m.request_focus(target);
            m.move_focus(egui::FocusDirection::None);
        });
    } else if !state.menu_opened_this_frame {
        let focused = ctx.memory(|m| m.focused());
        let cur_idx = item_ids.iter().position(|id| Some(*id) == focused);

        let (arrow_down, arrow_up, home, end, tab) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(Modifiers::NONE, egui::Key::Home),
                i.consume_key(Modifiers::NONE, egui::Key::End),
                i.consume_key(Modifiers::NONE, egui::Key::Tab)
                    || i.consume_key(Modifiers::SHIFT, egui::Key::Tab),
            )
        });

        if tab {
            state.close_menu();
            return;
        } else if arrow_down {
            let next = cur_idx.map_or(0, |idx| (idx + 1) % item_ids.len());
            set_keyboard_focus_visible(ctx, true);
            ctx.memory_mut(|m| {
                m.request_focus(item_ids[next]);
                m.move_focus(egui::FocusDirection::None);
            });
        } else if arrow_up {
            let prev = cur_idx.map_or(item_ids.len() - 1, |idx| {
                (idx + item_ids.len() - 1) % item_ids.len()
            });
            set_keyboard_focus_visible(ctx, true);
            ctx.memory_mut(|m| {
                m.request_focus(item_ids[prev]);
                m.move_focus(egui::FocusDirection::None);
            });
        } else if home {
            set_keyboard_focus_visible(ctx, true);
            ctx.memory_mut(|m| {
                m.request_focus(item_ids[0]);
                m.move_focus(egui::FocusDirection::None);
            });
        } else if end {
            set_keyboard_focus_visible(ctx, true);
            ctx.memory_mut(|m| {
                m.request_focus(item_ids[item_ids.len() - 1]);
                m.move_focus(egui::FocusDirection::None);
            });
        }

        let clicked_outside = ctx.input(|i| {
            if !i.pointer.any_pressed() {
                return false;
            }
            let Some(pos) = i.pointer.interact_pos() else {
                return true;
            };
            let on_trigger = state.menu_cursor_pos.is_none() && trigger_rect.contains(pos);
            !area_resp.response.rect.contains(pos) && !on_trigger
        });
        if clicked_outside {
            state.close_menu();
            return;
        }
    }

    state.menu_opened_this_frame = false;
}

fn pr_actions_menu_item(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: egui::Id,
    label: &str,
    accent: Color32,
) -> egui::Response {
    let desired = egui::vec2(ui.available_width(), 28.0);
    let (_, rect) = ui.allocate_space(desired);
    let resp = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    ui.ctx().accesskit_node_builder(resp.id, |builder| {
        builder.set_role(egui::accesskit::Role::MenuItem);
        builder.set_label(label);
    });

    let radius = CornerRadius::same(6);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let focused = resp.has_focus();
    let active = hovered || focused || pressed;
    let active_t = anim_bool(ui.ctx(), id.with("active"), active, DURATION_MICRO);

    let fill = if active_t > 0.01 {
        color_with_alpha(
            accent,
            ((if tokens.is_dark { 46.0 } else { 28.0 }) * active_t).round() as u8,
        )
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if active_t > 0.05 {
        Stroke::new(
            1.0,
            color_with_alpha(
                accent,
                ((if tokens.is_dark { 130.0 } else { 100.0 }) * active_t).round() as u8,
            ),
        )
    } else {
        Stroke::NONE
    };

    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);

        let dot_pos = egui::Pos2::new(rect.left() + 11.0, rect.center().y);
        let dot_col = blend_color(tokens.text_muted, accent, active_t.max(0.35));
        ui.painter().circle_filled(dot_pos, 2.4, dot_col);

        let text_col = blend_color(tokens.text_secondary, tokens.text_primary, active_t.max(0.45));
        let font_id = egui::FontId::new(12.0, super::theme::semibold_family());
        let galley = ui.painter().layout_no_wrap(label.to_string(), font_id, text_col);
        let text_pos = egui::Pos2::new(
            rect.left() + 21.0,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, text_col);
    }

    finalize_interactive_response(ui, &resp, radius, tokens, false);
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter {
                    vertical_arrows: true,
                    tab: true,
                    ..Default::default()
                },
            );
        });
    }
    resp
}

fn pr_actions_menu_danger_item(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: egui::Id,
    label: &str,
) -> egui::Response {
    let desired = egui::vec2(ui.available_width(), 28.0);
    let (_, rect) = ui.allocate_space(desired);
    let resp = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    ui.ctx().accesskit_node_builder(resp.id, |builder| {
        builder.set_role(egui::accesskit::Role::MenuItem);
        builder.set_label(label);
    });

    let radius = CornerRadius::same(6);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let focused = resp.has_focus();
    let active = hovered || focused || pressed;
    let active_t = anim_bool(ui.ctx(), id.with("active"), active, DURATION_MICRO);

    let vivid_red = if tokens.is_dark {
        Color32::from_rgb(0xFF, 0x3B, 0x3B)
    } else {
        Color32::from_rgb(0xDC, 0x1E, 0x1E)
    };
    let solid_red = if tokens.is_dark {
        Color32::from_rgb(0xDC, 0x26, 0x26)
    } else {
        Color32::from_rgb(0xC8, 0x1E, 0x1E)
    };
    let rest_fill = color_with_alpha(
        Color32::from_rgb(0xEF, 0x23, 0x23),
        if tokens.is_dark { 48 } else { 30 },
    );
    let fill = blend_color(rest_fill, solid_red, active_t);
    let rest_stroke = color_with_alpha(vivid_red, if tokens.is_dark { 115 } else { 90 });
    let active_stroke = if tokens.is_dark {
        Color32::from_rgb(0xFF, 0x6B, 0x6B)
    } else {
        Color32::from_rgb(0x99, 0x1B, 0x1B)
    };
    let stroke = Stroke::new(
        1.0 + 0.25 * active_t,
        blend_color(rest_stroke, active_stroke, active_t),
    );

    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);

        let fg_col = blend_color(vivid_red, Color32::WHITE, active_t);
        let icon_c = egui::Pos2::new(rect.left() + 11.0, rect.center().y);
        let d = 3.2;
        let cross_stroke = Stroke::new(1.75, fg_col);
        ui.painter().line_segment(
            [
                egui::Pos2::new(icon_c.x - d, icon_c.y - d),
                egui::Pos2::new(icon_c.x + d, icon_c.y + d),
            ],
            cross_stroke,
        );
        ui.painter().line_segment(
            [
                egui::Pos2::new(icon_c.x + d, icon_c.y - d),
                egui::Pos2::new(icon_c.x - d, icon_c.y + d),
            ],
            cross_stroke,
        );

        let font_id = egui::FontId::new(12.0, super::theme::semibold_family());
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font_id, fg_col);
        let text_pos = egui::Pos2::new(
            rect.left() + 21.0,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg_col);
    }

    finalize_interactive_response(ui, &resp, radius, tokens, active_t > 0.5);
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter {
                    vertical_arrows: true,
                    tab: true,
                    ..Default::default()
                },
            );
        });
    }
    resp
}

fn render_attached_target_line(ui: &mut Ui, tokens: &ThemeTokens, badge: &str, label: &str) {
    let accent = if badge == "WT" {
        tokens.accent_mint
    } else {
        tokens.accent_sky
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        Frame::new()
            .fill(color_with_alpha(
                accent,
                if tokens.is_dark { 28 } else { 20 },
            ))
            .stroke(Stroke::new(
                0.8,
                color_with_alpha(accent, if tokens.is_dark { 115 } else { 95 }),
            ))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(badge)
                            .size(9.0)
                            .strong()
                            .monospace()
                            .color(accent),
                    )
                    .selectable(false),
                );
            });
        ui.add(
            egui::Label::new(
                RichText::new(label)
                    .size(10.5)
                    .monospace()
                    .color(tokens.text_secondary),
            )
            .truncate()
            .selectable(false),
        );
    });
}

fn nav_button(ui: &mut Ui, tokens: &ThemeTokens, label: &str, active: bool) -> egui::Response {
    let resp = ui.add(
        StyledButton::new(tokens, label, ButtonTone::Secondary)
            .font_size(12.0)
            .strong()
            .selected(active)
            .corner_radius(8)
            .min_size(egui::vec2(ui.available_width(), 32.0)),
    );
    let active_t = anim_bool(ui.ctx(), resp.id.with("nav_bar"), active, DURATION_FAST);
    if ui.is_rect_visible(resp.rect) {
        paint_left_accent_bar(ui.painter(), resp.rect, tokens.accent_primary, active_t);
    }
    resp
}
