use std::collections::HashSet;

use egui::{
    Color32, CornerRadius, Frame, Margin, Modifiers, Order, Panel, RichText, ScrollArea, Sense,
    Shadow, Shape, Stroke, StrokeKind, Ui,
};
use jiff::{Timestamp, ZonedDateTime};
use uuid::Uuid;

use crate::model::{Mission, MissionStatus, OrchestrationTemplate, RepoProfile};
use crate::snooze::{
    SnoozePreset, format_snoozed_until_phrase, is_indefinite_snooze, pick_snooze_preset,
    resolve_snooze_presets, snooze_wake_label,
};

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::motion::{
    DURATION_FAST, DURATION_MICRO, DURATION_SLOW, anim_bool, anim_rect, click_pulse,
    entrance_progress, paint_click_ring, paint_left_accent_bar, transition_progress,
    with_slide_fade,
};
use super::snooze_modal::CustomSnoozeRequest;
use super::theme::{ThemeTokens, blend_color, color_with_alpha};
use super::widgets::{
    ButtonTone, StyledButton, claim_focus_slot, consume_escape_in_workspace,
    enhance_standard_focus, finalize_interactive_response, handle_horizontal_group_arrows,
    restore_focus_id, right_aligned_horizontal, set_focus_region_bounds,
    set_keyboard_focus_visible, shortcut_label,
};

pub const FOCUS_SLOT_NEW_PR_BTN: &str = "left_rail_new_pr_btn";
pub const FOCUS_SLOT_FIRST_PR_CARD: &str = "left_rail_first_pr_card";
const PR_ACTIONS_MENU_ITEM_COUNT: usize = 5;

struct SidebarGroup<'a> {
    group_key: Uuid,
    passes: Vec<&'a Mission>,
}

impl<'a> SidebarGroup<'a> {
    fn has_active(&self) -> bool {
        self.passes
            .iter()
            .any(|m| m.status != MissionStatus::Done)
    }

    fn all_done(&self) -> bool {
        self.passes
            .iter()
            .all(|m| m.status == MissionStatus::Done)
    }

    fn matches_filter(&self, filter: SidebarFilter) -> bool {
        match filter {
            SidebarFilter::Active => self.has_active(),
            SidebarFilter::Done => self.all_done(),
            SidebarFilter::All => true,
        }
    }

    /// True when the group has active passes and every one is currently snoozed.
    fn is_snoozed_at(&self, now: Timestamp) -> bool {
        self.has_active()
            && self
                .passes
                .iter()
                .filter(|m| m.status != MissionStatus::Done)
                .all(|m| m.is_snoozed_at(now))
    }

    /// True when the group has at least one active, unsnoozed pass.
    fn is_unsnoozed_active_at(&self, now: Timestamp) -> bool {
        self.has_active() && !self.is_snoozed_at(now)
    }

    /// Earliest wake time among currently snoozed passes in this group.
    fn earliest_snooze_until(&self, now: Timestamp) -> Option<Timestamp> {
        self.passes
            .iter()
            .filter(|m| m.is_snoozed_at(now))
            .filter_map(|m| m.snoozed_until)
            .min()
    }

    fn latest_pass(&self) -> &'a Mission {
        self.passes.last().expect("SidebarGroup is non-empty")
    }
}

fn build_sidebar_groups(missions: &[Mission]) -> Vec<SidebarGroup<'_>> {
    let mut groups: Vec<SidebarGroup<'_>> = Vec::new();
    for m in missions {
        let key = m.group_key();
        if let Some(existing) = groups.iter_mut().find(|g| g.group_key == key) {
            existing.passes.push(m);
        } else {
            groups.push(SidebarGroup {
                group_key: key,
                passes: vec![m],
            });
        }
    }
    for group in &mut groups {
        if group.passes.len() > 1 {
            group
                .passes
                .sort_by_key(|m| (m.created_at, m.effective_pass_number()));
        }
    }
    groups
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarFilter {
    #[default]
    Active,
    Done,
    All,
}

/// Where the snooze dropdown parks keyboard focus when it opens without a
/// pointer click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnoozeMenuInitialFocus {
    First,
    Last,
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
    pub collapsed_series: HashSet<Uuid>,
    pub open_snooze_menu_mission_id: Option<Uuid>,
    snooze_menu_open_generation: u64,
    snooze_menu_initial_focus: Option<SnoozeMenuInitialFocus>,
    snooze_menu_opened_this_frame: bool,
    snooze_menu_trigger_id: Option<egui::Id>,
    pub snooze_menu_presets: Vec<SnoozePreset>,
    pub snoozed_section_expanded: bool,
}

impl LeftRailState {
    pub fn expand_series(&mut self, series_id: Uuid) {
        self.collapsed_series.remove(&series_id);
    }

    pub fn start_rename(&mut self, mission: &Mission) {
        self.close_menu();
        self.close_snooze_menu();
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

    pub fn is_snooze_menu_open(&self) -> bool {
        self.open_snooze_menu_mission_id.is_some()
    }

    /// Opens the snooze dropdown, resolving the live preset list exactly once.
    pub fn open_snooze_menu(
        &mut self,
        mission_id: Uuid,
        trigger_id: egui::Id,
        initial_focus: Option<SnoozeMenuInitialFocus>,
    ) {
        self.open_snooze_menu_mission_id = Some(mission_id);
        self.snooze_menu_open_generation = self.snooze_menu_open_generation.wrapping_add(1);
        self.snooze_menu_initial_focus = initial_focus;
        self.snooze_menu_opened_this_frame = true;
        self.snooze_menu_trigger_id = Some(trigger_id);
        self.snooze_menu_presets = resolve_snooze_presets(&ZonedDateTime::now());
    }

    pub fn close_snooze_menu(&mut self) -> Option<egui::Id> {
        self.open_snooze_menu_mission_id = None;
        self.snooze_menu_initial_focus = None;
        self.snooze_menu_opened_this_frame = false;
        self.snooze_menu_trigger_id.take()
    }

    /// Closes both the context menu and the snooze dropdown.
    pub fn close_all_menus(&mut self) {
        self.close_menu();
        self.close_snooze_menu();
    }
}

pub struct LeftRailActions {
    pub new_pr_review: bool,
    pub select_mission: Option<Uuid>,
    pub toggle_mission_done: Option<(Uuid, egui::Pos2)>,
    pub start_next_pass: Option<Uuid>,
    pub rename_mission: Option<(Uuid, String)>,
    pub duplicate_mission: Option<Uuid>,
    pub request_delete: Option<DeleteRequest>,
    pub snooze_mission: Option<(Uuid, Timestamp)>,
    pub unsnooze_mission: Option<Uuid>,
    pub request_custom_snooze: Option<CustomSnoozeRequest>,
    /// Set when a fixed-time preset lapsed while the menu stayed open.
    pub snooze_preset_expired: bool,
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
        start_next_pass: None,
        rename_mission: None,
        duplicate_mission: None,
        request_delete: None,
        snooze_mission: None,
        unsnooze_mission: None,
        request_custom_snooze: None,
        snooze_preset_expired: false,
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
    if let Some(snooze_id) = state.open_snooze_menu_mission_id
        && (state.renaming_mission_id.is_some() || !missions.iter().any(|m| m.id == snooze_id))
    {
        state.close_snooze_menu();
    }

    let now = Timestamp::now();
    let now_zoned = ZonedDateTime::now();
    let mut active_menu_anchor: Option<(Uuid, String, egui::Rect, egui::Id)> = None;
    let mut active_snooze_anchor: Option<(Uuid, String, egui::Rect, egui::Id)> = None;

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

            let all_groups = build_sidebar_groups(missions);
            let active_count = all_groups
                .iter()
                .filter(|g| g.is_unsnoozed_active_at(now))
                .count();
            let done_count = all_groups.iter().filter(|g| g.all_done()).count();
            let all_count = all_groups.len();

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
                            let filtered_groups: Vec<&SidebarGroup<'_>> = all_groups
                                .iter()
                                .filter(|g| match *filter {
                                    SidebarFilter::Active => g.is_unsnoozed_active_at(now),
                                    _ => g.matches_filter(*filter),
                                })
                                .collect();

                            let snoozed_groups: Vec<&SidebarGroup<'_>> =
                                if *filter == SidebarFilter::Active {
                                    let mut groups: Vec<&SidebarGroup<'_>> = all_groups
                                        .iter()
                                        .filter(|g| g.is_snoozed_at(now))
                                        .collect();
                                    groups.sort_by_key(|g| {
                                        g.earliest_snooze_until(now)
                                            .map(|until| until.as_second())
                                            .unwrap_or(i64::MAX)
                                    });
                                    groups
                                } else {
                                    Vec::new()
                                };

                            let showing_pr_view = !in_repos_view && !in_templates_view;
                            let displayed_mission_id =
                                showing_pr_view.then_some(selected_mission_id).flatten();

                            let snoozed_visible = *filter == SidebarFilter::Active
                                && state.snoozed_section_expanded;
                            let hidden_selected = displayed_mission_id.and_then(|sel_id| {
                                let in_main = filtered_groups
                                    .iter()
                                    .any(|g| g.passes.iter().any(|m| m.id == sel_id));
                                let in_shelf = snoozed_visible
                                    && snoozed_groups
                                        .iter()
                                        .any(|g| g.passes.iter().any(|m| m.id == sel_id));
                                if in_main || in_shelf {
                                    None
                                } else {
                                    missions.iter().find(|m| m.id == sel_id)
                                }
                            });
                            if let Some(sel_mission) = hidden_selected {
                                let title_text =
                                    sel_mission.display_label(templates, "New Mission");
                                let is_open_done = sel_mission.status == MissionStatus::Done;
                                let is_open_snoozed = sel_mission.is_snoozed_at(now);
                                let open_group = if is_open_snoozed {
                                    "Snoozed"
                                } else if is_open_done {
                                    "Done"
                                } else {
                                    "Active"
                                };
                                let s_color = if is_open_snoozed {
                                    tokens.accent_amber
                                } else if is_open_done {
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
                                let pin_resp = pin_resp.on_hover_text(if is_open_snoozed {
                                    let phrase = sel_mission
                                        .snoozed_until
                                        .map(|until| format_snoozed_until_phrase(until, &now_zoned))
                                        .unwrap_or_else(|| "Snoozed".to_string());
                                    format!("{phrase} — click to show")
                                } else {
                                    format!(
                                        "Open from {open_group} — click to switch to {open_group}"
                                    )
                                });
                                if pin_resp.secondary_clicked() {
                                    if state.renaming_mission_id.is_some() {
                                        state.cancel_rename();
                                    }
                                    state.close_snooze_menu();
                                    let cursor_pos =
                                        pointer_cursor_pos(ui, pin_resp.rect.center());
                                    state.open_menu_at_cursor(
                                        sel_mission.id,
                                        pin_resp.id,
                                        cursor_pos,
                                    );
                                } else if pin_resp.clicked() {
                                    state.close_menu();
                                    state.close_snooze_menu();
                                    state.expand_series(sel_mission.group_key());
                                    let group_all_done = all_groups
                                        .iter()
                                        .find(|g| g.group_key == sel_mission.group_key())
                                        .map_or(is_open_done, SidebarGroup::all_done);
                                    if is_open_snoozed {
                                        *filter = SidebarFilter::Active;
                                        state.snoozed_section_expanded = true;
                                    } else {
                                        *filter = if group_all_done {
                                            SidebarFilter::Done
                                        } else {
                                            SidebarFilter::Active
                                        };
                                    }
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

                            let snoozed_count = snoozed_groups.len();
                            if filtered_groups.is_empty() {
                                let show_shelf =
                                    *filter == SidebarFilter::Active && snoozed_count > 0;
                                if show_shelf {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("No active missions")
                                            .size(11.5)
                                            .color(tokens.text_muted),
                                    );
                                } else {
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
                            }

                            let mut sequence: Vec<Option<&SidebarGroup<'_>>> =
                                filtered_groups.iter().map(|group| Some(*group)).collect();
                            if *filter == SidebarFilter::Active && snoozed_count > 0 {
                                sequence.push(None);
                                if state.snoozed_section_expanded {
                                    sequence.extend(
                                        snoozed_groups.iter().map(|group| Some(*group)),
                                    );
                                }
                            }

                            let mut card_idx = 0usize;
                            for item in sequence {
                                let Some(group) = item else {
                                    render_snoozed_section_header(
                                        ui,
                                        tokens,
                                        state,
                                        snoozed_count,
                                    );
                                    continue;
                                };
                                let is_first_card = card_idx == 0;
                                card_idx += 1;
                                if group.passes.len() > 1 {
                                    render_mission_series_card(
                                        ui,
                                        tokens,
                                        group,
                                        is_first_card,
                                        repos,
                                        templates,
                                        displayed_mission_id,
                                        state,
                                        &mut actions,
                                        &mut active_menu_anchor,
                                        &mut active_snooze_anchor,
                                    );
                                    ui.add_space(6.0);
                                    continue;
                                }
                                let mission = group.passes[0];
                                // Show the PR as selected in the sidebar only when it is actively
                                // displayed in the central panel (not when viewing Repos / Templates).
                                let is_selected = displayed_mission_id == Some(mission.id);
                                let is_renaming = state.renaming_mission_id == Some(mission.id);
                                let is_done = mission.status == MissionStatus::Done;
                                let is_snoozed = mission.is_snoozed_at(now);
                                let s_color = if is_done {
                                    tokens.accent_mint
                                } else if is_snoozed {
                                    tokens.accent_amber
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
                                let status_text = if is_done {
                                    "Done"
                                } else if is_snoozed {
                                    "Snoozed"
                                } else {
                                    "Active"
                                };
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
                                let mut snooze_slot_rect = None;

                                // Line 1: colored status dot + wrapped full title (+ reserved slots
                                // for the snooze clock & actions menu when selected).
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

                                                if !is_done {
                                                    ui.add_space(2.0);
                                                    let (snooze_slot, _) = ui.allocate_exact_size(
                                                        egui::vec2(20.0, 20.0),
                                                        Sense::hover(),
                                                    );
                                                    snooze_slot_rect = Some(snooze_slot);
                                                }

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
                                    if mission.is_follow_up_pass() {
                                        Frame::new()
                                            .fill(color_with_alpha(
                                                tokens.accent_primary,
                                                if tokens.is_dark { 36 } else { 24 },
                                            ))
                                            .stroke(Stroke::new(
                                                0.8,
                                                color_with_alpha(
                                                    tokens.accent_primary,
                                                    if tokens.is_dark { 135 } else { 110 },
                                                ),
                                            ))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(5, 2))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "Pass {}",
                                                            mission.effective_pass_number()
                                                        ))
                                                        .size(9.5)
                                                        .strong()
                                                        .color(tokens.accent_primary),
                                                    )
                                                    .selectable(false),
                                                );
                                            });
                                    }
                                    if is_snoozed && let Some(until) = mission.snoozed_until {
                                        render_snooze_badge(ui, tokens, until, now, &now_zoned);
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
                                if is_first_card {
                                    claim_focus_slot(ui, &card_resp, FOCUS_SLOT_FIRST_PR_CARD);
                                }

                                // Render inline clock + actions buttons AFTER the card interaction
                                // via `new_child` so they sit on top in hit-testing, follow the card
                                // cleanly in left-to-right Tab order, and do NOT rewind the cursor.
                                let mut snooze_interacted = false;
                                let mut snooze_anchor: Option<(egui::Rect, egui::Id)> = None;
                                if let Some(slot) = snooze_slot_rect {
                                    let mut snooze_ui = ui.new_child(
                                        egui::UiBuilder::new().max_rect(slot).layout(
                                            egui::Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                        ),
                                    );
                                    snooze_ui.multiply_opacity(sel_t.clamp(0.15, 1.0));
                                    let (snooze_resp, snooze_id, interacted) =
                                        render_snooze_trigger(
                                            &mut snooze_ui,
                                            tokens,
                                            state,
                                            mission.id,
                                            &title_text,
                                            is_snoozed,
                                            mission.snoozed_until,
                                        );
                                    snooze_anchor = Some((snooze_resp.rect, snooze_id));
                                    snooze_interacted = interacted;
                                }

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
                                        state.close_snooze_menu();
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
                                            state.close_snooze_menu();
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
                                            state.close_snooze_menu();
                                            state.open_menu(mission.id, menu_btn_id, Some(0));
                                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                                        } else if arrow_up {
                                            menu_interacted = true;
                                            state.close_snooze_menu();
                                            state.open_menu(
                                                mission.id,
                                                menu_btn_id,
                                                Some(PR_ACTIONS_MENU_ITEM_COUNT - 1),
                                            );
                                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                                        }
                                    }
                                }

                                // Hover overlay clock for unselected active rows (also kept
                                // visible while its snooze menu is open).
                                let show_hover_clock = !is_selected
                                    && !is_done
                                    && (hovered
                                        || ui.rect_contains_pointer(card_resp.rect)
                                        || state.open_snooze_menu_mission_id == Some(mission.id));
                                if show_hover_clock {
                                    let rect = egui::Rect::from_min_size(
                                        egui::pos2(
                                            card_resp.rect.right() - 28.0,
                                            card_resp.rect.top() + 7.0,
                                        ),
                                        egui::vec2(20.0, 20.0),
                                    );
                                    if ui.is_rect_visible(rect) {
                                        ui.painter().rect_filled(
                                            rect.expand(2.0),
                                            CornerRadius::same(6),
                                            color_with_alpha(
                                                tokens.bg_surface_elevated,
                                                if tokens.is_dark { 225 } else { 240 },
                                            ),
                                        );
                                    }
                                    let mut snooze_ui = ui.new_child(
                                        egui::UiBuilder::new().max_rect(rect).layout(
                                            egui::Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                        ),
                                    );
                                    let (snooze_resp, snooze_id, interacted) =
                                        render_snooze_trigger(
                                            &mut snooze_ui,
                                            tokens,
                                            state,
                                            mission.id,
                                            &title_text,
                                            is_snoozed,
                                            mission.snoozed_until,
                                        );
                                    snooze_anchor = Some((snooze_resp.rect, snooze_id));
                                    snooze_interacted = interacted;
                                }

                                if !menu_interacted
                                    && !snooze_interacted
                                    && card_resp.secondary_clicked()
                                {
                                    if state.renaming_mission_id.is_some() {
                                        state.cancel_rename();
                                    }
                                    state.close_snooze_menu();
                                    let restore_id = trigger_anchor
                                        .map(|(_, id)| id)
                                        .unwrap_or(card_resp.id);
                                    let cursor_pos =
                                        pointer_cursor_pos(ui, card_resp.rect.center());
                                    state.open_menu_at_cursor(mission.id, restore_id, cursor_pos);
                                } else if !menu_interacted
                                    && !snooze_interacted
                                    && card_resp.double_clicked()
                                {
                                    actions.select_mission = Some(mission.id);
                                    state.start_rename(mission);
                                } else if !menu_interacted
                                    && !snooze_interacted
                                    && card_resp.clicked()
                                {
                                    if state.renaming_mission_id.is_some() {
                                        state.cancel_rename();
                                    }
                                    if state.open_menu_mission_id != Some(mission.id) {
                                        state.close_menu();
                                    }
                                    if state.open_snooze_menu_mission_id != Some(mission.id) {
                                        state.close_snooze_menu();
                                    }
                                    actions.select_mission = Some(mission.id);
                                }

                                if state.open_snooze_menu_mission_id == Some(mission.id) {
                                    let (anchor_rect, restore_id) = snooze_anchor
                                        .unwrap_or((egui::Rect::NOTHING, card_resp.id));
                                    active_snooze_anchor = Some((
                                        mission.id,
                                        title_text.clone(),
                                        anchor_rect,
                                        restore_id,
                                    ));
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

    if let Some((snooze_mission_id, snooze_title, trigger_rect, trigger_id)) = active_snooze_anchor
    {
        render_snooze_menu_popup(
            ui.ctx(),
            tokens,
            missions,
            state,
            &mut actions,
            snooze_mission_id,
            &snooze_title,
            trigger_rect,
            trigger_id,
        );
    } else if state.open_snooze_menu_mission_id.is_some() {
        state.close_snooze_menu();
    }

    set_focus_region_bounds(ui.ctx(), None, Some(panel_resp.response.rect.right()));

    actions
}

#[allow(clippy::too_many_arguments)]
fn render_mission_series_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    group: &SidebarGroup<'_>,
    is_first_card: bool,
    repos: &[RepoProfile],
    templates: &[OrchestrationTemplate],
    displayed_mission_id: Option<Uuid>,
    state: &mut LeftRailState,
    actions: &mut LeftRailActions,
    active_menu_anchor: &mut Option<(Uuid, String, egui::Rect, egui::Id)>,
    active_snooze_anchor: &mut Option<(Uuid, String, egui::Rect, egui::Id)>,
) {
    let now = Timestamp::now();
    let now_zoned = ZonedDateTime::now();
    let latest = group.latest_pass();
    let title_text = latest.display_label(templates, "New Mission");
    let group_has_selected =
        displayed_mission_id.is_some_and(|sel| group.passes.iter().any(|m| m.id == sel));
    let renaming_in_group = state
        .renaming_mission_id
        .and_then(|rid| group.passes.iter().find(|m| m.id == rid).copied());
    let is_collapsed =
        state.collapsed_series.contains(&group.group_key) && renaming_in_group.is_none();
    let group_dot_col = if group.all_done() {
        tokens.accent_mint
    } else if group.is_snoozed_at(now) {
        tokens.accent_amber
    } else {
        tokens.accent_sky
    };

    let is_fast = latest.is_fast_mode();
    let inline_repo_name = if is_fast {
        latest
            .inline_repo
            .as_ref()
            .map(|r| r.name.trim())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let attached_repo_name = latest.attached_repo_display_name();
    let attached_target = latest.attached_target_badge_and_label();
    let has_fast_repo_label = inline_repo_name.is_some() || attached_repo_name.is_some();
    let repo_name = if is_fast {
        inline_repo_name.or(attached_repo_name).unwrap_or("Fast")
    } else {
        latest
            .repo_id
            .and_then(|id| repos.iter().find(|r| r.id == id))
            .map(|r| r.name.as_str())
            .or(attached_repo_name)
            .unwrap_or("No repo")
    };

    let group_fill = if group_has_selected {
        blend_color(
            tokens.bg_surface,
            tokens.accent_primary,
            if tokens.is_dark { 0.08 } else { 0.05 },
        )
    } else {
        tokens.bg_surface
    };
    let group_stroke = if group_has_selected {
        Stroke::new(
            1.1,
            color_with_alpha(
                tokens.accent_primary,
                if tokens.is_dark { 125 } else { 105 },
            ),
        )
    } else {
        Stroke::new(1.0, tokens.border_subtle)
    };

    Frame::new()
        .fill(group_fill)
        .stroke(group_stroke)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin {
            left: 10,
            right: 8,
            top: 8,
            bottom: 7,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());

            // 1. Group Header (Mission title, collapse toggle, repo & pass count)
            if let Some(renaming_mission) = renaming_in_group {
                let esc_pressed = consume_escape_in_workspace(ui);
                let mut save_clicked = false;
                let mut cancel_clicked = false;
                let mut enter_pressed = false;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (dot_rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 14.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.6, group_dot_col);
                    let edit_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.rename_buf)
                            .id_salt(("left_rail_series_rename", group.group_key))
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
                    if edit_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        enter_pressed = true;
                    }
                });

                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    right_aligned_horizontal(
                        ui,
                        ("left_rail_series_rename_actions", group.group_key),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui
                                .add(
                                    StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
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
                                        ButtonTone::SoftAccent(tokens.accent_primary),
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

                if esc_pressed || cancel_clicked {
                    state.cancel_rename();
                } else if save_clicked || enter_pressed {
                    actions.rename_mission = Some((
                        renaming_mission.id,
                        state.rename_buf.trim().to_string(),
                    ));
                    state.cancel_rename();
                }
            } else {
                ui.horizontal_top(|ui| {
                    let (dot_rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 16.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 3.4, group_dot_col);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        let toggle_label = format!("{}p", group.passes.len());
                        let toggle_resp = ui
                            .add(
                                StyledButton::new(tokens, toggle_label, ButtonTone::Ghost)
                                    .disclosure_chevron(!is_collapsed)
                                    .font_size(10.0)
                                    .strong()
                                    .text_color(tokens.accent_primary)
                                    .corner_radius(5)
                                    .padding(egui::vec2(5.0, 2.0))
                                    .accessible_label(format!(
                                        "Toggle passes for {title_text}"
                                    )),
                            )
                            .on_hover_text(if is_collapsed {
                                "Expand passes"
                            } else {
                                "Collapse passes"
                            });
                        if toggle_resp.clicked() {
                            if is_collapsed {
                                state.collapsed_series.remove(&group.group_key);
                            } else {
                                state.collapsed_series.insert(group.group_key);
                            }
                        }

                        ui.add_space(3.0);

                        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                            let hdr_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&title_text)
                                        .size(12.2)
                                        .strong()
                                        .color(if group_has_selected {
                                            tokens.text_primary
                                        } else {
                                            blend_color(
                                                tokens.text_secondary,
                                                tokens.text_primary,
                                                0.55,
                                            )
                                        }),
                                )
                                .wrap()
                                .sense(Sense::click()),
                            );
                            if hdr_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if hdr_resp.double_clicked() {
                                actions.select_mission = Some(latest.id);
                                state.start_rename(latest);
                            } else if hdr_resp.clicked() {
                                if is_collapsed {
                                    state.collapsed_series.remove(&group.group_key);
                                }
                                actions.select_mission = Some(latest.id);
                            }
                        });
                    });
                });
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                Frame::new()
                    .fill(if is_fast {
                        color_with_alpha(tokens.accent_mint, if tokens.is_dark { 26 } else { 18 })
                    } else {
                        tokens.bg_input
                    })
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(repo_name)
                                    .size(10.0)
                                    .color(if is_fast && !has_fast_repo_label {
                                        tokens.accent_mint
                                    } else {
                                        tokens.text_secondary
                                    }),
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
                                        .size(9.0)
                                        .strong()
                                        .color(tokens.accent_mint),
                                )
                                .selectable(false),
                            );
                        });
                }
                if let Some(until) = group.earliest_snooze_until(now) {
                    render_snooze_badge(ui, tokens, until, now, &now_zoned);
                }
            });

            if let Some((badge, label)) = &attached_target {
                ui.add_space(4.0);
                render_attached_target_line(ui, tokens, badge, label);
            }

            if is_collapsed {
                return;
            }

            ui.add_space(6.0);

            // 2. Indented pass sub-items with subtle vertical rail connector
            let rail_top_y = ui.cursor().top();
            let rail_x = ui.cursor().left() + 5.0;
            let rail_slot = ui.painter().add(Shape::Noop);
            let mut branch_ys: Vec<(f32, f32)> = Vec::with_capacity(group.passes.len());

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_min_width(ui.available_width());
                    for (sub_idx, pass) in group.passes.iter().enumerate() {
                let is_selected = displayed_mission_id == Some(pass.id);
                let pass_done = pass.status == MissionStatus::Done;
                let pass_is_snoozed = pass.is_snoozed_at(now);
                let pass_dot_col = if pass_done {
                    tokens.accent_mint
                } else if pass_is_snoozed {
                    tokens.accent_amber
                } else {
                    tokens.accent_sky
                };
                let pass_num = pass.effective_pass_number();
                let pass_label = format!("Pass {pass_num}");
                let pass_status_text = if pass_done {
                    "Done"
                } else if pass_is_snoozed {
                    "Snoozed"
                } else {
                    "Active"
                };
                let pass_menu_title = format!("{title_text} — {pass_label}");
                let sub_radius = CornerRadius::same(7);

                let mut prepared = Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::new(
                        if is_selected { 1.3 } else { 0.9 },
                        Color32::TRANSPARENT,
                    ))
                    .corner_radius(sub_radius)
                    .inner_margin(Margin {
                        left: 9,
                        right: 6,
                        top: 5,
                        bottom: 5,
                    })
                    .begin(ui);

                prepared
                    .content_ui
                    .set_min_width(prepared.content_ui.available_width());

                let mut menu_slot_rect = None;
                let mut snooze_slot_rect = None;

                prepared.content_ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (dot_rect, _) =
                        ui.allocate_exact_size(egui::vec2(7.0, 15.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_rect.center(), 2.9, pass_dot_col);

                    let label_col = if is_selected {
                        tokens.text_primary
                    } else if pass_done {
                        tokens.text_muted
                    } else {
                        blend_color(tokens.text_secondary, tokens.text_primary, 0.5)
                    };

                    if is_selected {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            let (menu_slot, _) = ui.allocate_exact_size(
                                egui::vec2(20.0, 15.0),
                                Sense::hover(),
                            );
                            menu_slot_rect = Some(menu_slot);

                            if !pass_done {
                                ui.add_space(2.0);
                                let (snooze_slot, _) = ui.allocate_exact_size(
                                    egui::vec2(20.0, 15.0),
                                    Sense::hover(),
                                );
                                snooze_slot_rect = Some(snooze_slot);
                            }

                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&pass_label)
                                                .size(11.5)
                                                .strong()
                                                .color(label_col),
                                        )
                                        .selectable(false),
                                    );
                                    if pass_done {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new("Done")
                                                    .size(9.5)
                                                    .color(tokens.accent_mint),
                                            )
                                            .selectable(false),
                                        );
                                    } else if pass_is_snoozed
                                        && let Some(until) = pass.snoozed_until
                                    {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "Snoozed {}",
                                                    snooze_wake_label(until, now)
                                                ))
                                                .size(9.5)
                                                .color(tokens.accent_amber),
                                            )
                                            .selectable(false),
                                        );
                                    }
                                },
                            );
                        });
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&pass_label)
                                    .size(11.5)
                                    .strong()
                                    .color(label_col),
                            )
                            .selectable(false),
                        );
                        if pass_done {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("Done")
                                                .size(9.5)
                                                .color(tokens.accent_mint),
                                        )
                                        .selectable(false),
                                    );
                                },
                            );
                        } else if pass_is_snoozed && let Some(until) = pass.snoozed_until {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Snoozed {}",
                                        snooze_wake_label(until, now)
                                    ))
                                    .size(9.5)
                                    .color(tokens.accent_amber),
                                )
                                .selectable(false),
                            );
                        }
                    }
                });

                let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
                let sub_resp = ui.allocate_rect(outer_rect, Sense::click());
                branch_ys.push((sub_resp.rect.center().y, sub_resp.rect.left()));

                let hovered = sub_resp.enabled() && sub_resp.hovered();
                let pressed = sub_resp.enabled() && sub_resp.is_pointer_button_down_on();
                let anim_id = egui::Id::unique(("pr_pass_sub_anim", pass.id));
                let hover_t = anim_bool(ui.ctx(), anim_id.with("hover"), hovered, DURATION_MICRO);
                let press_t = anim_bool(ui.ctx(), anim_id.with("press"), pressed, 0.075);
                let sel_t = anim_bool(ui.ctx(), anim_id.with("sel"), is_selected, DURATION_FAST);

                let unsel_fill = blend_color(
                    tokens.bg_surface_elevated,
                    tokens.hover_surface(),
                    hover_t,
                );
                let sel_fill = blend_color(
                    tokens.bg_surface_elevated,
                    tokens.accent_primary,
                    if tokens.is_dark { 0.24 } else { 0.15 },
                );
                prepared.frame.fill = blend_color(
                    blend_color(unsel_fill, sel_fill, sel_t),
                    sel_fill,
                    press_t * 0.5,
                );
                let active_t = sel_t.max(hover_t * 0.65).max(press_t);
                prepared.frame.stroke = Stroke::new(
                    0.9 + 0.5 * sel_t,
                    blend_color(tokens.border_subtle, tokens.accent_primary, active_t),
                );
                prepared.paint(ui);

                paint_left_accent_bar(ui.painter(), sub_resp.rect, tokens.accent_primary, sel_t);

                let pass_acc_label = format!(
                    "Mission: {title_text} — {pass_label} ({repo_name}, {pass_status_text})"
                );
                sub_resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        ui.is_enabled(),
                        is_selected,
                        &pass_acc_label,
                    )
                });
                finalize_interactive_response(ui, &sub_resp, sub_radius, tokens, false);
                if is_first_card && sub_idx == 0 {
                    claim_focus_slot(ui, &sub_resp, FOCUS_SLOT_FIRST_PR_CARD);
                }

                let mut snooze_interacted = false;
                let mut snooze_anchor: Option<(egui::Rect, egui::Id)> = None;
                if let Some(slot) = snooze_slot_rect {
                    let mut snooze_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(slot).layout(
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        ),
                    );
                    snooze_ui.multiply_opacity(sel_t.clamp(0.15, 1.0));
                    let (snooze_resp, snooze_id, interacted) = render_snooze_trigger(
                        &mut snooze_ui,
                        tokens,
                        state,
                        pass.id,
                        &pass_menu_title,
                        pass_is_snoozed,
                        pass.snoozed_until,
                    );
                    snooze_anchor = Some((snooze_resp.rect, snooze_id));
                    snooze_interacted = interacted;
                }

                let mut menu_interacted = false;
                let mut trigger_anchor: Option<(egui::Rect, egui::Id)> = None;
                if let Some(slot) = menu_slot_rect {
                    let mut menu_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(slot).layout(
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        ),
                    );
                    menu_ui.multiply_opacity(sel_t.clamp(0.15, 1.0));
                    let menu_btn_id = egui::Id::unique(("pr_actions_menu_btn", pass.id));
                    let is_menu_open = state.open_menu_mission_id == Some(pass.id);
                    let menu_resp = pr_actions_menu_trigger(
                        &mut menu_ui,
                        tokens,
                        menu_btn_id,
                        &pass_menu_title,
                        is_menu_open,
                    );
                    trigger_anchor = Some((menu_resp.rect, menu_btn_id));

                    if menu_resp.secondary_clicked() {
                        menu_interacted = true;
                        if state.renaming_mission_id.is_some() {
                            state.cancel_rename();
                        }
                        state.close_snooze_menu();
                        let cursor_pos =
                            pointer_cursor_pos(&menu_ui, menu_resp.rect.left_bottom());
                        state.open_menu_at_cursor(pass.id, menu_btn_id, cursor_pos);
                    } else if menu_resp.clicked() {
                        menu_interacted = true;
                        let pointer_clicked = menu_resp.clicked_by(egui::PointerButton::Primary)
                            && menu_ui.input(|i| {
                                i.pointer.primary_clicked()
                                    || i.pointer.any_released()
                                    || i.events
                                        .iter()
                                        .any(|e| matches!(e, egui::Event::PointerButton { .. }))
                            });
                        if is_menu_open && state.menu_cursor_pos.is_none() {
                            state.close_menu();
                            if !pointer_clicked {
                                set_keyboard_focus_visible(menu_ui.ctx(), true);
                                restore_focus_id(menu_ui.ctx(), menu_btn_id);
                            }
                        } else {
                            state.close_snooze_menu();
                            let initial_focus = if pointer_clicked { None } else { Some(0) };
                            state.open_menu(pass.id, menu_btn_id, initial_focus);
                            if !pointer_clicked {
                                set_keyboard_focus_visible(menu_ui.ctx(), true);
                            }
                        }
                    } else if !is_menu_open && menu_resp.has_focus() {
                        let (arrow_down, arrow_up) = menu_ui.input_mut(|i| {
                            (
                                i.consume_key(Modifiers::NONE, egui::Key::ArrowDown),
                                i.consume_key(Modifiers::NONE, egui::Key::ArrowUp),
                            )
                        });
                        if arrow_down {
                            menu_interacted = true;
                            state.close_snooze_menu();
                            state.open_menu(pass.id, menu_btn_id, Some(0));
                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                        } else if arrow_up {
                            menu_interacted = true;
                            state.close_snooze_menu();
                            state.open_menu(
                                pass.id,
                                menu_btn_id,
                                Some(PR_ACTIONS_MENU_ITEM_COUNT - 1),
                            );
                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                        }
                    }
                }

                let show_hover_clock = !is_selected
                    && !pass_done
                    && (hovered
                        || ui.rect_contains_pointer(sub_resp.rect)
                        || state.open_snooze_menu_mission_id == Some(pass.id));
                if show_hover_clock {
                    let rect = egui::Rect::from_center_size(
                        egui::pos2(sub_resp.rect.right() - 14.0, sub_resp.rect.center().y),
                        egui::vec2(20.0, 15.0),
                    );
                    if ui.is_rect_visible(rect) {
                        ui.painter().rect_filled(
                            rect.expand(1.5),
                            CornerRadius::same(5),
                            color_with_alpha(
                                tokens.bg_surface_elevated,
                                if tokens.is_dark { 225 } else { 240 },
                            ),
                        );
                    }
                    let mut snooze_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(rect).layout(
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        ),
                    );
                    let (snooze_resp, snooze_id, interacted) = render_snooze_trigger(
                        &mut snooze_ui,
                        tokens,
                        state,
                        pass.id,
                        &pass_menu_title,
                        pass_is_snoozed,
                        pass.snoozed_until,
                    );
                    snooze_anchor = Some((snooze_resp.rect, snooze_id));
                    snooze_interacted = interacted;
                }

                if !menu_interacted && !snooze_interacted && sub_resp.secondary_clicked() {
                    if state.renaming_mission_id.is_some() {
                        state.cancel_rename();
                    }
                    state.close_snooze_menu();
                    let restore_id = trigger_anchor.map(|(_, id)| id).unwrap_or(sub_resp.id);
                    let cursor_pos = pointer_cursor_pos(ui, sub_resp.rect.center());
                    state.open_menu_at_cursor(pass.id, restore_id, cursor_pos);
                } else if !menu_interacted && !snooze_interacted && sub_resp.clicked() {
                    if state.renaming_mission_id.is_some() {
                        state.cancel_rename();
                    }
                    if state.open_menu_mission_id != Some(pass.id) {
                        state.close_menu();
                    }
                    if state.open_snooze_menu_mission_id != Some(pass.id) {
                        state.close_snooze_menu();
                    }
                    actions.select_mission = Some(pass.id);
                }

                if state.open_snooze_menu_mission_id == Some(pass.id) {
                    let (anchor_rect, restore_id) =
                        snooze_anchor.unwrap_or((egui::Rect::NOTHING, sub_resp.id));
                    *active_snooze_anchor =
                        Some((pass.id, pass_menu_title.clone(), anchor_rect, restore_id));
                }

                if state.open_menu_mission_id == Some(pass.id) {
                    let (anchor_rect, restore_id) =
                        trigger_anchor.unwrap_or((egui::Rect::NOTHING, sub_resp.id));
                    *active_menu_anchor = Some((pass.id, pass_menu_title, anchor_rect, restore_id));
                }

                if sub_idx + 1 < group.passes.len() {
                    ui.add_space(4.0);
                }
            }
                });
            });

            if let Some(&(last_y, _)) = branch_ys.last() {
                let rail_stroke = Stroke::new(
                    1.2,
                    color_with_alpha(tokens.border_subtle, if tokens.is_dark { 220 } else { 200 }),
                );
                let mut shapes = Vec::with_capacity(branch_ys.len() + 1);
                shapes.push(Shape::line_segment(
                    [
                        egui::Pos2::new(rail_x, rail_top_y + 2.0),
                        egui::Pos2::new(rail_x, last_y),
                    ],
                    rail_stroke,
                ));
                for (by, left_x) in branch_ys {
                    shapes.push(Shape::line_segment(
                        [
                            egui::Pos2::new(rail_x, by),
                            egui::Pos2::new((left_x - 2.0).max(rail_x + 2.0), by),
                        ],
                        rail_stroke,
                    ));
                }
                ui.painter().set(rail_slot, Shape::Vec(shapes));
            }

            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let next_num = latest.effective_pass_number().saturating_add(1);
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("+ Pass {next_num}"),
                            ButtonTone::Ghost,
                        )
                        .font_size(10.5)
                        .text_color(tokens.accent_primary)
                        .corner_radius(6)
                        .padding(egui::vec2(7.0, 2.5))
                        .accessible_label(format!(
                            "Start Pass {next_num} for {title_text}"
                        )),
                    )
                    .on_hover_text(
                        "Finish current pass and start the next pass carrying over all requirements",
                    )
                    .clicked()
                {
                    actions.start_next_pass = Some(latest.id);
                }
            });
        });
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

fn paint_clock_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    color: Color32,
    stroke_width: f32,
) {
    painter.circle_stroke(center, radius, Stroke::new(stroke_width, color));
    let hand_stroke = Stroke::new((stroke_width * 0.9).max(1.0), color);
    // Minute hand up to 12 o'clock, hour hand angled down-right toward 4 o'clock.
    painter.line_segment(
        [center, center + egui::vec2(0.0, -radius * 0.56)],
        hand_stroke,
    );
    painter.line_segment(
        [center, center + egui::vec2(radius * 0.42, radius * 0.22)],
        hand_stroke,
    );
}

fn render_snooze_badge(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    until: Timestamp,
    now: Timestamp,
    now_zoned: &ZonedDateTime,
) {
    let label = snooze_wake_label(until, now);
    let accent = tokens.accent_amber;
    let response = Frame::new()
        .fill(color_with_alpha(
            accent,
            if tokens.is_dark { 34 } else { 22 },
        ))
        .stroke(Stroke::new(
            0.8,
            color_with_alpha(accent, if tokens.is_dark { 135 } else { 105 }),
        ))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(5, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(9.0, 9.0), Sense::hover());
                paint_clock_icon(ui.painter(), icon_rect.center(), 3.6, accent, 1.1);
                ui.add(
                    egui::Label::new(
                        RichText::new(label)
                            .size(9.5)
                            .strong()
                            .color(accent),
                    )
                    .selectable(false),
                );
            });
        })
        .response;
    response.on_hover_text(format_snoozed_until_phrase(until, now_zoned));
}

fn render_snoozed_section_header(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut LeftRailState,
    count: usize,
) {
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
        paint_clock_icon(ui.painter(), icon_rect.center(), 5.0, tokens.text_muted, 1.2);
        let resp = ui.add(
            StyledButton::new(tokens, format!("Snoozed ({count})"), ButtonTone::Ghost)
                .disclosure_chevron(state.snoozed_section_expanded)
                .font_size(11.0)
                .strong()
                .text_color(tokens.text_muted)
                .corner_radius(6)
                .padding(egui::vec2(6.0, 3.0))
                .accessible_label(format!("Snoozed missions ({count})")),
        );
        ui.ctx().accesskit_node_builder(resp.id, |builder| {
            builder.set_expanded(state.snoozed_section_expanded);
        });
        if resp.clicked() {
            state.snoozed_section_expanded = !state.snoozed_section_expanded;
        }
    });
    ui.add_space(4.0);
}

fn render_snooze_trigger(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut LeftRailState,
    mission_id: Uuid,
    title_text: &str,
    is_snoozed: bool,
    snoozed_until: Option<Timestamp>,
) -> (egui::Response, egui::Id, bool) {
    let trigger_id = egui::Id::unique(("snooze_menu_btn", mission_id));
    let is_open = state.open_snooze_menu_mission_id == Some(mission_id);
    let resp = snooze_menu_trigger(
        ui,
        tokens,
        trigger_id,
        title_text,
        is_open,
        is_snoozed,
        snoozed_until,
    );
    let mut interacted = false;

    if resp.clicked() {
        interacted = true;
        let pointer_clicked = resp.clicked_by(egui::PointerButton::Primary)
            && ui.input(|i| {
                i.pointer.primary_clicked()
                    || i.pointer.any_released()
                    || i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::PointerButton { .. }))
            });
        if is_open {
            state.close_snooze_menu();
            if !pointer_clicked {
                set_keyboard_focus_visible(ui.ctx(), true);
                restore_focus_id(ui.ctx(), trigger_id);
            }
        } else {
            state.close_menu();
            state.cancel_rename();
            let initial_focus = if pointer_clicked {
                None
            } else {
                Some(SnoozeMenuInitialFocus::First)
            };
            state.open_snooze_menu(mission_id, trigger_id, initial_focus);
            if !pointer_clicked {
                set_keyboard_focus_visible(ui.ctx(), true);
            }
        }
    } else if !is_open && resp.has_focus() {
        let (arrow_down, arrow_up) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(Modifiers::NONE, egui::Key::ArrowUp),
            )
        });
        if arrow_down || arrow_up {
            interacted = true;
            state.close_menu();
            state.cancel_rename();
            // Presets are resolved once inside `open_snooze_menu`; `Last` parks
            // focus on the final entry (the custom-snooze row).
            let initial_focus = Some(if arrow_down {
                SnoozeMenuInitialFocus::First
            } else {
                SnoozeMenuInitialFocus::Last
            });
            state.open_snooze_menu(mission_id, trigger_id, initial_focus);
            set_keyboard_focus_visible(ui.ctx(), true);
        }
    }

    (resp, trigger_id, interacted)
}

fn snooze_menu_trigger(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: egui::Id,
    title_text: &str,
    is_open: bool,
    is_snoozed: bool,
    snoozed_until: Option<Timestamp>,
) -> egui::Response {
    let desired = ui.available_size();
    let (_, rect) = ui.allocate_space(desired);
    let resp = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    let acc_label = format!("Snooze mission: {title_text}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &acc_label));
    ui.ctx().accesskit_node_builder(resp.id, |builder| {
        builder.set_expanded(is_open);
        builder.set_has_popup(egui::accesskit::HasPopup::Menu);
    });

    let accent = if is_snoozed {
        tokens.accent_amber
    } else {
        tokens.accent_primary
    };
    let radius = CornerRadius::same(5);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), id.with("hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), id.with("press"), pressed, 0.075);
    let open_t = anim_bool(ui.ctx(), id.with("open"), is_open, DURATION_FAST);

    let bg_alpha = ((if tokens.is_dark { 38.0 } else { 24.0 })
        * open_t.max(hover_t * 0.7).max(press_t))
    .round() as u8;
    let fill = if bg_alpha > 0 {
        color_with_alpha(accent, bg_alpha)
    } else {
        Color32::TRANSPARENT
    };
    let stroke_t = open_t.max(press_t).max(hover_t * 0.65);
    let stroke = if stroke_t > 0.02 {
        Stroke::new(
            1.0,
            color_with_alpha(
                accent,
                ((if tokens.is_dark { 170.0 } else { 135.0 }) * stroke_t).round() as u8,
            ),
        )
    } else {
        Stroke::NONE
    };

    let rest_color = if is_snoozed {
        tokens.accent_amber
    } else {
        tokens.text_muted
    };
    let active = open_t.max(hover_t).max(press_t);
    let icon_color = blend_color(rest_color, tokens.text_primary, active);

    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);
        let center = rect.center() + egui::vec2(0.0, press_t * 0.8);
        let icon_radius = (rect.width().min(rect.height()) * 0.5 - 3.0).max(4.0);
        paint_clock_icon(ui.painter(), center, icon_radius, icon_color, 1.4);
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

    let hover_text = if is_snoozed {
        let phrase = snoozed_until
            .map(|until| format_snoozed_until_phrase(until, &ZonedDateTime::now()))
            .unwrap_or_else(|| "Snoozed".to_string());
        format!("{phrase} — click to change or wake")
    } else {
        "Snooze mission".to_string()
    };
    resp.on_hover_text(hover_text)
}

#[allow(clippy::too_many_arguments)]
fn render_snooze_menu_popup(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    missions: &[Mission],
    state: &mut LeftRailState,
    actions: &mut LeftRailActions,
    mission_id: Uuid,
    menu_title: &str,
    trigger_rect: egui::Rect,
    trigger_id: egui::Id,
) {
    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape));
    if esc_pressed {
        state.close_snooze_menu();
        set_keyboard_focus_visible(ctx, true);
        restore_focus_id(ctx, trigger_id);
        return;
    }

    let now = Timestamp::now();
    let is_snoozed = missions
        .iter()
        .find(|m| m.id == mission_id)
        .is_some_and(|m| m.is_snoozed_at(now));
    let presets = state.snooze_menu_presets.clone();

    let menu_w = 216.0;
    let item_count = presets.len() + 1 + usize::from(is_snoozed);
    let separator_count = if is_snoozed { 2 } else { 1 };
    let estimated_menu_h =
        (item_count as f32 * 31.0) + (separator_count as f32 * 7.0) + 10.0;
    let content_rect = ctx.content_rect();
    let x = (trigger_rect.right() - menu_w)
        .clamp(8.0, (content_rect.right() - menu_w - 8.0).max(8.0));
    let y = if trigger_rect.bottom() + 4.0 + estimated_menu_h <= content_rect.bottom() - 8.0 {
        trigger_rect.bottom() + 4.0
    } else {
        (trigger_rect.top() - estimated_menu_h - 4.0).max(8.0)
    };

    let open_t = entrance_progress(
        ctx,
        egui::Id::unique((
            "snooze_menu_enter",
            state.snooze_menu_open_generation,
        )),
        DURATION_FAST,
    );
    let y_slide = (1.0 - open_t) * 5.0;
    let shadow_alpha = ((if tokens.is_dark { 130.0 } else { 45.0 }) * open_t).round() as u8;

    let menu_area_id = egui::Id::unique(("snooze_menu_popup", mission_id));
    let wake_item_id = egui::Id::unique(("snooze_menu_wake", mission_id));
    let custom_item_id = egui::Id::unique(("snooze_menu_custom", mission_id));

    let mut item_ids: Vec<egui::Id> = Vec::with_capacity(item_count);
    if is_snoozed {
        item_ids.push(wake_item_id);
    }
    item_ids.extend(
        presets
            .iter()
            .map(|preset| snooze_preset_item_id(mission_id, &preset.id)),
    );
    item_ids.push(custom_item_id);

    let mut wake_clicked = false;
    let mut custom_clicked = false;
    let mut preset_clicked: Option<SnoozePreset> = None;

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
                        tokens.accent_amber,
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

                    if is_snoozed
                        && snooze_menu_row(
                            ui,
                            tokens,
                            wake_item_id,
                            "Wake now",
                            None,
                            tokens.accent_mint,
                        )
                        .clicked()
                    {
                        wake_clicked = true;
                    }
                    if is_snoozed {
                        snooze_menu_separator(ui, tokens);
                    }

                    for preset in &presets {
                        let when = if is_indefinite_snooze(preset.snoozed_until) {
                            "∞"
                        } else {
                            preset.when_label.as_str()
                        };
                        if snooze_menu_row(
                            ui,
                            tokens,
                            snooze_preset_item_id(mission_id, &preset.id),
                            &preset.label,
                            Some(when),
                            tokens.accent_primary,
                        )
                        .clicked()
                        {
                            preset_clicked = Some(preset.clone());
                        }
                    }

                    snooze_menu_separator(ui, tokens);

                    if snooze_menu_row(
                        ui,
                        tokens,
                        custom_item_id,
                        "Custom…",
                        None,
                        tokens.accent_sky,
                    )
                    .clicked()
                    {
                        custom_clicked = true;
                    }
                });
        });

    ctx.accesskit_node_builder(menu_area_id, |builder| {
        builder.set_role(egui::accesskit::Role::Menu);
        builder.set_label(format!("Snooze menu: {menu_title}"));
    });

    if wake_clicked {
        state.close_snooze_menu();
        actions.unsnooze_mission = Some(mission_id);
        return;
    }
    if let Some(preset) = preset_clicked {
        state.close_snooze_menu();
        match pick_snooze_preset(&preset, Timestamp::now()) {
            Some(when) => actions.snooze_mission = Some((mission_id, when)),
            None => actions.snooze_preset_expired = true,
        }
        return;
    }
    if custom_clicked {
        state.close_snooze_menu();
        actions.request_custom_snooze = Some(CustomSnoozeRequest {
            mission_id,
            mission_title: menu_title.to_string(),
            restore_focus: Some(trigger_id),
        });
        return;
    }

    if let Some(initial_focus) = state.snooze_menu_initial_focus.take() {
        let target = match initial_focus {
            SnoozeMenuInitialFocus::First => item_ids[0],
            SnoozeMenuInitialFocus::Last => item_ids[item_ids.len() - 1],
        };
        ctx.memory_mut(|m| {
            m.request_focus(target);
            m.move_focus(egui::FocusDirection::None);
        });
    } else {
        if state.snooze_menu_opened_this_frame {
            state.snooze_menu_opened_this_frame = false;
            return;
        }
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
            state.close_snooze_menu();
            return;
        }
        let target = if arrow_down {
            Some(cur_idx.map_or(0, |idx| (idx + 1) % item_ids.len()))
        } else if arrow_up {
            Some(cur_idx.map_or(item_ids.len() - 1, |idx| {
                (idx + item_ids.len() - 1) % item_ids.len()
            }))
        } else if home {
            Some(0)
        } else if end {
            Some(item_ids.len() - 1)
        } else {
            None
        };
        if let Some(target) = target {
            set_keyboard_focus_visible(ctx, true);
            ctx.memory_mut(|m| {
                m.request_focus(item_ids[target]);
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
            let on_trigger = trigger_rect.contains(pos);
            !area_resp.response.rect.contains(pos) && !on_trigger
        });
        if clicked_outside {
            state.close_snooze_menu();
            return;
        }
    }

    state.snooze_menu_opened_this_frame = false;
}

fn snooze_preset_item_id(mission_id: Uuid, preset_id: &str) -> egui::Id {
    egui::Id::unique(("snooze_menu_preset", mission_id, preset_id))
}

fn snooze_menu_separator(ui: &mut Ui, tokens: &ThemeTokens) {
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
}

fn snooze_menu_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: egui::Id,
    label: &str,
    right_text: Option<&str>,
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
        let dot_col = blend_color(tokens.text_muted, accent, active_t.max(0.55));
        ui.painter().circle_filled(dot_pos, 2.4, dot_col);

        let text_col = blend_color(tokens.text_secondary, tokens.text_primary, active_t.max(0.45));
        let font_id = egui::FontId::new(12.0, super::theme::semibold_family());
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font_id, text_col);
        let text_pos = egui::Pos2::new(
            rect.left() + 21.0,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, text_col);

        if let Some(right_text) = right_text
            && !right_text.is_empty()
        {
            let right_col = tokens.text_muted;
            let right_galley = ui.painter().layout_no_wrap(
                right_text.to_string(),
                egui::FontId::new(11.0, super::theme::semibold_family()),
                right_col,
            );
            let right_pos = egui::Pos2::new(
                rect.right() - 8.0 - right_galley.size().x,
                rect.center().y - right_galley.size().y * 0.5,
            );
            ui.painter().galley(right_pos, right_galley, right_col);
        }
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

    let menu_w = 132.0;
    let estimated_menu_h = 176.0;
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
    let new_pass_item_id = egui::Id::unique(("pr_actions_menu_new_pass", mission_id));
    let edit_item_id = egui::Id::unique(("pr_actions_menu_edit_name", mission_id));
    let dup_item_id = egui::Id::unique(("pr_actions_menu_duplicate", mission_id));
    let del_item_id = egui::Id::unique(("pr_actions_menu_delete", mission_id));
    let item_ids: [egui::Id; PR_ACTIONS_MENU_ITEM_COUNT] = [
        toggle_done_item_id,
        new_pass_item_id,
        edit_item_id,
        dup_item_id,
        del_item_id,
    ];

    let mut toggle_done_origin: Option<egui::Pos2> = None;
    let mut new_pass_clicked = false;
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
                        new_pass_item_id,
                        "New Pass",
                        tokens.accent_primary,
                    )
                    .clicked()
                    {
                        new_pass_clicked = true;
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

    if new_pass_clicked {
        state.close_menu();
        actions.start_next_pass = Some(mission_id);
        return;
    }

    if edit_clicked {
        state.close_menu();
        if let Some(m) = missions.iter().find(|m| m.id == mission_id) {
            state.expand_series(m.group_key());
            let groups = build_sidebar_groups(missions);
            let group_matches = groups
                .iter()
                .find(|g| g.group_key == m.group_key())
                .is_some_and(|g| g.matches_filter(*filter));
            if !group_matches {
                let all_done = groups
                    .iter()
                    .find(|g| g.group_key == m.group_key())
                    .is_some_and(SidebarGroup::all_done);
                *filter = if all_done {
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
