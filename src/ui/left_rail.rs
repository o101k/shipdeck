use std::collections::{HashMap, HashSet};

use egui::{
    Color32, CornerRadius, Frame, Margin, Modifiers, Order, Panel, RichText, ScrollArea, Sense,
    Shadow, Shape, Stroke, StrokeKind, Ui,
};
use jiff::{Timestamp, ZonedDateTime};
use uuid::Uuid;

use crate::model::{
    AgentReport, Mission, MissionStatus, Playbook, RepoProfile, ReportVerdict,
    is_mission_group_done,
};
use crate::snooze::{
    SnoozePreset, format_snoozed_until_phrase, is_indefinite_snooze, pick_snooze_preset,
    resolve_snooze_presets, snooze_wake_label,
};

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::motion::{
    DURATION_FAST, DURATION_MICRO, DURATION_SLOW, anim_bool, anim_rect, click_pulse,
    entrance_progress, paint_click_ring, paint_left_accent_bar, transition_progress,
    with_slide_fade,
};
use super::snooze_modal::CustomSnoozeRequest;
use super::sortable_list::SortableList;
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
const PASS_ACTIONS_MENU_ITEM_COUNT: usize = 2;

struct SidebarGroup<'a> {
    group_key: Uuid,
    passes: Vec<&'a Mission>,
}

impl<'a> SidebarGroup<'a> {
    fn has_active(&self) -> bool {
        !self.is_done()
    }

    fn is_done(&self) -> bool {
        is_mission_group_done(self.passes.iter().copied())
    }

    fn matches_filter(&self, filter: SidebarFilter) -> bool {
        match filter {
            SidebarFilter::Active => self.has_active(),
            SidebarFilter::Done => self.is_done(),
            SidebarFilter::All => true,
        }
    }

    /// True when the mission is active and currently snoozed.
    fn is_snoozed_at(&self, now: Timestamp) -> bool {
        if self.is_done() {
            return false;
        }
        let mut any_open_pass = false;
        let mut all_open_snoozed = true;
        let mut any_pass_snoozed = false;
        for pass in &self.passes {
            let snoozed = pass.snoozed_until.is_some_and(|until| until > now);
            if snoozed {
                any_pass_snoozed = true;
            }
            if pass.status != MissionStatus::Done {
                any_open_pass = true;
                if !snoozed {
                    all_open_snoozed = false;
                }
            }
        }
        if any_open_pass {
            all_open_snoozed
        } else {
            any_pass_snoozed
        }
    }

    /// True when the group is active and not snoozed.
    fn is_unsnoozed_active_at(&self, now: Timestamp) -> bool {
        self.has_active() && !self.is_snoozed_at(now)
    }

    /// Earliest wake time among currently snoozed passes in this active group.
    fn earliest_snooze_until(&self, now: Timestamp) -> Option<Timestamp> {
        if self.is_done() {
            return None;
        }
        self.passes
            .iter()
            .filter_map(|m| m.snoozed_until)
            .filter(|until| *until > now)
            .min()
    }

    fn latest_pass(&self) -> &'a Mission {
        self.passes.last().expect("SidebarGroup is non-empty")
    }

    fn unread_pass(&self) -> Option<&'a Mission> {
        self.passes
            .iter()
            .rev()
            .copied()
            .find(|m| m.has_unread_reports && !m.reports.is_empty())
    }

    fn latest_report(&self) -> Option<(&'a AgentReport, usize)> {
        self.unread_pass()
            .into_iter()
            .chain(self.passes.iter().rev().copied())
            .find_map(|p| p.latest_report().map(|r| (r, p.reports.len())))
    }

    fn has_reports(&self) -> bool {
        self.passes.iter().any(|pass| !pass.reports.is_empty())
    }

    fn has_unread_reports(&self) -> bool {
        self.passes.iter().any(|pass| pass.has_unread_reports)
    }

    fn resolved_repo_name<'r>(&'r self, repos: &'r [RepoProfile]) -> Option<&'r str> {
        let latest = self.latest_pass();
        let attached_repo_name = latest.attached_repo_display_name();
        if latest.is_fast_mode() {
            latest
                .inline_repo
                .as_ref()
                .map(|r| r.name.trim())
                .filter(|s| !s.is_empty())
                .or(attached_repo_name)
        } else {
            latest
                .repo_id
                .and_then(|id| repos.iter().find(|r| r.id == id))
                .map(|r| r.name.trim())
                .filter(|s| !s.is_empty())
                .or(attached_repo_name)
        }
    }

    fn matches_repo_filter(&self, repo_filter: Option<&str>, repos: &[RepoProfile]) -> bool {
        let Some(target) = repo_filter.map(str::trim).filter(|s| !s.is_empty()) else {
            return true;
        };
        self.resolved_repo_name(repos)
            .is_some_and(|name| name.eq_ignore_ascii_case(target))
    }

    fn matches_triage_filters(
        &self,
        reported_only: bool,
        repo_filter: Option<&str>,
        repos: &[RepoProfile],
    ) -> bool {
        if reported_only && !self.has_reports() {
            return false;
        }
        self.matches_repo_filter(repo_filter, repos)
    }
}

fn build_sidebar_groups(missions: &[Mission]) -> Vec<SidebarGroup<'_>> {
    let mut groups: Vec<SidebarGroup<'_>> = Vec::new();
    let mut group_indices: HashMap<Uuid, usize> = HashMap::with_capacity(missions.len());
    for m in missions {
        let key = m.group_key();
        if let Some(&index) = group_indices.get(&key) {
            groups[index].passes.push(m);
        } else {
            group_indices.insert(key, groups.len());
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

fn collect_distinct_repos(
    groups: &[SidebarGroup<'_>],
    repos: &[RepoProfile],
) -> Vec<(String, usize)> {
    let mut index_by_lower: HashMap<String, usize> = HashMap::new();
    let mut distinct: Vec<(String, usize)> = Vec::new();
    for group in groups {
        let Some(name) = group.resolved_repo_name(repos) else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        if let Some(&idx) = index_by_lower.get(&key) {
            distinct[idx].1 += 1;
        } else {
            index_by_lower.insert(key, distinct.len());
            distinct.push((name.to_string(), 1));
        }
    }
    distinct.sort_by(|(a, _), (b, _)| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    distinct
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarMenuScope {
    /// Single mission card (or legacy helper).
    #[default]
    Mission,
    /// Whole multi-pass mission series (actions apply to the entire mission).
    MissionSeries { group_key: Uuid },
    /// Individual pass sub-row inside a multi-pass series.
    Pass,
}

#[derive(Default)]
pub struct LeftRailState {
    card_heights: HashMap<Uuid, f32>,
    pub renaming_mission_id: Option<Uuid>,
    pub rename_buf: String,
    rename_just_started: bool,
    pub open_menu_mission_id: Option<Uuid>,
    pub open_menu_scope: SidebarMenuScope,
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
    pub reported_only: bool,
    pub repo_filter: Option<String>,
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

    pub fn is_single_menu_open(&self, mission_id: Uuid) -> bool {
        self.open_menu_mission_id == Some(mission_id)
            && self.open_menu_scope == SidebarMenuScope::Mission
    }

    pub fn is_series_menu_open(&self, group_key: Uuid) -> bool {
        self.open_menu_mission_id.is_some()
            && self.open_menu_scope == SidebarMenuScope::MissionSeries { group_key }
    }

    pub fn is_pass_menu_open(&self, pass_id: Uuid) -> bool {
        self.open_menu_mission_id == Some(pass_id)
            && self.open_menu_scope == SidebarMenuScope::Pass
    }

    pub fn open_menu(
        &mut self,
        mission_id: Uuid,
        trigger_id: egui::Id,
        initial_focus_index: Option<usize>,
    ) {
        self.open_menu_with_scope(
            mission_id,
            SidebarMenuScope::Mission,
            trigger_id,
            initial_focus_index,
        );
    }

    pub fn open_menu_with_scope(
        &mut self,
        mission_id: Uuid,
        scope: SidebarMenuScope,
        trigger_id: egui::Id,
        initial_focus_index: Option<usize>,
    ) {
        self.open_menu_mission_id = Some(mission_id);
        self.open_menu_scope = scope;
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
        self.open_menu_at_cursor_with_scope(
            mission_id,
            SidebarMenuScope::Mission,
            restore_id,
            cursor_pos,
        );
    }

    pub fn open_menu_at_cursor_with_scope(
        &mut self,
        mission_id: Uuid,
        scope: SidebarMenuScope,
        restore_id: egui::Id,
        cursor_pos: egui::Pos2,
    ) {
        self.open_menu_mission_id = Some(mission_id);
        self.open_menu_scope = scope;
        self.menu_open_generation = self.menu_open_generation.wrapping_add(1);
        self.menu_focus_index = None;
        self.menu_opened_this_frame = true;
        self.menu_trigger_id = Some(restore_id);
        self.menu_cursor_pos = Some(cursor_pos);
    }

    pub fn close_menu(&mut self) -> Option<egui::Id> {
        self.open_menu_mission_id = None;
        self.open_menu_scope = SidebarMenuScope::Mission;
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
    pub split_mission: Option<Uuid>,
    pub select_mission: Option<Uuid>,
    pub toggle_mission_done: Option<(Uuid, egui::Pos2)>,
    pub toggle_series_done: Option<(Uuid, egui::Pos2)>,
    pub start_next_pass: Option<Uuid>,
    pub rename_mission: Option<(Uuid, String)>,
    pub reorder_mission_group: Option<(Uuid, Uuid, bool)>,
    pub duplicate_mission: Option<Uuid>,
    pub request_delete: Option<DeleteRequest>,
    pub snooze_mission: Option<(Uuid, Timestamp)>,
    pub unsnooze_mission: Option<Uuid>,
    pub request_custom_snooze: Option<CustomSnoozeRequest>,
    /// Set when a fixed-time preset lapsed while the menu stayed open.
    pub snooze_preset_expired: bool,
    pub open_repos: bool,
    pub open_playbooks: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_left_rail<'a>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    missions: &[Mission],
    repos: &[RepoProfile],
    playbooks: &[Playbook],
    selected_mission_id: Option<Uuid>,
    filter: &mut SidebarFilter,
    state: &mut LeftRailState,
    deletions: impl Iterator<Item = &'a str>,
    in_repos_view: bool,
    in_playbooks_view: bool,
) -> LeftRailActions {
    let mut actions = LeftRailActions {
        new_pr_review: false,
        split_mission: None,
        select_mission: None,
        toggle_mission_done: None,
        toggle_series_done: None,
        start_next_pass: None,
        rename_mission: None,
        reorder_mission_group: None,
        duplicate_mission: None,
        request_delete: None,
        snooze_mission: None,
        unsnooze_mission: None,
        request_custom_snooze: None,
        snooze_preset_expired: false,
        open_repos: false,
        open_playbooks: false,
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
    let mut active_menu_anchor: Option<(Uuid, SidebarMenuScope, String, egui::Rect, egui::Id)> =
        None;
    let mut active_snooze_anchor: Option<(Uuid, String, egui::Rect, egui::Id)> = None;

    let panel_resp = Panel::left("missions_left_rail")
        .resizable(true)
        .min_size(220.0)
        .max_size(420.0)
        .default_size(250.0)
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
                    StyledButton::new(tokens, "+ New Task", ButtonTone::Primary)
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(ui.available_width(), 36.0)),
                )
                .on_hover_text(format!("New Task ({})", shortcut_label("N")));
            claim_focus_slot(ui, &new_pr_resp, FOCUS_SLOT_NEW_PR_BTN);
            if new_pr_resp.clicked() {
                actions.new_pr_review = true;
            }

            ui.add_space(12.0);

            // 2. Tasks header + compact filter chips (Active, Done, All)
            ui.label(
                RichText::new("Tasks")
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
            let done_count = all_groups.iter().filter(|g| g.is_done()).count();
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
                        .padding(egui::vec2(6.0, 3.0)),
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

            let distinct_repos = collect_distinct_repos(&all_groups, repos);
            if let Some(selected_repo) = state.repo_filter.as_deref()
                && !distinct_repos
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case(selected_repo))
            {
                state.repo_filter = None;
            }

            let mut reported_count = 0usize;
            let mut unread_count = 0usize;
            for group in &all_groups {
                if !group.matches_filter(*filter)
                    || !group.matches_repo_filter(state.repo_filter.as_deref(), repos)
                {
                    continue;
                }
                if group.has_reports() {
                    reported_count += 1;
                }
                if group.has_unread_reports() {
                    unread_count += 1;
                }
            }

            let show_reported_pill = reported_count > 0 || state.reported_only;
            let show_repo_selector = distinct_repos.len() >= 2 || state.repo_filter.is_some();
            if show_reported_pill || show_repo_selector {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                    if show_reported_pill
                        && reported_filter_pill(
                            ui,
                            tokens,
                            reported_count,
                            unread_count,
                            state.reported_only,
                        )
                        .clicked()
                    {
                        state.reported_only = !state.reported_only;
                    }

                    if show_repo_selector {
                        let repo_menu_id = ui.make_persistent_id("left_rail_repo_filter_menu");
                        let repo_popup_id = repo_menu_id.with("popup");
                        let repo_menu_open = egui::Popup::is_id_open(ui.ctx(), repo_popup_id);
                        let active_repo = state.repo_filter.as_deref();
                        let trigger_label = active_repo
                            .map(|name| truncate_filter_label(name, 14))
                            .unwrap_or_else(|| "All repos".to_string());
                        let full_repo_label = active_repo.unwrap_or("All repos");
                        let repo_btn_resp = ui
                            .add(
                                StyledButton::new(tokens, trigger_label, ButtonTone::Secondary)
                                    .id(repo_menu_id)
                                    .font_size(10.5)
                                    .strong()
                                    .selected(active_repo.is_some() || repo_menu_open)
                                    .selected_accent(tokens.accent_primary)
                                    .disclosure_chevron(repo_menu_open)
                                    .icon_size(10.0)
                                    .icon_gap(4.0)
                                    .corner_radius(12)
                                    .padding(egui::vec2(7.0, 2.5))
                                    .accessible_label(format!(
                                        "Filter by repo: {full_repo_label}"
                                    )),
                            )
                            .on_hover_text(if let Some(name) = active_repo {
                                format!("Filtering by repo: {name} — click to change")
                            } else {
                                "Filter tasks by repository".to_string()
                            });

                        egui::Popup::menu(&repo_btn_resp)
                            .id(repo_popup_id)
                            .show(|ui| {
                                ui.set_min_width(156.0);
                                ui.set_max_width(220.0);
                                ui.spacing_mut().item_spacing.y = 2.0;

                                if repo_filter_menu_row(
                                    ui,
                                    tokens,
                                    "All repos",
                                    all_groups.len(),
                                    state.repo_filter.is_none(),
                                )
                                .clicked()
                                {
                                    state.repo_filter = None;
                                    ui.close();
                                }

                                if !distinct_repos.is_empty() {
                                    snooze_menu_separator(ui, tokens);
                                }

                                for (repo_name, group_count) in &distinct_repos {
                                    let is_selected = state
                                        .repo_filter
                                        .as_deref()
                                        .is_some_and(|sel| sel.eq_ignore_ascii_case(repo_name));
                                    if repo_filter_menu_row(
                                        ui,
                                        tokens,
                                        repo_name,
                                        *group_count,
                                        is_selected,
                                    )
                                    .clicked()
                                    {
                                        state.repo_filter = Some(repo_name.clone());
                                        ui.close();
                                    }
                                }
                            });
                    }
                });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            for label in deletions {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(13.0).color(tokens.accent_amber));
                    let text = RichText::new(format!("Deleting worktree {label}…"))
                        .size(12.0)
                        .color(tokens.text_primary);
                    ui.add(egui::Label::new(text).truncate().selectable(false))
                        .on_hover_text(format!("Deleting worktree {label}"));
                });
            }

            // Reserve space at bottom for the 2 pinned navigation buttons
            let footer_reserve = 94.0;
            let list_height = (ui.available_height() - footer_reserve).max(120.0);

            let filter_key = sidebar_filter_transition_key(
                *filter,
                state.reported_only,
                state.repo_filter.as_deref(),
            );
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
                    searchable_scroll_area(
                        ScrollArea::vertical()
                            .id_salt("left_rail_prs_scroll")
                            .auto_shrink([false, false]),
                        ui,
                        "left_rail_prs_scroll",
                        FindAxis::Vertical,
                        |ui| {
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
                                .filter(|g| {
                                    g.matches_triage_filters(
                                        state.reported_only,
                                        state.repo_filter.as_deref(),
                                        repos,
                                    )
                                })
                                .collect();

                            let snoozed_groups: Vec<&SidebarGroup<'_>> =
                                if *filter == SidebarFilter::Active {
                                    all_groups
                                        .iter()
                                        .filter(|g| g.is_snoozed_at(now))
                                        .filter(|g| {
                                            g.matches_triage_filters(
                                                state.reported_only,
                                                state.repo_filter.as_deref(),
                                                repos,
                                            )
                                        })
                                        .collect()
                                } else {
                                    Vec::new()
                                };

                            let showing_pr_view = !in_repos_view && !in_playbooks_view;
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
                                    sel_mission.display_label(playbooks, "New Task");
                                let sel_group = all_groups
                                    .iter()
                                    .find(|g| g.group_key == sel_mission.group_key());
                                let is_open_done = sel_group.map_or_else(
                                    || is_mission_group_done(std::iter::once(sel_mission)),
                                    SidebarGroup::is_done,
                                );
                                let is_open_snoozed = sel_group.map_or_else(
                                    || sel_mission.is_snoozed_at(now),
                                    |g| g.is_snoozed_at(now),
                                );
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
                                chip_row(&mut prepared.content_ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("Currently open ({open_group})"))
                                                .size(10.0)
                                                .strong()
                                                .color(tokens.text_muted),
                                        )
                                        .selectable(false),
                                    );
                                    if let Some(report) = sel_mission.latest_report() {
                                        render_report_verdict_badge(
                                            ui,
                                            tokens,
                                            report,
                                            sel_mission.reports.len(),
                                            sel_mission.has_unread_reports,
                                        );
                                    }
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
                                    format!("Current task (hidden by filter): {title_text}");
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
                                    if let Some(group) = sel_group {
                                        if state.reported_only && !group.has_reports() {
                                            state.reported_only = false;
                                        }
                                        if !group.matches_repo_filter(
                                            state.repo_filter.as_deref(),
                                            repos,
                                        ) {
                                            state.repo_filter = None;
                                        }
                                    } else {
                                        state.reported_only = false;
                                        state.repo_filter = None;
                                    }
                                    let group_done = sel_group
                                        .map_or(is_open_done, SidebarGroup::is_done);
                                    if is_open_snoozed {
                                        *filter = SidebarFilter::Active;
                                        state.snoozed_section_expanded = true;
                                    } else {
                                        *filter = if group_done {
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
                                        state.open_menu_scope,
                                        title_text.clone(),
                                        egui::Rect::NOTHING,
                                        pin_resp.id,
                                    ));
                                }
                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(6.0);
                            }

                            let has_triage_filters =
                                state.reported_only || state.repo_filter.is_some();
                            let snoozed_count = snoozed_groups.len();
                            if filtered_groups.is_empty() {
                                let show_shelf =
                                    *filter == SidebarFilter::Active && snoozed_count > 0;
                                if show_shelf {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(if has_triage_filters {
                                            "No matching active tasks"
                                        } else {
                                            "No active tasks"
                                        })
                                        .size(11.5)
                                        .color(tokens.text_muted),
                                    );
                                    if has_triage_filters {
                                        ui.add_space(6.0);
                                        if ui
                                            .add(
                                                StyledButton::new(
                                                    tokens,
                                                    "Clear filters",
                                                    ButtonTone::Secondary,
                                                )
                                                .font_size(11.0)
                                                .corner_radius(7)
                                                .padding(egui::vec2(8.0, 3.0)),
                                            )
                                            .clicked()
                                        {
                                            state.reported_only = false;
                                            state.repo_filter = None;
                                        }
                                    }
                                } else {
                                    let empty_msg = if has_triage_filters {
                                        match (state.reported_only, state.repo_filter.as_deref()) {
                                            (true, Some(repo)) => {
                                                format!("No reported tasks in {repo}")
                                            }
                                            (true, None) => {
                                                "No reported tasks match this filter".to_string()
                                            }
                                            (false, Some(repo)) => {
                                                format!("No tasks in {repo}")
                                            }
                                            (false, None) => "No matching tasks".to_string(),
                                        }
                                    } else {
                                        match filter {
                                            SidebarFilter::Active => "No active tasks".to_string(),
                                            SidebarFilter::Done => "No done tasks".to_string(),
                                            SidebarFilter::All => "No tasks".to_string(),
                                        }
                                    };
                                    ui.add_space(20.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new(empty_msg)
                                                .size(12.0)
                                                .color(tokens.text_muted),
                                        );
                                        if has_triage_filters {
                                            ui.add_space(8.0);
                                            if ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        "Clear filters",
                                                        ButtonTone::Secondary,
                                                    )
                                                    .font_size(11.0)
                                                    .corner_radius(7)
                                                    .padding(egui::vec2(10.0, 4.0)),
                                                )
                                                .clicked()
                                            {
                                                state.reported_only = false;
                                                state.repo_filter = None;
                                            }
                                        }
                                    });
                                    return;
                                }
                            }

                            let mut sections: Vec<(bool, &[&SidebarGroup<'_>], (&str, u64))> =
                                Vec::new();
                            if !filtered_groups.is_empty() {
                                sections.push((
                                    false,
                                    &filtered_groups,
                                    ("left_rail_missions", filter_key),
                                ));
                            }
                            if *filter == SidebarFilter::Active && snoozed_count > 0 {
                                sections.push((
                                    true,
                                    if state.snoozed_section_expanded {
                                        &snoozed_groups
                                    } else {
                                        &[]
                                    },
                                    ("left_rail_snoozed_missions", 0),
                                ));
                            }

                            if state.card_heights.len() > all_groups.len() {
                                let live: HashSet<_> = all_groups.iter().map(|g| g.group_key).collect();
                                state.card_heights.retain(|id, _| live.contains(id));
                            }
                            let mut card_idx = 0usize;
                            for (show_snoozed_header, section_groups, list_salt) in sections {
                                if show_snoozed_header {
                                    render_snoozed_section_header(
                                        ui,
                                        tokens,
                                        state,
                                        snoozed_count,
                                    );
                                }
                                if section_groups.is_empty() {
                                    continue;
                                }
                                let mut sortable =
                                    SortableList::begin(ui, list_salt, section_groups.len());
                                if sortable.is_dragging() {
                                    state.close_all_menus();
                                }
                                for (list_idx, &group) in section_groups.iter().enumerate() {
                                let is_first_card = card_idx == 0;
                                card_idx += 1;
                                // Cards wrap and expand, so fixed-height show_rows would jump.
                                // Reserve measured space and a real sort slot offscreen. Find's
                                // discovery pass expands the clip, visiting every card as usual.
                                if section_groups.len() > 24 && !is_first_card {
                                    let height = state.card_heights.get(&group.group_key).copied()
                                        .unwrap_or_else(|| {
                                            let rows = if state.collapsed_series.contains(&group.group_key) {
                                                0
                                            } else {
                                                group.passes.len().saturating_sub(1)
                                            };
                                            66.0 + rows as f32 * 48.0
                                        });
                                    let rect = egui::Rect::from_min_size(
                                        ui.next_widget_position(),
                                        egui::vec2(ui.available_width(), height),
                                    );
                                    if !ui.clip_rect().expand(100.0).intersects(rect)
                                        && !sortable.is_dragging_item(list_idx)
                                        && !group.passes.iter().any(|m| {
                                            [displayed_mission_id, state.renaming_mission_id,
                                             state.open_menu_mission_id, state.open_snooze_menu_mission_id]
                                                .contains(&Some(m.id))
                                        })
                                    {
                                        sortable.register_item(ui, list_idx, rect, None);
                                        ui.advance_cursor_after_rect(rect);
                                        ui.add_space(6.0);
                                        continue;
                                    }
                                }
                                // A scope and a placeholder both consume one parent auto ID.
                                let card = ui.push_id(group.group_key, |ui| {
                                if group.passes.len() > 1 {
                                    render_mission_series_card(
                                        ui,
                                        tokens,
                                        group,
                                        is_first_card,
                                        list_idx,
                                        &mut sortable,
                                        repos,
                                        playbooks,
                                        displayed_mission_id,
                                        state,
                                        &mut actions,
                                        &mut active_menu_anchor,
                                        &mut active_snooze_anchor,
                                    );
                                    return;
                                }
                                let mission = group.passes[0];
                                // Show the PR as selected in the sidebar only when it is actively
                                // displayed in the central panel (not when viewing Repos / Playbooks).
                                let is_selected = displayed_mission_id == Some(mission.id);
                                let is_renaming = state.renaming_mission_id == Some(mission.id);
                                let is_done = group.is_done();
                                let is_snoozed = group.is_snoozed_at(now);
                                let title_text = mission.display_label(playbooks, "New Task");
                                let is_fast = mission.is_fast_mode();
                                let attached_target = mission.attached_target_badge_and_label();
                                let resolved_repo = group.resolved_repo_name(repos);
                                let has_fast_repo_label = is_fast && resolved_repo.is_some();
                                let repo_name = resolved_repo
                                    .unwrap_or(if is_fast { "Fast" } else { "No repo" });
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

                                    // Line 1: inline mission name TextEdit
                                    prepared.content_ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let edit_resp = ui.add(
                                            egui::TextEdit::singleline(&mut state.rename_buf)
                                                .id_salt(("left_rail_pr_rename", mission.id))
                                                .hint_text("Task name...")
                                                .desired_width(f32::INFINITY)
                                                .margin(Margin::symmetric(6, 3)),
                                        );
                                        edit_resp.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::Role::TextInput,
                                                ui.is_enabled(),
                                                "Task name",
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
                                                        .accessible_label("Cancel task rename"),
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
                                                        .accessible_label("Save task name"),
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
                                    chip_row(&mut prepared.content_ui, |ui| {
                                        chip_frame()
                                            .fill(tokens.bg_input)
                                            .stroke(Stroke::new(
                                                0.8,
                                                color_with_alpha(
                                                    tokens.accent_primary,
                                                    if tokens.is_dark { 95 } else { 75 },
                                                ),
                                            ))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    chip_label(
                                                        RichText::new(repo_name)
                                                            .color(tokens.text_secondary),
                                                    )
                                                    .truncate(),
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

                                    sortable.register_item(ui, list_idx, card_rect, None);

                                    if esc_pressed || cancel_clicked {
                                        state.cancel_rename();
                                    } else if save_clicked || enter_pressed {
                                        actions.rename_mission = Some((
                                            mission.id,
                                            state.rename_buf.trim().to_string(),
                                        ));
                                        state.cancel_rename();
                                    }

                                    return;
                                }

                                let mut menu_slot_rect = None;
                                let mut snooze_slot_rect = None;

                                // Line 1: wrapped full title with reserved actions-menu and
                                // snooze-clock slots so the title wraps at a stable width and
                                // can never run underneath the controls.
                                prepared.content_ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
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
                                                // 16px wide but 20px tall so the
                                                // clock centers on the same line
                                                // as the wider ⋮ menu button.
                                                let (snooze_slot, _) =
                                                    ui.allocate_exact_size(
                                                        egui::vec2(16.0, 20.0),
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
                                });

                                prepared.content_ui.add_space(4.0);

                                // Line 2: repo name pill + optional status badges
                                chip_row(&mut prepared.content_ui, |ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                    let (pill_fill, pill_stroke, pill_text_col) = if is_fast {
                                        (
                                            color_with_alpha(
                                                tokens.accent_mint,
                                                if tokens.is_dark { 26 } else { 18 },
                                            ),
                                            Stroke::new(
                                                0.8,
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
                                                Stroke::new(0.8, Color32::TRANSPARENT)
                                            },
                                            tokens.text_secondary,
                                        )
                                    };
                                    chip_frame()
                                        .fill(pill_fill)
                                        .stroke(pill_stroke)
                                        .show(ui, |ui| {
                                            ui.add(
                                                chip_label(
                                                    RichText::new(repo_name)
                                                        .color(pill_text_col),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    if is_fast && has_fast_repo_label {
                                        chip_frame()
                                            .fill(color_with_alpha(
                                                tokens.accent_mint,
                                                if tokens.is_dark { 30 } else { 20 },
                                            ))
                                            .show(ui, |ui| {
                                                ui.add(
                                                    chip_label(
                                                        RichText::new("FAST")
                                                            .strong()
                                                            .color(tokens.accent_mint),
                                                    ),
                                                );
                                            });
                                    }
                                    if mission.is_follow_up_pass() {
                                        chip_frame()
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
                                            .show(ui, |ui| {
                                                ui.add(
                                                    chip_label(
                                                        RichText::new(format!(
                                                            "Pass {}",
                                                            mission.effective_pass_number()
                                                        ))
                                                        .strong()
                                                        .color(tokens.accent_primary),
                                                    ),
                                                );
                                            });
                                    }
                                    if is_snoozed && let Some(until) = mission.snoozed_until {
                                        render_snooze_badge(
                                            ui,
                                            tokens,
                                            until,
                                            now,
                                            &now_zoned,
                                        );
                                    }
                                    if let Some(report) = mission.latest_report() {
                                        render_report_verdict_badge(
                                            ui,
                                            tokens,
                                            report,
                                            mission.reports.len(),
                                            mission.has_unread_reports,
                                        );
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
                                let card_resp =
                                    ui.allocate_rect(outer_rect, Sense::click_and_drag());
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
                                        "Task: {title_text} ({repo_name}, {badge} {label}, {status_text})"
                                    )
                                } else {
                                    format!("Task: {title_text} ({repo_name}, {status_text})")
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

                                // Render inline clock and actions buttons AFTER the card
                                // interaction via `new_child` so they sit on top in hit-testing,
                                // follow the card cleanly in Tab order, and do NOT rewind the
                                // cursor.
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
                                    let menu_btn_id =
                                        egui::Id::unique(("pr_actions_menu_btn", mission.id));
                                    let is_menu_open = state.is_single_menu_open(mission.id);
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
                                                Some(usize::MAX),
                                            );
                                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                                        }
                                    }
                                }

                                let card_drag_trigger = (!menu_interacted && !snooze_interacted)
                                    .then_some(&card_resp);
                                sortable.register_item(
                                    ui,
                                    list_idx,
                                    outer_rect,
                                    card_drag_trigger,
                                );

                                if !menu_interacted
                                    && !snooze_interacted
                                    && !sortable.was_dragging()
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
                                    && !sortable.was_dragging()
                                    && card_resp.double_clicked()
                                {
                                    actions.select_mission = Some(mission.id);
                                    state.start_rename(mission);
                                } else if !menu_interacted
                                    && !snooze_interacted
                                    && !sortable.was_dragging()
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

                                if state.is_single_menu_open(mission.id) {
                                    let (anchor_rect, restore_id) =
                                        trigger_anchor.unwrap_or((egui::Rect::NOTHING, card_resp.id));
                                    active_menu_anchor = Some((
                                        mission.id,
                                        SidebarMenuScope::Mission,
                                        title_text.clone(),
                                        anchor_rect,
                                        restore_id,
                                    ));
                                }
                                });
                                state.card_heights.insert(group.group_key, card.response.rect.height());
                                ui.add_space(6.0);
                                }
                                if let Some(ev) = sortable.finish(ui, tokens) {
                                    let source_key = section_groups[ev.from].group_key;
                                    let target_key = section_groups[ev.to].group_key;
                                    actions.reorder_mission_group =
                                        Some((source_key, target_key, ev.to > ev.from));
                                }
                            }
                                },
                            );
                        },
                    );
                },
            );

            // 3. Pinned bottom navigation buttons in natural top-to-bottom visual & Tab order:
            // Repos -> Playbooks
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
                    &format!("Playbooks ({})", playbooks.len()),
                    in_playbooks_view,
                )
                .clicked()
                {
                    state.close_menu();
                    actions.open_playbooks = true;
                }
            });
        });

    if let Some((menu_mission_id, menu_scope, menu_title, trigger_rect, trigger_id)) =
        active_menu_anchor
    {
        render_pr_actions_menu_popup(
            ui.ctx(),
            tokens,
            missions,
            filter,
            state,
            &mut actions,
            menu_mission_id,
            selected_mission_id.is_some_and(|id| id != menu_mission_id),
            menu_scope,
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
    list_idx: usize,
    sortable: &mut SortableList,
    repos: &[RepoProfile],
    playbooks: &[Playbook],
    displayed_mission_id: Option<Uuid>,
    state: &mut LeftRailState,
    actions: &mut LeftRailActions,
    active_menu_anchor: &mut Option<(Uuid, SidebarMenuScope, String, egui::Rect, egui::Id)>,
    active_snooze_anchor: &mut Option<(Uuid, String, egui::Rect, egui::Id)>,
) {
    let now = Timestamp::now();
    let now_zoned = ZonedDateTime::now();
    let latest = group.latest_pass();
    let title_text = latest.display_label(playbooks, "New Task");
    let group_has_selected =
        displayed_mission_id.is_some_and(|sel| group.passes.iter().any(|m| m.id == sel));
    let renaming_in_group = state
        .renaming_mission_id
        .and_then(|rid| group.passes.iter().find(|m| m.id == rid).copied());
    let is_collapsed =
        state.collapsed_series.contains(&group.group_key) && renaming_in_group.is_none();

    let is_fast = latest.is_fast_mode();
    let attached_target = latest.attached_target_badge_and_label();
    let resolved_repo = group.resolved_repo_name(repos);
    let has_fast_repo_label = is_fast && resolved_repo.is_some();
    let repo_name = resolved_repo.unwrap_or(if is_fast { "Fast" } else { "No repo" });

    // The snooze button lives on the whole series card (snoozing applies to
    // every active pass in the group). Anchor it to the group's most recent
    // currently-snoozed pass, falling back to its latest active pass, so the
    // amber clock tint, the badge, and the dropdown's "Wake now" row agree
    // even when the group is only partially snoozed (e.g. one pass reopened).
    let group_snooze_until = group.earliest_snooze_until(now);
    let group_has_snoozed_pass = group_snooze_until.is_some();
    let mut group_snooze_target_id = None;
    let mut latest_active_id = None;
    for m in group.passes.iter().rev() {
        if m.status == MissionStatus::Done {
            continue;
        }
        if latest_active_id.is_none() {
            latest_active_id = Some(m.id);
        }
        if m.is_snoozed_at(now) {
            group_snooze_target_id = Some(m.id);
            break;
        }
    }
    let group_snooze_target_id = if group.is_done() {
        None
    } else {
        group_snooze_target_id
            .or(latest_active_id)
            .or(Some(latest.id))
    };
    let mut group_menu_slot: Option<egui::Rect> = None;
    let mut group_snooze_slot: Option<egui::Rect> = None;
    let mut child_interacted = false;
    let mut sub_drag_trigger: Option<egui::Response> = None;

    let card_id = egui::Id::unique(("pr_series_card", group.group_key));
    let card_radius = CornerRadius::same(10);

    let card_scope = ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(card_id)
            .sense(if renaming_in_group.is_some() {
                Sense::hover()
            } else {
                Sense::click_and_drag()
            }),
        |ui| {
            let card_hovered = renaming_in_group.is_none() && ui.response().hovered();
            let card_pressed =
                renaming_in_group.is_none() && ui.response().is_pointer_button_down_on();
            let hover_t = anim_bool(
                ui.ctx(),
                card_id.with("hover"),
                card_hovered,
                DURATION_MICRO,
            );
            let press_t = anim_bool(ui.ctx(), card_id.with("press"), card_pressed, 0.075);
            let base_fill = if group_has_selected {
                blend_color(
                    tokens.bg_surface,
                    tokens.accent_primary,
                    if tokens.is_dark { 0.08 } else { 0.05 },
                )
            } else {
                tokens.bg_surface
            };
            let group_fill = blend_color(
                blend_color(base_fill, tokens.hover_surface(), hover_t * 0.65),
                blend_color(
                    tokens.bg_surface_elevated,
                    tokens.accent_primary,
                    if tokens.is_dark { 0.20 } else { 0.12 },
                ),
                press_t,
            );
            let base_stroke_col = if group_has_selected {
                color_with_alpha(
                    tokens.accent_primary,
                    if tokens.is_dark { 125 } else { 105 },
                )
            } else {
                tokens.border_subtle
            };
            let group_stroke = Stroke::new(
                if group_has_selected { 1.1 } else { 1.0 },
                blend_color(
                    base_stroke_col,
                    tokens.accent_primary,
                    hover_t.max(press_t) * 0.6,
                ),
            );

            Frame::new()
                .fill(group_fill)
                .stroke(group_stroke)
                .corner_radius(card_radius)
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
                    let edit_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.rename_buf)
                            .id_salt(("left_rail_series_rename", group.group_key))
                            .hint_text("Task name...")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(6, 3)),
                    );
                    edit_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::TextInput,
                            ui.is_enabled(),
                            "Task name",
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
                                        .accessible_label("Cancel task rename"),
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
                                    .accessible_label("Save task name"),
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
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        let (menu_slot, _) = ui.allocate_exact_size(
                            egui::vec2(20.0, 20.0),
                            Sense::hover(),
                        );
                        group_menu_slot = Some(menu_slot);

                        // Reserve the snooze slot next to the menu so the
                        // header title can never run underneath the clock.
                        if group_snooze_target_id.is_some() {
                            ui.add_space(2.0);
                            let (snooze_slot, _) = ui.allocate_exact_size(
                                egui::vec2(16.0, 20.0),
                                Sense::hover(),
                            );
                            group_snooze_slot = Some(snooze_slot);
                        }

                        ui.add_space(2.0);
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
                        if toggle_resp.clicked() || toggle_resp.is_pointer_button_down_on() {
                            child_interacted = true;
                        }
                        if toggle_resp.clicked() {
                            if is_collapsed {
                                state.collapsed_series.remove(&group.group_key);
                            } else {
                                state.collapsed_series.insert(group.group_key);
                            }
                        }

                        ui.add_space(3.0);

                        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                            ui.add(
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
                                .selectable(false),
                            );
                        });
                    });
                });
            }

            ui.add_space(4.0);
            chip_row(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                chip_frame()
                    .fill(if is_fast {
                        color_with_alpha(tokens.accent_mint, if tokens.is_dark { 26 } else { 18 })
                    } else {
                        tokens.bg_input
                    })
                    .show(ui, |ui| {
                        ui.add(
                            chip_label(
                                RichText::new(repo_name)
                                    .color(if is_fast && !has_fast_repo_label {
                                        tokens.accent_mint
                                    } else {
                                        tokens.text_secondary
                                    }),
                            )
                            .truncate(),
                        );
                    });
                if is_fast && has_fast_repo_label {
                    chip_frame()
                        .fill(color_with_alpha(
                            tokens.accent_mint,
                            if tokens.is_dark { 30 } else { 20 },
                        ))
                        .show(ui, |ui| {
                            ui.add(
                                chip_label(
                                    RichText::new("FAST")
                                        .strong()
                                        .color(tokens.accent_mint),
                                ),
                            );
                        });
                }
                if let Some(until) = group_snooze_until {
                    render_snooze_badge(ui, tokens, until, now, &now_zoned);
                }
                if is_collapsed && let Some((report, count)) = group.latest_report() {
                    render_report_verdict_badge(
                        ui,
                        tokens,
                        report,
                        count,
                        group.has_unread_reports(),
                    );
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

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        let (menu_slot, _) = ui.allocate_exact_size(
                            egui::vec2(20.0, 15.0),
                            Sense::hover(),
                        );
                        menu_slot_rect = Some(menu_slot);

                        ui.with_layout(
                            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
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
                                if let Some(report) = pass.latest_report() {
                                    render_report_verdict_badge(
                                        ui,
                                        tokens,
                                        report,
                                        pass.reports.len(),
                                        pass.has_unread_reports,
                                    );
                                }
                            },
                        );
                    });
                });

                let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
                let sub_resp = ui.allocate_rect(outer_rect, Sense::click_and_drag());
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
                    "Task: {title_text} — {pass_label} ({repo_name}, {pass_status_text})"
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

                let mut menu_interacted = false;
                let mut trigger_anchor: Option<(egui::Rect, egui::Id)> = None;
                if let Some(slot) = menu_slot_rect {
                    let mut menu_ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(slot).layout(
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        ),
                    );
                    let menu_btn_id = egui::Id::unique(("pr_actions_menu_btn", pass.id));
                    let is_menu_open = state.is_pass_menu_open(pass.id);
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
                        state.open_menu_at_cursor_with_scope(
                            pass.id,
                            SidebarMenuScope::Pass,
                            menu_btn_id,
                            cursor_pos,
                        );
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
                            state.open_menu_with_scope(
                                pass.id,
                                SidebarMenuScope::Pass,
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
                                i.consume_key(Modifiers::NONE, egui::Key::ArrowDown),
                                i.consume_key(Modifiers::NONE, egui::Key::ArrowUp),
                            )
                        });
                        if arrow_down {
                            menu_interacted = true;
                            state.close_snooze_menu();
                            state.open_menu_with_scope(
                                pass.id,
                                SidebarMenuScope::Pass,
                                menu_btn_id,
                                Some(0),
                            );
                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                        } else if arrow_up {
                            menu_interacted = true;
                            state.close_snooze_menu();
                            state.open_menu_with_scope(
                                pass.id,
                                SidebarMenuScope::Pass,
                                menu_btn_id,
                                Some(usize::MAX),
                            );
                            set_keyboard_focus_visible(menu_ui.ctx(), true);
                        }
                    }
                }

                // NOTE: snoozing lives on the whole series card (see the header
                // trigger above), so pass rows carry no snooze button.

                if menu_interacted
                    || sub_resp.clicked()
                    || sub_resp.secondary_clicked()
                    || sub_resp.is_pointer_button_down_on()
                {
                    child_interacted = true;
                }
                if !menu_interacted
                    && (sub_resp.drag_started_by(egui::PointerButton::Primary)
                        || (sub_resp.is_pointer_button_down_on()
                            && ui.ctx().input(|i| i.pointer.primary_pressed())))
                {
                    sub_drag_trigger = Some(sub_resp.clone());
                }

                if !menu_interacted && !sortable.was_dragging() && sub_resp.secondary_clicked() {
                    if state.renaming_mission_id.is_some() {
                        state.cancel_rename();
                    }
                    state.close_snooze_menu();
                    let restore_id = trigger_anchor.map(|(_, id)| id).unwrap_or(sub_resp.id);
                    let cursor_pos = pointer_cursor_pos(ui, sub_resp.rect.center());
                    state.open_menu_at_cursor_with_scope(
                        pass.id,
                        SidebarMenuScope::Pass,
                        restore_id,
                        cursor_pos,
                    );
                } else if !menu_interacted && !sortable.was_dragging() && sub_resp.clicked() {
                    if state.renaming_mission_id.is_some() {
                        state.cancel_rename();
                    }
                    if !state.is_pass_menu_open(pass.id) {
                        state.close_menu();
                    }
                    if state.open_snooze_menu_mission_id != Some(pass.id) {
                        state.close_snooze_menu();
                    }
                    actions.select_mission = Some(pass.id);
                }

                if state.is_pass_menu_open(pass.id) {
                    let (anchor_rect, restore_id) =
                        trigger_anchor.unwrap_or((egui::Rect::NOTHING, sub_resp.id));
                    *active_menu_anchor = Some((
                        pass.id,
                        SidebarMenuScope::Pass,
                        pass_menu_title,
                        anchor_rect,
                        restore_id,
                    ));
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
                let next_pass_resp = ui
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
                    );
                if next_pass_resp.clicked() || next_pass_resp.is_pointer_button_down_on() {
                    child_interacted = true;
                }
                if next_pass_resp.clicked() {
                    actions.start_next_pass = Some(latest.id);
                }
            });
            });
        },
    );

    let card_resp = card_scope.response;
    let series_status_text = if group.is_done() {
        "Done"
    } else if group.is_snoozed_at(now) {
        "Snoozed"
    } else {
        "Active"
    };
    let series_acc_label = format!(
        "Task series: {title_text} ({repo_name}, {} passes, {series_status_text})",
        group.passes.len()
    );
    if renaming_in_group.is_none() {
        card_resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                ui.is_enabled(),
                group_has_selected,
                &series_acc_label,
            )
        });
        finalize_interactive_response(ui, &card_resp, card_radius, tokens, false);
        if is_first_card && is_collapsed {
            claim_focus_slot(ui, &card_resp, FOCUS_SLOT_FIRST_PR_CARD);
        }
    }

    // Whole-card snooze & actions triggers, rendered after the frame so they sit on top
    // in hit-testing. Their slots are reserved in the header so the title never runs
    // underneath them.
    let mut snooze_interacted = false;
    if let Some((slot, target_id)) = group_snooze_slot.zip(group_snooze_target_id) {
        let mut snooze_ui = ui.new_child(
            egui::UiBuilder::new().max_rect(slot).layout(
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
            ),
        );
        let (snooze_resp, snooze_id, interacted) = render_snooze_trigger(
            &mut snooze_ui,
            tokens,
            state,
            target_id,
            &title_text,
            group_has_snoozed_pass,
            group_snooze_until,
        );
        snooze_interacted = interacted;
        if state.open_snooze_menu_mission_id == Some(target_id) {
            *active_snooze_anchor =
                Some((target_id, title_text.clone(), snooze_resp.rect, snooze_id));
        }
    }

    let series_scope = SidebarMenuScope::MissionSeries {
        group_key: group.group_key,
    };
    let mut group_menu_interacted = false;
    let mut group_menu_anchor: Option<(egui::Rect, egui::Id)> = None;
    if let Some(slot) = group_menu_slot {
        let mut menu_ui = ui.new_child(
            egui::UiBuilder::new().max_rect(slot).layout(
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
            ),
        );
        let menu_btn_id = egui::Id::unique(("pr_series_actions_menu_btn", group.group_key));
        let is_menu_open = state.is_series_menu_open(group.group_key);
        let menu_resp = pr_actions_menu_trigger(
            &mut menu_ui,
            tokens,
            menu_btn_id,
            &title_text,
            is_menu_open,
        );
        group_menu_anchor = Some((menu_resp.rect, menu_btn_id));

        if menu_resp.secondary_clicked() {
            group_menu_interacted = true;
            if state.renaming_mission_id.is_some() {
                state.cancel_rename();
            }
            state.close_snooze_menu();
            let cursor_pos = pointer_cursor_pos(&menu_ui, menu_resp.rect.left_bottom());
            state.open_menu_at_cursor_with_scope(latest.id, series_scope, menu_btn_id, cursor_pos);
        } else if menu_resp.clicked() {
            group_menu_interacted = true;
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
                state.open_menu_with_scope(latest.id, series_scope, menu_btn_id, initial_focus);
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
                group_menu_interacted = true;
                state.close_snooze_menu();
                state.open_menu_with_scope(latest.id, series_scope, menu_btn_id, Some(0));
                set_keyboard_focus_visible(menu_ui.ctx(), true);
            } else if arrow_up {
                group_menu_interacted = true;
                state.close_snooze_menu();
                state.open_menu_with_scope(
                    latest.id,
                    series_scope,
                    menu_btn_id,
                    Some(usize::MAX),
                );
                set_keyboard_focus_visible(menu_ui.ctx(), true);
            }
        }
    }

    let drag_trigger =
        if renaming_in_group.is_some() || snooze_interacted || group_menu_interacted {
            None
        } else if sub_drag_trigger.is_some() {
            sub_drag_trigger.as_ref()
        } else if !child_interacted {
            Some(&card_resp)
        } else {
            None
        };
    sortable.register_item(ui, list_idx, card_resp.rect, drag_trigger);

    if renaming_in_group.is_none()
        && !snooze_interacted
        && !group_menu_interacted
        && !child_interacted
        && !sortable.was_dragging()
    {
        if card_resp.secondary_clicked() {
            if state.renaming_mission_id.is_some() {
                state.cancel_rename();
            }
            state.close_snooze_menu();
            let restore_id = group_menu_anchor.map(|(_, id)| id).unwrap_or(card_resp.id);
            let cursor_pos = pointer_cursor_pos(ui, card_resp.rect.center());
            state.open_menu_at_cursor_with_scope(latest.id, series_scope, restore_id, cursor_pos);
        } else if card_resp.double_clicked() {
            actions.select_mission = Some(latest.id);
            state.start_rename(latest);
        } else if card_resp.clicked() {
            if state.renaming_mission_id.is_some() {
                state.cancel_rename();
            }
            if !state.is_series_menu_open(group.group_key) {
                state.close_menu();
            }
            if state.open_snooze_menu_mission_id != Some(latest.id) {
                state.close_snooze_menu();
            }
            let target = if is_collapsed {
                state.collapsed_series.remove(&group.group_key);
                group.unread_pass().unwrap_or(latest)
            } else {
                latest
            };
            actions.select_mission = Some(target.id);
        }
    }

    if state.is_series_menu_open(group.group_key) {
        let (anchor_rect, restore_id) =
            group_menu_anchor.unwrap_or((egui::Rect::NOTHING, card_resp.id));
        *active_menu_anchor = Some((
            latest.id,
            series_scope,
            title_text.clone(),
            anchor_rect,
            restore_id,
        ));
    }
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
    let acc_label = format!("Task actions: {title_text}");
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
    resp.on_hover_text("Task actions")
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

const CHIP_FONT_SIZE: f32 = 10.0;

fn chip_row(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    // Start at content height instead of reserving space for a full-size button.
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 0.0),
        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
        contents,
    );
}

fn chip_label(text: RichText) -> egui::Label {
    // Wrapped labels inherit the row height. Let the row wrap whole chips instead.
    egui::Label::new(text.size(CHIP_FONT_SIZE))
        .extend()
        .selectable(false)
}

fn chip_frame() -> Frame {
    Frame::new()
        // Reserve the same space for outlined and unoutlined chips.
        .stroke(Stroke::new(0.8, Color32::TRANSPARENT))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(4, 1))
}

fn icon_chip(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    accent: Color32,
    icon_size: f32,
    paint_icon: impl FnOnce(&egui::Painter, egui::Pos2),
) -> egui::Response {
    chip_frame()
        .fill(color_with_alpha(
            accent,
            if tokens.is_dark { 34 } else { 22 },
        ))
        .stroke(Stroke::new(
            0.8,
            color_with_alpha(accent, if tokens.is_dark { 135 } else { 105 }),
        ))
        .show(ui, |ui| {
            // Use the frame bounds so the icon and label share the surrounding row center.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(icon_size), Sense::hover());
                let label_resp = ui.add(
                    chip_label(
                        RichText::new(label)
                            .strong()
                            .color(accent),
                    ),
                );
                let center =
                    egui::pos2(icon_rect.center().x, label_resp.rect.center().y);
                paint_icon(ui.painter(), center);
            });
        })
        .response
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
    let response = icon_chip(ui, tokens, &label, accent, 9.0, |painter, center| {
        paint_clock_icon(painter, center, 3.6, accent, 1.1);
    });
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
                .accessible_label(format!("Snoozed tasks ({count})")),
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
    let acc_label = format!("Snooze task: {title_text}");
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
        // Compact trigger (16px): keep the clock filling roughly the same
        // share of the button as it did in the old 20px slot.
        let icon_radius = (rect.width().min(rect.height()) * 0.5 - 2.5).max(4.5);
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
        "Snooze task".to_string()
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
    can_split: bool,
    menu_scope: SidebarMenuScope,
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

    let is_pass_scope = matches!(menu_scope, SidebarMenuScope::Pass);
    let series_group_key = match menu_scope {
        SidebarMenuScope::MissionSeries { group_key } => Some(group_key),
        _ => None,
    };

    let is_done = if is_pass_scope {
        missions
            .iter()
            .find(|m| m.id == mission_id)
            .is_some_and(|m| m.status == MissionStatus::Done)
    } else {
        let group_key = series_group_key.or_else(|| {
            missions
                .iter()
                .find(|m| m.id == mission_id)
                .map(Mission::group_key)
        });
        group_key.is_some_and(|key| {
            is_mission_group_done(missions.iter().filter(|m| m.group_key() == key))
        })
    };
    let (toggle_label, toggle_accent) = if is_done {
        ("Reopen", tokens.accent_amber)
    } else {
        ("Mark Done", tokens.accent_mint)
    };
    let del_label = if is_pass_scope {
        "Delete Pass"
    } else {
        "Delete"
    };

    let item_count = if is_pass_scope {
        PASS_ACTIONS_MENU_ITEM_COUNT
    } else {
        PR_ACTIONS_MENU_ITEM_COUNT
    } + usize::from(can_split);
    let menu_w = if can_split {
        160.0
    } else if is_pass_scope {
        146.0
    } else {
        132.0
    };
    let estimated_menu_h = (item_count as f32 * 31.0) + 21.0;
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

    let scope_tag: u8 = match menu_scope {
        SidebarMenuScope::Mission => 0,
        SidebarMenuScope::MissionSeries { .. } => 1,
        SidebarMenuScope::Pass => 2,
    };
    let menu_area_id = egui::Id::unique(("pr_actions_menu_popup", mission_id, scope_tag));
    let toggle_done_item_id =
        egui::Id::unique(("pr_actions_menu_toggle_done", mission_id, scope_tag));
    let new_pass_item_id = egui::Id::unique(("pr_actions_menu_new_pass", mission_id, scope_tag));
    let edit_item_id = egui::Id::unique(("pr_actions_menu_edit_name", mission_id, scope_tag));
    let dup_item_id = egui::Id::unique(("pr_actions_menu_duplicate", mission_id, scope_tag));
    let del_item_id = egui::Id::unique(("pr_actions_menu_delete", mission_id, scope_tag));
    let mut item_ids: Vec<egui::Id> = Vec::with_capacity(item_count);
    item_ids.push(toggle_done_item_id);
    if !is_pass_scope {
        item_ids.push(new_pass_item_id);
        item_ids.push(edit_item_id);
        item_ids.push(dup_item_id);
    }
    let split_id = menu_area_id.with("split");
    if can_split {
        item_ids.push(split_id);
    }
    item_ids.push(del_item_id);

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
                    if !is_pass_scope {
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
                    }

                    if can_split
                        && pr_actions_menu_item(
                            ui,
                            tokens,
                            split_id,
                            "Open in split",
                            tokens.accent_sky,
                        )
                        .clicked()
                    {
                        actions.split_mission = Some(mission_id);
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

                    if pr_actions_menu_danger_item(ui, tokens, del_item_id, del_label).clicked() {
                        del_clicked = true;
                    }
                });
        });

    ctx.accesskit_node_builder(menu_area_id, |builder| {
        builder.set_role(egui::accesskit::Role::Menu);
        builder.set_label(format!("Task actions menu: {menu_title}"));
    });

    if let Some(origin) = toggle_done_origin {
        let from_trigger = state.menu_cursor_pos.is_none();
        state.close_menu();
        if is_done && from_trigger {
            restore_focus_id(ctx, trigger_id);
        }
        if let Some(group_key) = series_group_key {
            actions.toggle_series_done = Some((group_key, origin));
        } else if is_pass_scope {
            actions.toggle_mission_done = Some((mission_id, origin));
        } else {
            let group_key = missions
                .iter()
                .find(|m| m.id == mission_id)
                .map(Mission::group_key)
                .unwrap_or(mission_id);
            actions.toggle_series_done = Some((group_key, origin));
        }
        return;
    }

    if actions.split_mission.is_some() {
        state.close_menu();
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
                let group_done = groups
                    .iter()
                    .find(|g| g.group_key == m.group_key())
                    .is_some_and(SidebarGroup::is_done);
                *filter = if group_done {
                    SidebarFilter::Done
                } else {
                    SidebarFilter::Active
                };
            }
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
        let req = if let Some(group_key) = series_group_key {
            let pass_count = missions
                .iter()
                .filter(|m| m.group_key() == group_key)
                .count();
            DeleteRequest::new(
                DeleteTarget::MissionSeries {
                    series_key: group_key,
                },
                "Delete task?",
                menu_title,
                format!(
                    "Permanently removes this task and all {pass_count} passes."
                ),
            )
            .with_restore_focus(trigger_id)
        } else if is_pass_scope {
            DeleteRequest::new(
                DeleteTarget::Mission { mission_id },
                "Delete pass?",
                menu_title,
                "Permanently removes this pass and its requirements.",
            )
            .with_restore_focus(trigger_id)
        } else {
            DeleteRequest::new(
                DeleteTarget::Mission { mission_id },
                "Delete task?",
                menu_title,
                "Permanently removes this task and its requirements.",
            )
            .with_restore_focus(trigger_id)
        };
        actions.request_delete = Some(req);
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

fn report_verdict_accent(tokens: &ThemeTokens, verdict: ReportVerdict) -> Color32 {
    match verdict {
        ReportVerdict::Approve => tokens.accent_mint,
        ReportVerdict::RequestChanges => tokens.accent_amber,
        ReportVerdict::Blocked => tokens.accent_coral,
        ReportVerdict::Comment => tokens.accent_sky,
    }
}

fn sidebar_filter_transition_key(
    filter: SidebarFilter,
    reported_only: bool,
    repo_filter: Option<&str>,
) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mix = |h: &mut u64, byte: u8| {
        *h ^= u64::from(byte);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let filter_tag = match filter {
        SidebarFilter::Active => 0u8,
        SidebarFilter::Done => 1u8,
        SidebarFilter::All => 2u8,
    };
    mix(&mut hash, filter_tag);
    mix(&mut hash, u8::from(reported_only));
    if let Some(repo) = repo_filter {
        mix(&mut hash, 1);
        for b in repo.bytes() {
            mix(&mut hash, b.to_ascii_lowercase());
        }
    } else {
        mix(&mut hash, 0);
    }
    hash
}

fn truncate_filter_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn reported_filter_pill(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    reported_count: usize,
    unread_count: usize,
    selected: bool,
) -> egui::Response {
    let accent = if unread_count > 0 {
        tokens.accent_amber
    } else {
        tokens.accent_sky
    };
    let label = format!("Reported {reported_count}");
    let id = ui.make_persistent_id("left_rail_reported_filter_pill");
    let font_id = egui::FontId::new(10.5, super::theme::semibold_family());
    let galley = ui
        .painter()
        .layout_no_wrap(label, font_id, Color32::PLACEHOLDER);
    let has_unread = unread_count > 0;
    let dot_diameter = 6.0;
    let dot_gap = 5.0;
    let pad = egui::vec2(7.0, 2.5);
    let content_w = galley.size().x + if has_unread { dot_diameter + dot_gap } else { 0.0 };
    let desired = egui::vec2(
        content_w + pad.x * 2.0,
        galley.size().y.max(dot_diameter) + pad.y * 2.0,
    );
    let (_, rect) = ui.allocate_space(desired);
    let resp = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    let acc_label = if has_unread {
        format!("Reported tasks ({reported_count}, {unread_count} unread)")
    } else {
        format!("Reported tasks ({reported_count})")
    };
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, &acc_label)
    });

    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), id.with("hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), id.with("press"), pressed, 0.075);
    let sel_t = anim_bool(ui.ctx(), id.with("sel"), selected, DURATION_FAST);
    let active_t = sel_t.max(hover_t).max(press_t);

    let radius = CornerRadius::same(12);
    if ui.is_rect_visible(rect) {
        let idle_fill = if has_unread {
            blend_color(
                tokens.bg_surface_elevated,
                accent,
                if tokens.is_dark { 0.10 } else { 0.06 },
            )
        } else {
            tokens.bg_surface_elevated
        };
        let sel_fill = blend_color(
            tokens.bg_surface_elevated,
            accent,
            if tokens.is_dark { 0.28 } else { 0.18 },
        );
        let unsel_fill = blend_color(
            blend_color(idle_fill, tokens.hover_surface(), hover_t),
            tokens.pressed_surface(),
            press_t,
        );
        let fill = blend_color(unsel_fill, sel_fill, sel_t);

        let idle_stroke = if has_unread {
            color_with_alpha(accent, if tokens.is_dark { 130 } else { 105 })
        } else {
            tokens.border_subtle
        };
        let stroke = Stroke::new(
            1.0 + 0.35 * sel_t.max(press_t),
            blend_color(idle_stroke, accent, active_t),
        );
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);

        let mut x = rect.left() + pad.x;
        let cy = rect.center().y;
        if has_unread {
            let dot_center = egui::pos2(x + dot_diameter * 0.5, cy);
            ui.painter().circle_filled(
                dot_center,
                4.2,
                color_with_alpha(accent, if tokens.is_dark { 65 } else { 55 }),
            );
            ui.painter().circle_filled(dot_center, 2.7, accent);
            x += dot_diameter + dot_gap;
        }

        let text_col = if selected {
            tokens.text_primary
        } else if has_unread {
            blend_color(accent, tokens.text_primary, hover_t.max(press_t) * 0.65)
        } else {
            blend_color(tokens.text_secondary, tokens.text_primary, active_t)
        };
        let text_pos = egui::pos2(x, cy - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, text_col);
    }

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    let hover_text = match (selected, unread_count) {
        (true, 0) => "Showing reported tasks — click to show all".to_string(),
        (true, n) => format!("Showing reported tasks ({n} unread) — click to show all"),
        (false, 0) => "Filter to reported tasks".to_string(),
        (false, n) => format!("Filter to reported tasks ({n} unread)"),
    };
    resp.on_hover_text(hover_text)
}

fn repo_filter_menu_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    count: usize,
    is_selected: bool,
) -> egui::Response {
    let desired = egui::vec2(ui.available_width().max(144.0), 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            enabled,
            is_selected,
            format!("{label} ({count})"),
        )
    });

    let radius = CornerRadius::same(6);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let active = hovered || pressed || is_selected;

    if ui.is_rect_visible(rect) {
        let fill = if active {
            color_with_alpha(
                tokens.accent_primary,
                if is_selected && !hovered && !pressed {
                    if tokens.is_dark { 36 } else { 24 }
                } else if tokens.is_dark {
                    46
                } else {
                    28
                },
            )
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if is_selected {
            Stroke::new(
                1.0,
                color_with_alpha(
                    tokens.accent_primary,
                    if tokens.is_dark { 130 } else { 100 },
                ),
            )
        } else {
            Stroke::NONE
        };
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);

        let dot_pos = egui::pos2(rect.left() + 10.0, rect.center().y);
        let dot_col = if is_selected {
            tokens.accent_primary
        } else {
            color_with_alpha(tokens.text_muted, 90)
        };
        ui.painter().circle_filled(dot_pos, 2.3, dot_col);

        let count_galley = ui.painter().layout_no_wrap(
            count.to_string(),
            egui::FontId::new(10.5, super::theme::semibold_family()),
            tokens.text_muted,
        );
        let count_x = rect.right() - 8.0 - count_galley.size().x;
        ui.painter().galley(
            egui::pos2(count_x, rect.center().y - count_galley.size().y * 0.5),
            count_galley,
            tokens.text_muted,
        );

        let text_col = if is_selected || hovered {
            tokens.text_primary
        } else {
            tokens.text_secondary
        };
        let max_label_w = (count_x - (rect.left() + 20.0) - 8.0).max(24.0);
        let font_id = egui::FontId::new(11.5, super::theme::semibold_family());
        let mut job = egui::text::LayoutJob::single_section(
            label.to_string(),
            egui::TextFormat {
                font_id,
                color: text_col,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_label_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let label_galley = ui.painter().layout_job(job);
        ui.painter().galley(
            egui::pos2(
                rect.left() + 20.0,
                rect.center().y - label_galley.size().y * 0.5,
            ),
            label_galley,
            text_col,
        );
    }

    finalize_interactive_response(ui, &resp, radius, tokens, false);
    resp
}

fn format_report_hover_text(
    report: &AgentReport,
    total_reports: usize,
    is_unread: bool,
) -> String {
    let mut header = if is_unread {
        format!("Unread report • {}", report.verdict.label())
    } else {
        report.verdict.label().to_string()
    };
    let agent = report.agent.trim();
    if !agent.is_empty() {
        header.push_str(&format!(" — {agent}"));
    }
    if !report.findings.is_empty() {
        let noun = if report.findings.len() == 1 {
            "finding"
        } else {
            "findings"
        };
        header.push_str(&format!(" ({} {noun})", report.findings.len()));
    }
    if total_reports > 1 {
        header.push_str(&format!(" • {total_reports} reports"));
    }
    let summary = report.summary.trim();
    if summary.is_empty() {
        header
    } else {
        format!("{header}\n{summary}")
    }
}

fn render_report_verdict_badge(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    report: &AgentReport,
    total_reports: usize,
    is_unread: bool,
) {
    let accent = report_verdict_accent(tokens, report.verdict);
    let label = report.verdict.short_label();
    let response = if is_unread {
        let unread_dot = if accent == tokens.accent_amber {
            tokens.accent_sky
        } else {
            tokens.accent_amber
        };
        chip_frame()
            .fill(color_with_alpha(
                accent,
                if tokens.is_dark { 52 } else { 36 },
            ))
            .stroke(Stroke::new(
                1.05,
                color_with_alpha(accent, if tokens.is_dark { 220 } else { 190 }),
            ))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(5.5), Sense::hover());
                    let label_resp = ui.add(chip_label(
                        RichText::new(label).strong().color(accent),
                    ));
                    let (unread_rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(6.0), Sense::hover());
                    let cy = label_resp.rect.center().y;
                    ui.painter()
                        .circle_filled(egui::pos2(icon_rect.center().x, cy), 2.3, accent);
                    let dot_center = egui::pos2(unread_rect.center().x, cy);
                    ui.painter().circle_filled(
                        dot_center,
                        3.5,
                        color_with_alpha(unread_dot, if tokens.is_dark { 75 } else { 60 }),
                    );
                    ui.painter().circle_filled(dot_center, 2.3, unread_dot);
                });
            })
            .response
    } else {
        icon_chip(ui, tokens, label, accent, 5.5, |painter, center| {
            painter.circle_filled(center, 2.3, accent);
        })
    };
    response.on_hover_text(format_report_hover_text(report, total_reports, is_unread));
}

fn render_attached_target_line(ui: &mut Ui, tokens: &ThemeTokens, badge: &str, label: &str) {
    let accent = if badge == "WT" {
        tokens.accent_mint
    } else {
        tokens.accent_sky
    };
    chip_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        chip_frame()
            .fill(color_with_alpha(
                accent,
                if tokens.is_dark { 28 } else { 20 },
            ))
            .stroke(Stroke::new(
                0.8,
                color_with_alpha(accent, if tokens.is_dark { 115 } else { 95 }),
            ))
            .show(ui, |ui| {
                ui.add(
                    chip_label(
                        RichText::new(badge)
                            .strong()
                            .monospace()
                            .color(accent),
                    ),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MissionMode;

    #[test]
    fn sidebar_icon_chips_align_with_plain_chips() {
        let output = egui::Context::default().run_ui(Default::default(), |ui| {
            let tokens = ThemeTokens::dark();
            ui.spacing_mut().interact_size.y = 32.0;
            chip_row(ui, |ui| {
                let plain = chip_frame().show(ui, |ui| {
                    ui.add(chip_label(RichText::new("FAST").strong()));
                });
                let reference = plain.response.rect;
                assert!(reference.height() < 20.0, "plain chip {reference:?}");
                for size in [5.5, 9.0] {
                    let chip =
                        icon_chip(ui, &tokens, "Done", tokens.accent_mint, size, |_, _| {});
                    assert!(
                        (chip.rect.top() - reference.top()).abs() < 0.5
                            && (chip.rect.bottom() - reference.bottom()).abs() < 0.5,
                        "plain {reference:?}, icon {:?}",
                        chip.rect
                    );
                }
            });
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn reported_only_filtering_and_unread_report_detection() {
        let sample_report = AgentReport {
            agent: "codex".into(),
            verdict: ReportVerdict::Approve,
            summary: "All tests pass".into(),
            ..Default::default()
        };

        let unreported = Mission {
            title: "No reports".into(),
            ..Default::default()
        };

        let read_reported = Mission {
            title: "Read report".into(),
            reports: vec![sample_report.clone()],
            has_unread_reports: false,
            ..Default::default()
        };

        let series_id = Uuid::new_v4();
        let pass1_unread = Mission {
            title: "Series task".into(),
            series_id: Some(series_id),
            pass_number: 1,
            reports: vec![sample_report.clone()],
            has_unread_reports: true,
            ..Default::default()
        };
        let pass2_clean = Mission {
            title: "Series task".into(),
            series_id: Some(series_id),
            pass_number: 2,
            ..Default::default()
        };

        let missions = vec![unreported, read_reported, pass1_unread, pass2_clean];
        let groups = build_sidebar_groups(&missions);
        assert_eq!(groups.len(), 3);

        assert!(!groups[0].has_reports());
        assert!(!groups[0].has_unread_reports());

        assert!(groups[1].has_reports());
        assert!(!groups[1].has_unread_reports());

        assert!(groups[2].has_reports());
        assert!(groups[2].has_unread_reports());
        assert_eq!(groups[2].unread_pass().unwrap().id, missions[2].id);
        assert_eq!(groups[2].latest_pass().id, missions[3].id);

        let reported_only: Vec<&SidebarGroup<'_>> = groups
            .iter()
            .filter(|g| g.matches_triage_filters(true, None, &[]))
            .collect();
        assert_eq!(reported_only.len(), 2);
        assert_eq!(reported_only[0].latest_pass().title, "Read report");
        assert_eq!(reported_only[1].latest_pass().title, "Series task");

        let all_groups: Vec<&SidebarGroup<'_>> = groups
            .iter()
            .filter(|g| g.matches_triage_filters(false, None, &[]))
            .collect();
        assert_eq!(all_groups.len(), 3);

        let unread_hover = format_report_hover_text(&sample_report, 1, true);
        assert!(unread_hover.contains("Unread report"));
        let read_hover = format_report_hover_text(&sample_report, 1, false);
        assert!(!read_hover.contains("Unread report"));
    }

    #[test]
    fn repo_filter_matching_and_distinct_repo_collection() {
        let saved_repo = RepoProfile {
            name: "ShipDeck".into(),
            ..Default::default()
        };
        let saved_repo_id = saved_repo.id;
        let repos = vec![saved_repo];

        let m_saved = Mission {
            title: "Saved repo task".into(),
            repo_id: Some(saved_repo_id),
            ..Default::default()
        };
        let m_inline_fast = Mission {
            title: "Fast inline task".into(),
            mode: MissionMode::Fast,
            inline_repo: Some(RepoProfile {
                name: "alpha-service".into(),
                ..Default::default()
            }),
            reports: vec![AgentReport::default()],
            ..Default::default()
        };
        let m_attached_case = Mission {
            title: "Attached same repo lowercase".into(),
            attached_repo_name: "shipdeck".into(),
            ..Default::default()
        };
        let m_no_repo = Mission {
            title: "No repo task".into(),
            ..Default::default()
        };
        let m_bare_fast = Mission {
            title: "Bare fast task".into(),
            mode: MissionMode::Fast,
            ..Default::default()
        };

        let missions = vec![
            m_saved,
            m_inline_fast,
            m_attached_case,
            m_no_repo,
            m_bare_fast,
        ];
        let groups = build_sidebar_groups(&missions);

        assert_eq!(groups[0].resolved_repo_name(&repos), Some("ShipDeck"));
        assert_eq!(groups[1].resolved_repo_name(&repos), Some("alpha-service"));
        assert_eq!(groups[2].resolved_repo_name(&repos), Some("shipdeck"));
        assert_eq!(groups[3].resolved_repo_name(&repos), None);
        assert_eq!(groups[4].resolved_repo_name(&repos), None);

        let distinct = collect_distinct_repos(&groups, &repos);
        assert_eq!(
            distinct,
            vec![
                ("alpha-service".to_string(), 1),
                ("ShipDeck".to_string(), 2),
            ]
        );

        let shipdeck_matches: Vec<&str> = groups
            .iter()
            .filter(|g| g.matches_repo_filter(Some("SHIPDECK"), &repos))
            .map(|g| g.latest_pass().title.as_str())
            .collect();
        assert_eq!(
            shipdeck_matches,
            vec!["Saved repo task", "Attached same repo lowercase"]
        );

        let reported_alpha: Vec<&str> = groups
            .iter()
            .filter(|g| g.matches_triage_filters(true, Some("alpha-service"), &repos))
            .map(|g| g.latest_pass().title.as_str())
            .collect();
        assert_eq!(reported_alpha, vec!["Fast inline task"]);

        assert!(!groups[3].matches_repo_filter(Some("No repo"), &repos));
        assert!(!groups[4].matches_repo_filter(Some("Fast"), &repos));
    }

    #[test]
    fn deletion_progress_is_visible_even_without_tasks() {
        use egui_kittest::{Harness, kittest::Queryable};

        let harness = Harness::builder()
            .with_context_setup(crate::ui::theme::install_fonts)
            .build_ui(|ui| {
                render_left_rail(
                    ui,
                    &ThemeTokens::dark(),
                    &[],
                    &[],
                    &[],
                    None,
                    &mut SidebarFilter::Active,
                    &mut LeftRailState::default(),
                    ["fix", "docs"].into_iter(),
                    false,
                    false,
                );
            });
        let first = harness.get_by_label("Deleting worktree fix…").rect();
        let second = harness.get_by_label("Deleting worktree docs…").rect();
        assert!(first.bottom() <= second.top());
    }

    #[test]
    fn left_rail_autoclears_stale_repo_filter_and_renders_unread_badges() {
        let repo_a = RepoProfile {
            name: "alpha".into(),
            ..Default::default()
        };
        let repo_b = RepoProfile {
            name: "beta".into(),
            ..Default::default()
        };
        let m1 = Mission {
            title: "Task A".into(),
            repo_id: Some(repo_a.id),
            reports: vec![AgentReport {
                verdict: ReportVerdict::RequestChanges,
                summary: "Needs fix".into(),
                ..Default::default()
            }],
            has_unread_reports: true,
            ..Default::default()
        };
        let m2 = Mission {
            title: "Task B".into(),
            repo_id: Some(repo_b.id),
            ..Default::default()
        };
        let repos = vec![repo_a, repo_b];
        let missions = vec![m1, m2];
        let mut filter = SidebarFilter::Active;
        let mut state = LeftRailState {
            repo_filter: Some("nonexistent-repo".into()),
            ..Default::default()
        };

        let output = egui::Context::default().run_ui(Default::default(), |ui| {
            let tokens = ThemeTokens::dark();
            let _ = render_left_rail(
                ui,
                &tokens,
                &missions,
                &repos,
                &[],
                Some(missions[0].id),
                &mut filter,
                &mut state,
                std::iter::empty(),
                false,
                false,
            );
        });
        output.drop_without_applying_deltas();

        assert_eq!(state.repo_filter, None);
    }
}
