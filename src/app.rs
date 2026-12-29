use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use jiff::{Timestamp, ZonedDateTime};
use egui::{CentralPanel, Color32, Frame, Margin, Pos2};
use uuid::Uuid;

use crate::clipboard;
use crate::compiler::{CompiledMission, compile_mission};
use crate::menu_bar::{FocusMenuBar, FocusMenuBarSnapshot, MenuBarCommand, NoopFocusMenuBar};
use crate::model::{
    AgentReport, FocusChip, Mission, MissionMode, MissionStatus, OpenTarget, OutputTab,
    RepoProfile, ThemeMode, is_mission_group_done_in, is_mission_group_snoozed_at,
};
use crate::notify::{DesktopNotifier, Destination, NoopDesktopNotifier, ReportNotice};
use crate::open_in::WorktreeLaunchContext;
use crate::ports::WorkspacePortHint;
use crate::presets::focus_chips_catalog;
use crate::release_check::ReleaseChecker;
use crate::release_install::{Installer, Progress};
use crate::snooze::{format_wake_summary, is_indefinite_snooze};
use crate::storage::mission_writer::write_mission_file;
use crate::storage::{AppData, DirtyStores, StorageManager};
use crate::ui::command_palette::{CommandPaletteState, PaletteAction, render_command_palette};
use crate::ui::confirm_modal::{
    ConfirmDeleteOutcome, ConfirmDeleteState, DeleteRequest, DeleteTarget,
    render_confirm_delete_modal,
};
use crate::ui::find_in_page::{
    FindInPageState, PageLayerCapture, begin_frame, find_input_id, finish_frame, paint_index,
    render_find_bar,
};
use crate::ui::home::render_home;
use crate::ui::left_rail::{
    FOCUS_SLOT_FIRST_PR_CARD, FOCUS_SLOT_NEW_PR_BTN, LeftRailState, SidebarFilter, render_left_rail,
};
use crate::ui::motion::{
    DURATION_MEDIUM, DURATION_SLOW, ease_out_cubic, motion_enabled, transition_progress,
    with_slide_fade,
};
use crate::ui::new_pr_modal::{NewPrModalOutcome, NewPrModalState, render_new_pr_modal};
use crate::ui::particles::FeedbackEngine;
use crate::ui::ports_config::{PortsConfigState, render_ports_config_with_workspaces};
use crate::ui::simple_repos::{
    FOCUS_SLOT_REPO_NAME, SimpleReposState, make_blank_repo, render_simple_repos,
};
use crate::ui::simple_playbooks::{
    FOCUS_SLOT_PLAYBOOK_NAME, SimplePlaybooksState, make_blank_playbook, render_simple_playbooks,
};
use crate::ui::snooze_modal::{
    CustomSnoozeModalState, CustomSnoozeOutcome, render_custom_snooze_modal,
};
use crate::ui::theme::{
    ThemeTokens, apply_theme, apply_theme_tokens, color_with_alpha, install_fonts,
};
use crate::ui::top_bar::{ReleaseButton, render_top_bar};
use crate::ui::widgets::{
    anchor_focus_to_central_panel, begin_focus_frame, cycle_workspace_focus, request_focus_slot,
    request_form_entry_focus, restore_focus_id, set_focus_region_bounds,
};
use crate::ui::wizard::{
    WizardActions, WizardState, WizardStep, mission_has_step2_plan, render_wizard,
};
use crate::updater::{UpdateMonitor, spawn_update_and_restart};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveApp {
    #[default]
    Home,
    Missions,
    PortsConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainView {
    Wizard(WizardStep),
    Repos,
    Playbooks,
}

impl Default for MainView {
    fn default() -> Self {
        Self::Wizard(WizardStep::Step1Repo)
    }
}

// The focused pane uses the existing app selection and wizard fields so shortcuts
// and commands always target it. Background editors live only for this session.
struct TaskPane {
    step: WizardStep,
    state: WizardState,
    tab: OutputTab,
    preview: Option<(i64, CompiledMission)>,
}

const REPORT_POLL_INTERVAL: Duration = Duration::from_millis(1500);

pub struct ShipDeckApp {
    layout: Option<crate::ui::task_layout::Layout>,
    panes: HashMap<Uuid, TaskPane>,
    // Closing a split pane must not drop a running deletion or its result.
    pending_deletions: Vec<WizardState>,
    pub storage: StorageManager,
    pub data: AppData,
    pub chips_catalog: Vec<FocusChip>,
    pub active_app: ActiveApp,
    pub main_view: MainView,
    return_wizard_step: Option<WizardStep>,
    pub output_tab: OutputTab,
    pub selected_mission_id: Option<Uuid>,
    /// Compiled prompt for the selected mission, only while Missions → Step 3 (`3. Prompt`) is on
    /// screen. Tracks `(mission_id, utc_day_index, compiled)` so midnight rollovers and data
    /// mutations both refresh cleanly while avoiding per-frame recompilation or retention away
    /// from Step 3.
    cached_step3_compiled: Option<(Uuid, i64, CompiledMission)>,
    pub sidebar_filter: SidebarFilter,
    pub left_rail_state: LeftRailState,
    pub wizard_state: WizardState,
    last_draft_sync: Instant,
    pub repos_state: SimpleReposState,
    pub playbooks_state: SimplePlaybooksState,
    pub ports_state: PortsConfigState,
    pub command_palette: CommandPaletteState,
    pub find_in_page: FindInPageState,
    pub confirm_modal: ConfirmDeleteState,
    pub new_pr_modal: NewPrModalState,
    pub custom_snooze_modal: CustomSnoozeModalState,
    pub feedback: FeedbackEngine,
    last_disk_sync: Instant,
    retry_save_at: Option<Instant>,
    known_missions_mtime: Option<SystemTime>,
    last_persisted: AppData,
    dirty: bool,
    last_theme_applied: Option<ThemeMode>,
    current_tokens: ThemeTokens,
    theme_transition_from: Option<ThemeTokens>,
    theme_transition_start: Option<f64>,
    fonts_installed: bool,
    sprint_running: bool,
    sprint_session_active: bool,
    sprint_remaining: Duration,
    sprint_last_tick: Instant,
    focus_menu_bar: Box<dyn FocusMenuBar>,
    desktop_notifier: Box<dyn DesktopNotifier>,
    pub update_monitor: UpdateMonitor,
    release_checker: ReleaseChecker,
    installer: Installer,
}

impl ShipDeckApp {
    pub fn new(storage: StorageManager) -> Self {
        let (mut data, warnings) = match storage.load_or_seed() {
            Ok(res) => res,
            Err(err) => (
                crate::presets::seed_initial_data(),
                vec![format!("Storage fallback active: {err}")],
            ),
        };
        let last_persisted = data.clone();

        let selected_mission_id = data
            .settings
            .selected_mission_id
            .filter(|saved_id| data.missions.iter().any(|m| m.id == *saved_id))
            .or_else(|| {
                data.missions
                    .iter()
                    .find(|m| !is_mission_group_done_in(&data.missions, m.group_key()))
                    .map(|m| m.id)
            });
        data.settings.selected_mission_id = selected_mission_id;

        let initial_step = selected_mission_id
            .and_then(|id| data.missions.iter().find(|m| m.id == id))
            .map(|m| resolve_step_for_mission_with_playbooks(m, &data.playbooks))
            .unwrap_or(WizardStep::Step1Repo);

        let initial_sidebar_filter = match selected_mission_id
            .and_then(|id| data.missions.iter().find(|m| m.id == id))
        {
            Some(sel) => {
                if is_mission_group_done_in(&data.missions, sel.group_key()) {
                    SidebarFilter::Done
                } else {
                    SidebarFilter::Active
                }
            }
            None => SidebarFilter::Active,
        };

        let sprint_mins = data.settings.default_sprint_minutes.max(1);
        let mut feedback = FeedbackEngine::default();
        for warn in warnings {
            feedback.push_toast(warn, Color32::from_rgb(0xF5, 0x9E, 0x0B));
        }

        let repos_state = SimpleReposState::with_selected(data.repos.first().map(|r| r.id));
        let playbooks_state =
            SimplePlaybooksState::with_selected(data.playbooks.first().map(|t| t.id));

        let known_missions_mtime = file_mtime(&storage.missions_index_path());

        let mut left_rail_state = LeftRailState::default();
        if let Some(sel_id) = selected_mission_id
            && data
                .missions
                .iter()
                .find(|m| m.id == sel_id)
                .is_some_and(|m| m.is_snoozed_at(Timestamp::now()))
        {
            left_rail_state.snoozed_section_expanded = true;
        }

        let initial_tokens = ThemeTokens::for_mode(data.settings.theme);
        let mut wizard_state = WizardState::default();
        Self::restore_draft(&data, selected_mission_id, &mut wizard_state);

        Self {
            storage,
            data,
            chips_catalog: focus_chips_catalog(),
            active_app: ActiveApp::Home,
            main_view: MainView::Wizard(initial_step),
            return_wizard_step: None,
            output_tab: OutputTab::OneLiner,
            selected_mission_id,
            cached_step3_compiled: None,
            sidebar_filter: initial_sidebar_filter,
            left_rail_state,
            layout: None,
            panes: HashMap::new(),
            pending_deletions: Vec::new(),
            wizard_state,
            last_draft_sync: Instant::now(),
            repos_state,
            playbooks_state,
            ports_state: PortsConfigState::default(),
            command_palette: CommandPaletteState::default(),
            find_in_page: FindInPageState::default(),
            confirm_modal: ConfirmDeleteState::default(),
            new_pr_modal: NewPrModalState::default(),
            custom_snooze_modal: CustomSnoozeModalState::default(),
            feedback,
            last_disk_sync: Instant::now(),
            retry_save_at: None,
            known_missions_mtime,
            last_persisted,
            dirty: false,
            last_theme_applied: None,
            current_tokens: initial_tokens,
            theme_transition_from: None,
            theme_transition_start: None,
            fonts_installed: false,
            sprint_running: false,
            sprint_session_active: false,
            sprint_remaining: Duration::from_secs(u64::from(sprint_mins) * 60),
            sprint_last_tick: Instant::now(),
            focus_menu_bar: Box::new(NoopFocusMenuBar),
            desktop_notifier: Box::new(NoopDesktopNotifier),
            update_monitor: UpdateMonitor::for_current_process(),
            release_checker: ReleaseChecker::default(),
            installer: Installer::new(),
        }
    }

    pub fn with_focus_menu_bar(mut self, focus_menu_bar: Box<dyn FocusMenuBar>) -> Self {
        self.focus_menu_bar = focus_menu_bar;
        self.sync_focus_menu_bar();
        self
    }

    pub fn with_desktop_notifier(mut self, notifier: Box<dyn DesktopNotifier>) -> Self {
        self.desktop_notifier = notifier;
        self
    }

    pub fn focus_menu_bar_snapshot(&self) -> FocusMenuBarSnapshot {
        let default_minutes = self.data.settings.default_sprint_minutes.max(1);
        if self.sprint_running {
            FocusMenuBarSnapshot::Running {
                remaining_secs: self.sprint_remaining.as_secs(),
                default_minutes,
            }
        } else if !self.sprint_session_active {
            FocusMenuBarSnapshot::Hidden
        } else if self.sprint_remaining.is_zero() {
            FocusMenuBarSnapshot::Done { default_minutes }
        } else {
            FocusMenuBarSnapshot::Paused {
                remaining_secs: self.sprint_remaining.as_secs(),
                default_minutes,
            }
        }
    }

    fn open_notification(&mut self, ctx: &egui::Context, destination: Destination) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        let (id, report) = match destination {
            Destination::App => return,
            Destination::Task(id) => (id, None),
            Destination::Report(id, report) => (id, Some(report)),
        };
        let Some(mission) = self.data.missions.iter().find(|m| m.id == id) else {
            self.feedback
                .push_toast("Task no longer available", self.current_tokens.accent_amber);
            return;
        };
        let step = if report.is_some() {
            WizardStep::Step3Copy
        } else {
            self.resolve_step_for_mission(mission)
        };
        let found = report.filter(|id| mission.reports.iter().any(|r| r.id == *id));
        if report != found {
            self.feedback.push_toast(
                "Report no longer available",
                self.current_tokens.accent_amber,
            );
        }
        // Otherwise task_panes can immediately switch back to the focused editor.
        ctx.memory_mut(|memory| {
            if let Some(old) = memory.focused() {
                memory.surrender_focus(old);
            }
        });
        self.save_current_mission_step();
        self.active_app = ActiveApp::Missions;
        self.set_selected_mission(Some(id));
        self.sync_sidebar_filter_for_mission(id);
        self.return_wizard_step = None;
        self.set_wizard_step(step);
        self.wizard_state.scroll_to_report = found.map(|r| (id, r));
        ctx.request_repaint();
    }

    pub fn tick_background_focus(&mut self, ctx: &egui::Context) {
        let tokens = self.current_tokens;
        while let Some(destination) = self.desktop_notifier.next_click() {
            self.open_notification(ctx, destination);
        }
        self.drain_menu_bar_commands(ctx, &tokens);
        self.tick_sprint_timer(ctx, &tokens);
        self.sync_focus_menu_bar();
        if self.sprint_running {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.installer.progress.is_none()
            && let Some(toast) = self.update_monitor.poll_if_due()
        {
            self.feedback.push_toast(toast, tokens.accent_mint);
            ctx.request_repaint();
        }
        if self.update_monitor.is_enabled() {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
        // eframe runs logic without painting while minimized or occluded.
        // Keep inbox and snooze notifications alive even when no widgets run.
        if ctx.input(|i| i.viewport().visible() == Some(false)) {
            self.poll_external_mission_changes(&tokens, None);
            self.tick_snoozes(ctx, &tokens);
            self.sync_drafts(false);
            if self.dirty {
                self.persist_now(&tokens, None);
            }
        }
        // The visible UI runs tick_snoozes before painting the sidebar. Keep
        // polling reports even on an idle desktop without an update monitor.
        ctx.request_repaint_after(REPORT_POLL_INTERVAL);
    }

    pub fn compiled_selected(&self) -> Option<CompiledMission> {
        self.compile_task(self.selected_mission_id?)
    }

    fn compile_task(&self, m_id: Uuid) -> Option<CompiledMission> {
        let mission = self.data.missions.iter().find(|m| m.id == m_id)?;
        let repo = mission.resolve_repo(&self.data.repos);
        let playbook = mission.resolve_playbook(&self.data.playbooks);
        let missions_dir = self.storage.missions_dir(&self.data.settings);
        let report_inbox_dir = self.storage.report_inbox_dir();
        Some(compile_mission(
            mission,
            repo,
            playbook,
            &self.chips_catalog,
            &missions_dir,
            &report_inbox_dir,
            Timestamp::now(),
        ))
    }

    /// True while Missions → Step 3 (`3. Prompt`) is the active view.
    fn is_on_step3(&self) -> bool {
        self.active_app == ActiveApp::Missions
            && self.main_view == MainView::Wizard(WizardStep::Step3Copy)
    }

    /// Ensures the Step 3 preview uses an up-to-date compiled prompt without recompiling it on
    /// every frame. The cache lives only while Missions → `Step3Copy` is the active view and is
    /// rebuilt whenever the selected mission changes, the UTC date rolls over, or any data
    /// mutation flagged `dirty`.
    fn sync_step3_compiled_cache(&mut self) {
        if !self.is_on_step3() {
            self.cached_step3_compiled = None;
            return;
        }

        let today_utc_day = Timestamp::now().as_second().div_euclid(86_400);
        let cache_matches = self
            .cached_step3_compiled
            .as_ref()
            .is_some_and(|(id, day, _)| {
                Some(*id) == self.selected_mission_id && *day == today_utc_day
            });
        if self.dirty || !cache_matches {
            self.cached_step3_compiled = self
                .selected_mission_id
                .zip(self.compiled_selected())
                .map(|(id, compiled)| (id, today_utc_day, compiled));
        }
    }

    /// Releases the compiled prompt strings as soon as the user leaves Step 3 (other steps,
    /// Repos, Playbooks, Apps, PortsConfig), so they are never retained while out of view.
    /// Also drops them when something mutated app data this frame and requests one repaint so
    /// an in-view Step 3 edit refreshes immediately on the next pass.
    fn invalidate_step3_compiled_cache(&mut self, ctx: &egui::Context) {
        if self.dirty
            || !matches!(self.main_view, MainView::Wizard(_))
            || self.active_app != ActiveApp::Missions
        {
            for other in self.panes.values_mut() {
                if other.preview.take().is_some() {
                    ctx.request_repaint();
                }
            }
        }
        if !self.is_on_step3() {
            self.cached_step3_compiled = None;
        } else if self.dirty && self.cached_step3_compiled.take().is_some() {
            ctx.request_repaint();
        }
    }

    pub fn render_ui(&mut self, ctx: &egui::Context) {
        let mut root_ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("shipdeck_root_ui"),
            egui::UiBuilder::new().max_rect(ctx.content_rect()),
        );
        self.render_in_ui(&mut root_ui);
    }

    pub fn render_in_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        crate::ui::rich_editor::set_reference_image_root(&ctx, self.storage.root_dir());
        if !self.fonts_installed {
            install_fonts(&ctx);
            self.fonts_installed = true;
        }
        let target_mode = self.data.settings.theme;
        let target_tokens = ThemeTokens::for_mode(target_mode);
        let tokens = if self.last_theme_applied != Some(target_mode) {
            let had_prev = self.last_theme_applied.is_some();
            self.last_theme_applied = Some(target_mode);
            if had_prev && motion_enabled(&ctx) {
                self.theme_transition_from = Some(self.current_tokens);
                self.theme_transition_start = Some(ctx.input(|i| i.time));
                apply_theme_tokens(&ctx, target_mode, &self.current_tokens);
                ctx.request_repaint();
                self.current_tokens
            } else {
                self.theme_transition_from = None;
                self.theme_transition_start = None;
                let applied = apply_theme(&ctx, target_mode);
                self.current_tokens = applied;
                applied
            }
        } else if let (Some(from_tokens), Some(start_t)) =
            (self.theme_transition_from, self.theme_transition_start)
        {
            if !motion_enabled(&ctx) {
                self.theme_transition_from = None;
                self.theme_transition_start = None;
                let applied = apply_theme(&ctx, target_mode);
                self.current_tokens = applied;
                applied
            } else {
                let now = ctx.input(|i| i.time);
                let u = (((now - start_t) as f32) / DURATION_SLOW).clamp(0.0, 1.0);
                let blended = ThemeTokens::lerp(&from_tokens, &target_tokens, ease_out_cubic(u));
                apply_theme_tokens(&ctx, target_mode, &blended);
                self.current_tokens = blended;
                if u >= 1.0 {
                    self.theme_transition_from = None;
                    self.theme_transition_start = None;
                } else {
                    ctx.request_repaint();
                }
                blended
            }
        } else {
            self.current_tokens = target_tokens;
            target_tokens
        };

        self.poll_external_mission_changes(&tokens, self.viewed_report_task());
        if self.installer.progress.is_none()
            && let Some(toast) = self.update_monitor.poll_if_due()
        {
            self.feedback.push_toast(toast, tokens.accent_mint);
        }
        if let Some((msg, col)) = self.ports_state.poll_worker(&tokens) {
            self.feedback.push_toast(msg, col);
        }
        let panes = std::iter::once((&mut self.wizard_state, self.selected_mission_id)).chain(
            self.panes
                .iter_mut()
                .map(|(id, p)| (&mut p.state, Some(*id))),
        );
        let mut completed_deletions = Vec::new();
        let detached = self.pending_deletions.iter_mut().map(|state| (state, None));
        for (state, id) in panes.chain(detached) {
            let deleting = state.deleting_worktree().is_some();
            let (dirty, toasts) = state.poll_worktree_workers(&mut self.data.missions, id, &tokens);
            if deleting && dirty {
                completed_deletions.push(id);
            }
            self.dirty |= dirty;
            for (msg, col) in toasts {
                self.feedback.push_toast(msg, col);
            }
        }
        // The worker refreshed its own inspection. Other panes may still list the worktree.
        for owner in completed_deletions {
            if owner != self.selected_mission_id {
                self.wizard_state.invalidate_attached_git_cache();
            }
            for (id, pane) in &mut self.panes {
                if Some(*id) != owner {
                    pane.state.invalidate_attached_git_cache();
                }
            }
        }
        self.pending_deletions.retain(WizardState::is_wt_mutating);
        self.drain_menu_bar_commands(&ctx, &tokens);
        self.tick_sprint_timer(&ctx, &tokens);
        self.sync_focus_menu_bar();
        self.handle_global_shortcuts(&ctx, &tokens);
        begin_focus_frame(
            &ctx,
            self.command_palette.is_open
                || self.confirm_modal.is_open()
                || self.new_pr_modal.is_open()
                || self.custom_snooze_modal.is_open()
                || self.left_rail_state.is_menu_open()
                || self.left_rail_state.is_snooze_menu_open()
                || self.wizard_state.is_wt_menu_open()
                || self.wizard_state.is_open_in_menu_open(),
        );

        // Find-in-Page per-pass bookkeeping: publish scan intent + registries
        // before any page panels render, and remember the page signature so
        // query/page/viewport changes invalidate the match list.
        let find_page_sig = self.find_page_signature();
        begin_frame(&ctx, &mut self.find_in_page, find_page_sig, self.dirty);

        // Capture the paint shape ranges of the searchable page regions so
        // Find-in-Page only ever searches the left rail + central panel —
        // never the TopBar, the find bar itself, modals, or toasts.
        let page_layer_id = ui.layer_id();

        let prev_active_app = self.active_app;
        let prev_main_view = self.main_view;

        let top_actions = render_top_bar(
            ui,
            &tokens,
            self.active_app,
            self.data.settings.theme,
            self.sprint_remaining.as_secs(),
            self.sprint_running,
            self.sprint_session_active,
            self.data.settings.default_sprint_minutes,
            self.update_monitor.available(),
            self.release_button(),
        );
        self.apply_top_bar_actions(&ctx, top_actions, &tokens);

        let rail_shape_start = paint_index(&ctx, page_layer_id);

        // Wake expired snoozes before the sidebar renders so they reappear immediately.
        self.tick_snoozes(&ctx, &tokens);

        if self.active_app == ActiveApp::Missions {
            let mut deletions: Vec<_> = self
                .active_deletions()
                .map(|(_, label)| label.to_owned())
                .collect();
            deletions.sort_unstable();
            let left_actions = render_left_rail(
                ui,
                &tokens,
                &self.data.missions,
                &self.data.repos,
                &self.data.playbooks,
                self.selected_mission_id,
                &mut self.sidebar_filter,
                &mut self.left_rail_state,
                deletions.iter().map(String::as_str),
                self.main_view == MainView::Repos,
                self.main_view == MainView::Playbooks,
            );
            self.apply_left_rail_actions(&ctx, left_actions, &tokens);
        } else {
            set_focus_region_bounds(&ctx, None, Some(0.0));
        }

        let rail_shape_end = paint_index(&ctx, page_layer_id);
        let central_shape_start = rail_shape_end;

        let view_group_key = match self.active_app {
            ActiveApp::Home => 100u64,
            ActiveApp::PortsConfig => 200u64,
            ActiveApp::Missions => match self.main_view {
                MainView::Wizard(_) => 0u64,
                MainView::Repos => 1u64,
                MainView::Playbooks => 2u64,
            },
        };
        let view_transition_t = transition_progress(
            &ctx,
            egui::Id::unique("central_view_group_transition"),
            view_group_key,
            DURATION_MEDIUM,
        );

        let max_col_width = match self.active_app {
            ActiveApp::Home => 820.0,
            ActiveApp::Missions
                if self.layout.is_some() && matches!(self.main_view, MainView::Wizard(_)) =>
            {
                f32::INFINITY
            }
            ActiveApp::Missions | ActiveApp::PortsConfig => 760.0,
        };

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(tokens.bg_canvas)
                    .inner_margin(Margin::symmetric(24, 18)),
            )
            .show(ui, |ui| {
                // Centered single-focus column (full panel height)
                let avail_rect = ui.available_rect_before_wrap();
                let target_w = avail_rect.width().min(max_col_width);
                let side_pad = ((avail_rect.width() - target_w) * 0.5).max(0.0);
                let centered_rect = egui::Rect::from_min_size(
                    egui::Pos2::new(avail_rect.left() + side_pad, avail_rect.top()),
                    egui::vec2(target_w, avail_rect.height()),
                );

                ui.allocate_rect(avail_rect, egui::Sense::empty());
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(centered_rect)
                        .layout(egui::Layout::top_down(egui::Align::LEFT)),
                    |ui| {
                        ui.set_width(target_w);
                        with_slide_fade(ui, view_transition_t, egui::vec2(0.0, 12.0), |ui| {
                            match self.active_app {
                                ActiveApp::Home => {
                                    let h_actions = render_home(ui, &tokens);
                                    if h_actions.open_missions {
                                        self.active_app = ActiveApp::Missions;
                                        if self.is_on_step3()
                                            && let Some(m_id) = self.selected_mission_id
                                        {
                                            self.clear_unread_reports_for_mission(m_id);
                                        }
                                        request_form_entry_focus(&ctx);
                                    }
                                    if h_actions.open_ports_config {
                                        self.active_app = ActiveApp::PortsConfig;
                                        request_form_entry_focus(&ctx);
                                    }
                                }
                                ActiveApp::PortsConfig => {
                                    let workspace_hints = self.collect_workspace_port_hints();
                                    let p_actions = render_ports_config_with_workspaces(
                                        ui,
                                        &tokens,
                                        &mut self.ports_state,
                                        &workspace_hints,
                                    );
                                    if let Some((msg, col)) = p_actions.toast {
                                        self.feedback.push_toast(msg, col);
                                    }
                                    if let Some((port, pid)) = p_actions.kill_port {
                                        self.ports_state.start_kill_listener(&ctx, port, pid);
                                    }
                                    if p_actions.back_to_home {
                                        self.active_app = ActiveApp::Home;
                                        request_form_entry_focus(&ctx);
                                    }
                                }
                                ActiveApp::Missions => match self.main_view {
                                    MainView::Wizard(step) => {
                                        let (step, w_actions) = self.task_panes(ui, &tokens, step);
                                        if w_actions.dirty {
                                            self.dirty = true;
                                        }
                                        if let Some((msg, col)) = w_actions.toast {
                                            self.feedback.push_toast(msg, col);
                                        }
                                        if let Some(next_step) = w_actions.next_step {
                                            self.set_wizard_step(next_step);
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(target_id) = w_actions.open_target_selected {
                                            if self.data.settings.last_open_target_id.as_deref()
                                                != Some(target_id.as_str())
                                            {
                                                self.data.settings.last_open_target_id =
                                                    Some(target_id);
                                            }
                                            self.dirty = true;
                                        }
                                        if let Some((target, launch_ctx, origin)) =
                                            w_actions.copy_and_open_target
                                        {
                                            self.action_copy_and_open(
                                                &ctx,
                                                &tokens,
                                                target,
                                                launch_ctx,
                                                Some(origin),
                                            );
                                        }
                                        if let Some(origin) = w_actions.copy_prompt_and_write {
                                            self.action_copy_prompt_and_write(
                                                &ctx,
                                                &tokens,
                                                Some(origin),
                                            );
                                        }
                                        if let Some(origin) = w_actions.copy_full_prompt {
                                            self.action_copy_full_prompt(
                                                &ctx,
                                                &tokens,
                                                Some(origin),
                                            );
                                        }
                                        if w_actions.copy_file_path
                                            && let Some(brief) =
                                                self.write_selected_brief(&ctx, &tokens)
                                        {
                                            self.copy_text_safe(
                                                &ctx,
                                                &brief.mission_file_path.display().to_string(),
                                            );
                                            self.feedback.push_toast(
                                                "Brief saved, path copied",
                                                tokens.accent_sky,
                                            );
                                        }
                                        if let Some(txt) = w_actions.copy_text {
                                            self.copy_text_safe(&ctx, &txt);
                                        }
                                        if let Some(origin) = w_actions.toggle_done {
                                            self.action_toggle_done(&ctx, &tokens, Some(origin));
                                        }
                                        if w_actions.start_next_pr {
                                            self.open_new_pr_modal(&ctx, None);
                                        }
                                        if w_actions.open_repos {
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Repos;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if w_actions.open_playbooks {
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Playbooks;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if w_actions.create_new_playbook {
                                            let playbook = make_blank_playbook();
                                            let new_id = playbook.id;
                                            self.data.playbooks.push(playbook);
                                            if let Some(m_id) = self.selected_mission_id
                                                && let Some(m) = self
                                                    .data
                                                    .missions
                                                    .iter_mut()
                                                    .find(|m| m.id == m_id)
                                                && !m.is_fast_mode()
                                            {
                                                m.playbook_id = Some(new_id);
                                            }
                                            self.playbooks_state.selected_playbook_id =
                                                Some(new_id);
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Playbooks;
                                            request_focus_slot(&ctx, FOCUS_SLOT_PLAYBOOK_NAME);
                                            self.dirty = true;
                                            self.feedback.push_toast(
                                                "Created playbook",
                                                tokens.accent_mint,
                                            );
                                        }
                                        if let Some((mission_id, report_id, selected_indices)) =
                                            w_actions.create_fix_pass_from_report_selection
                                        {
                                            if self
                                                .start_fix_pass_from_report_selection(
                                                    mission_id,
                                                    report_id,
                                                    &selected_indices,
                                                    &tokens,
                                                )
                                                .is_some()
                                            {
                                                request_form_entry_focus(&ctx);
                                            }
                                        } else if let Some((mission_id, report_id)) =
                                            w_actions.create_fix_pass_from_report
                                            && self
                                                .start_fix_pass_from_report(
                                                    mission_id, report_id, &tokens,
                                                )
                                                .is_some()
                                        {
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(playbook_id) = w_actions.edit_playbook {
                                            self.playbooks_state.selected_playbook_id =
                                                Some(playbook_id);
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Playbooks;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(req) = w_actions.request_delete {
                                            self.confirm_modal.open(req);
                                        }
                                    }
                                    MainView::Repos => {
                                        let r_actions = render_simple_repos(
                                            ui,
                                            &tokens,
                                            &mut self.data,
                                            &mut self.repos_state,
                                        );
                                        if r_actions.dirty {
                                            self.dirty = true;
                                        }
                                        if let Some((msg, col)) = r_actions.toast {
                                            self.feedback.push_toast(msg, col);
                                        }
                                        if let Some((origin, palette)) = r_actions.burst {
                                            self.feedback.spawn_burst(origin, &palette, 22);
                                        }
                                        if let Some(txt) = r_actions.copy_text {
                                            self.copy_text_safe(&ctx, &txt);
                                        }
                                        if r_actions.back_to_pr {
                                            self.return_to_active_pr_wizard();
                                            request_form_entry_focus(&ctx);
                                        }
                                        if r_actions.open_playbooks {
                                            self.main_view = MainView::Playbooks;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(repo_id) = r_actions.create_playbook_for_repo {
                                            let playbook = make_blank_playbook();
                                            let new_id = playbook.id;
                                            self.data.playbooks.push(playbook);
                                            if let Some(r) = self
                                                .data
                                                .repos
                                                .iter_mut()
                                                .find(|r| r.id == repo_id)
                                            {
                                                r.default_playbook_id = Some(new_id);
                                            }
                                            self.playbooks_state.selected_playbook_id =
                                                Some(new_id);
                                            self.main_view = MainView::Playbooks;
                                            request_focus_slot(&ctx, FOCUS_SLOT_PLAYBOOK_NAME);
                                            self.dirty = true;
                                            self.feedback.push_toast(
                                                "Playbook created & linked to repo",
                                                tokens.accent_mint,
                                            );
                                        }
                                        if let Some(req) = r_actions.request_delete {
                                            self.confirm_modal.open(req);
                                        }
                                    }
                                    MainView::Playbooks => {
                                        let t_actions = render_simple_playbooks(
                                            ui,
                                            &tokens,
                                            &mut self.data,
                                            &mut self.playbooks_state,
                                        );
                                        if t_actions.dirty {
                                            self.dirty = true;
                                        }
                                        if let Some((msg, col)) = t_actions.toast {
                                            self.feedback.push_toast(msg, col);
                                        }
                                        if let Some(text) = t_actions.copy_text {
                                            self.copy_text_safe(&ctx, &text);
                                        }
                                        if t_actions.back_to_pr {
                                            self.return_to_active_pr_wizard();
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(req) = t_actions.request_delete {
                                            self.confirm_modal.open(req);
                                        }
                                    }
                                },
                            }
                        });
                    },
                );
            });

        let central_shape_end = paint_index(&ctx, page_layer_id);

        if let Some(palette_action) = render_command_palette(
            &ctx,
            &tokens,
            &mut self.command_palette,
            &self.data,
            self.update_monitor
                .available()
                .filter(|_| !self.installer.busy()),
        ) {
            self.apply_palette_action(&ctx, palette_action, &tokens);
        }

        if let Some(ConfirmDeleteOutcome::Confirmed(target)) =
            render_confirm_delete_modal(&ctx, &tokens, &mut self.confirm_modal)
        {
            self.execute_delete(&ctx, target, &tokens);
        }

        if let Some(NewPrModalOutcome::Create(mode)) =
            render_new_pr_modal(&ctx, &tokens, &mut self.new_pr_modal)
        {
            self.create_new_pr_review_with_mode(mode, &tokens);
            request_form_entry_focus(&ctx);
        }

        if let Some(CustomSnoozeOutcome::Confirmed {
            mission_id,
            snoozed_until,
        }) = render_custom_snooze_modal(&ctx, &tokens, &mut self.custom_snooze_modal)
        {
            self.snooze_mission(&ctx, mission_id, snoozed_until, &tokens);
        }

        self.handle_drag_and_drop(&ctx, &tokens);

        if self.active_app != prev_active_app || self.main_view != prev_main_view {
            anchor_focus_to_central_panel(&ctx);
        }

        self.feedback.tick_and_render(&ctx, &tokens);

        self.invalidate_step3_compiled_cache(&ctx);

        // Find-in-Page: render the floating bar (Foreground layer, never
        // searched), then discover/highlight matches in the page layers.
        render_find_bar(&ctx, &tokens, &mut self.find_in_page);
        finish_frame(
            &ctx,
            &tokens,
            &mut self.find_in_page,
            find_page_sig,
            &PageLayerCapture {
                layer_id: page_layer_id,
                central: (central_shape_start, central_shape_end),
                rail: if self.active_app == ActiveApp::Missions {
                    Some((rail_shape_start, rail_shape_end))
                } else {
                    None
                },
            },
        );

        self.sync_drafts(false);
        if self.dirty {
            if self.find_in_page.is_open && !self.find_in_page.query.is_empty() {
                self.find_in_page.mark_needs_scan();
                ctx.request_repaint();
            }
            self.persist_now(&tokens, self.viewed_report_task());
        }
    }

    /// Cheap signature of the currently visible page; Find-in-Page rescans
    /// whenever this changes.
    fn find_page_signature(&self) -> u64 {
        let view = match self.main_view {
            MainView::Wizard(step) => (step.number() as u64) + 1,
            MainView::Repos => 100,
            MainView::Playbooks => 200,
        };
        let app = match self.active_app {
            ActiveApp::Home => 0u64,
            ActiveApp::Missions => 1,
            ActiveApp::PortsConfig => 2,
        };
        let mission = self
            .selected_mission_id
            .map(|id| id.as_u64_pair().0)
            .unwrap_or(0);
        let tab = match self.output_tab {
            OutputTab::OneLiner => 0u64,
            OutputTab::FullPrompt => 1,
            OutputTab::MissionMarkdown => 2,
        };
        let filter = match self.sidebar_filter {
            SidebarFilter::Active => 0u64,
            SidebarFilter::Done => 1,
            SidebarFilter::All => 2,
        };
        let repo = self
            .repos_state
            .selected_repo_id
            .map(|id| id.as_u64_pair().0)
            .unwrap_or(0);
        let playbook = self
            .playbooks_state
            .selected_playbook_id
            .map(|id| id.as_u64_pair().0)
            .unwrap_or(0);
        let flags = u64::from(self.repos_state.advanced_open)
            | (u64::from(self.left_rail_state.snoozed_section_expanded) << 1)
            | (u64::from(self.ports_state.validation_error.is_some()) << 2)
            | (u64::from(self.ports_state.busy_port.unwrap_or(0)) << 4)
            | ((self.ports_state.history.len() as u64) << 20);
        app.rotate_left(3)
            ^ view.rotate_left(9)
            ^ mission.rotate_left(21)
            ^ tab.rotate_left(33)
            ^ filter.rotate_left(37)
            ^ repo.rotate_left(41)
            ^ playbook.rotate_left(49)
            ^ flags.rotate_left(55)
    }

    fn clear_unread_reports_for_mission(&mut self, mission_id: Uuid) -> bool {
        if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == mission_id)
            && m.has_unread_reports
        {
            self.wizard_state.scroll_to_report = m.latest_report().map(|r| (mission_id, r.id));
            m.has_unread_reports = false;
            self.dirty = true;
            return true;
        }
        false
    }

    fn open_split(&mut self, id: Uuid) {
        let Some(current) = self.selected_mission_id else {
            return;
        };
        if current == id {
            return;
        }
        let Some(target) = self.data.missions.iter().find(|m| m.id == id) else {
            return;
        };
        let had_unread = target.has_unread_reports;
        let next = if had_unread {
            WizardStep::Step3Copy
        } else {
            self.resolve_step_for_mission(target)
        };
        if !matches!(self.main_view, MainView::Wizard(_)) {
            self.return_to_active_pr_wizard();
        }
        self.save_current_mission_step();
        self.wizard_state.close_open_in_menu();
        self.wizard_state.close_wt_menu();
        if self.panes.contains_key(&id) {
            self.focus_pane(id);
            if had_unread {
                self.set_wizard_step(WizardStep::Step3Copy);
            }
            return;
        }
        let MainView::Wizard(step) = self.main_view else {
            return;
        };
        self.layout
            .get_or_insert_with(|| crate::ui::task_layout::Layout::new(current))
            .add(current, id);
        self.panes.insert(
            current,
            TaskPane {
                step,
                state: std::mem::take(&mut self.wizard_state),
                tab: std::mem::replace(&mut self.output_tab, OutputTab::OneLiner),
                preview: None,
            },
        );
        self.selected_mission_id = None;
        self.set_selected_mission(Some(id));
        self.set_wizard_step(next);
    }

    fn focus_pane(&mut self, id: Uuid) {
        let Some(mut other) = self.panes.remove(&id) else {
            return;
        };
        let current = self
            .selected_mission_id
            .replace(id)
            .expect("split has a selected task");
        std::mem::swap(&mut self.wizard_state, &mut other.state);
        std::mem::swap(&mut self.output_tab, &mut other.tab);
        if let MainView::Wizard(step) = &mut self.main_view {
            std::mem::swap(step, &mut other.step);
        } else {
            other.step = self
                .return_wizard_step
                .replace(other.step)
                .unwrap_or_default();
        }
        other.state.close_open_in_menu();
        other.state.close_wt_menu();
        other.preview = None;
        self.panes.insert(current, other);
        self.data.settings.selected_mission_id = Some(id);
        self.cached_step3_compiled = None;
        if self.main_view == MainView::Wizard(WizardStep::Step3Copy) {
            self.clear_unread_reports_for_mission(id);
        }
        self.dirty = true;
    }

    fn close_pane(&mut self, id: Uuid) {
        if self.selected_mission_id == Some(id) {
            let Some(next) = self.layout.as_ref().and_then(|tree| tree.neighbor(id)) else {
                return;
            };
            self.save_current_mission_step();
            self.save_selected_task_draft();
            self.focus_pane(next);
        } else if let Some(other) = self.panes.get_mut(&id) {
            self.dirty |= Self::store_draft(&mut self.data, id, &other.state);
        }
        if let Some(pane) = self.panes.remove(&id)
            && pane.state.deleting_worktree().is_some()
        {
            self.pending_deletions.push(pane.state);
        }
        if self.panes.is_empty() {
            self.layout = None;
        } else if let Some(tree) = &mut self.layout {
            tree.remove(id);
        }
    }

    fn reconcile_split(&mut self) {
        if self.layout.is_none() {
            return;
        }
        let missing: Vec<_> = self
            .panes
            .keys()
            .copied()
            .chain(self.selected_mission_id)
            .filter(|id| !self.data.missions.iter().any(|m| m.id == *id))
            .collect();
        for id in missing {
            self.close_pane(id);
        }
    }

    fn render_selected_task(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &ThemeTokens,
        step: WizardStep,
    ) -> WizardActions {
        if step == WizardStep::Step3Copy && let Some(id) = self.selected_mission_id {
            self.clear_unread_reports_for_mission(id);
        }
        self.sync_step3_compiled_cache();
        render_wizard(
            ui,
            tokens,
            step,
            &mut self.data,
            self.selected_mission_id,
            &self.chips_catalog,
            &mut self.output_tab,
            self.cached_step3_compiled.as_ref().map(|c| &c.2),
            &mut self.wizard_state,
            self.layout.is_some(),
        )
    }

    fn task_panes(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &ThemeTokens,
        step: WizardStep,
    ) -> (WizardStep, WizardActions) {
        if self.layout.is_none() {
            return (step, self.render_selected_task(ui, tokens, step));
        }
        let available = ui.available_size();
        egui::ScrollArea::both()
            .id_salt("split_workspace")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let panes = self.layout.as_mut().unwrap().arrange(ui, tokens, available);
                // Native file drops need not send a pointer press. Route the drop to
                // the pane under the cursor before dispatching it to the selected task.
                let dropping = self.accepts_task_drops() && ui.input(|i| !i.raw.dropped_files.is_empty());
                let (pressed, pointer_active) = ui.input(|i| {
                    let pressed = i.pointer.any_pressed() || dropping;
                    (
                        pressed,
                        pressed || i.pointer.any_down() || i.pointer.any_released(),
                    )
                });
                // The old widget can keep keyboard focus until the click is
                // released. Do not let it select its pane before the target
                // widget gets to handle that release.
                let focused = if !pointer_active && ui.ctx().dragged_id().is_none() {
                    ui.memory(|m| m.focused())
                        .and_then(|id| ui.ctx().read_response(id))
                } else {
                    None
                };
                for &(id, rect) in &panes {
                    if (pressed && ui.rect_contains_pointer(rect))
                        || focused.as_ref().is_some_and(|r| {
                            r.layer_id == ui.layer_id() && rect.contains(r.rect.center())
                        })
                    {
                        if dropping && self.selected_mission_id != Some(id) {
                            ui.memory_mut(|memory| {
                                if let Some(old) = memory.focused() {
                                    memory.surrender_focus(old);
                                }
                            });
                        }
                        self.focus_pane(id);
                        break;
                    }
                }
                let MainView::Wizard(step) = self.main_view else {
                    unreachable!()
                };
                let active = self.selected_mission_id.unwrap();
                let mut close = None;
                let mut actions = None;
                // The focused editor gets first claim on pending form focus.
                for &(id, rect) in panes
                    .iter()
                    .filter(|(id, _)| *id == active)
                    .chain(panes.iter().filter(|(id, _)| *id != active))
                {
                    let mut pane = ui.new_child(
                        egui::UiBuilder::new()
                            .scope_id(egui::Id::unique(("task_pane", id)))
                            .max_rect(rect),
                    );
                    pane.shrink_clip_rect(rect);
                    let title = self
                        .data
                        .missions
                        .iter()
                        .find(|m| m.id == id)
                        .unwrap()
                        .display_label(&self.data.playbooks, "New Task");
                    if crate::ui::task_layout::header(&mut pane, tokens, id, &title, id == active) {
                        close = Some(id);
                    }
                    if id == active {
                        actions = Some(self.render_selected_task(&mut pane, tokens, step));
                    } else {
                        self.render_background_task(&mut pane, tokens, id);
                    }
                }
                self.layout.as_mut().unwrap().dock(ui, tokens, &panes);
                if let Some(id) = close {
                    self.close_pane(id);
                }
                (step, actions.unwrap())
            })
            .inner
    }

    fn render_background_task(&mut self, pane: &mut egui::Ui, tokens: &ThemeTokens, id: Uuid) {
        let other = &self.panes[&id];
        let day = Timestamp::now().as_second().div_euclid(86_400);
        if other.step == WizardStep::Step3Copy
            && (self.dirty || other.preview.as_ref().is_none_or(|(d, _)| *d != day))
        {
            let preview = self.compile_task(id).map(|prompt| (day, prompt));
            self.panes.get_mut(&id).unwrap().preview = preview;
        }
        let other = self.panes.get_mut(&id).unwrap();
        let background = render_wizard(
            pane,
            tokens,
            other.step,
            &mut self.data,
            Some(id),
            &self.chips_catalog,
            &mut other.tab,
            other.preview.as_ref().map(|(_, prompt)| prompt),
            &mut other.state,
            true,
        );
        self.dirty |= background.dirty;
        if let Some((msg, color)) = background.toast {
            self.feedback.push_toast(msg, color);
        }
    }

    fn set_selected_mission(&mut self, id: Option<Uuid>) {
        if let Some(id) = id
            && self.panes.contains_key(&id)
        {
            self.focus_pane(id);
            return;
        }
        if id.is_none()
            && let Some(current) = self.selected_mission_id
            && self.layout.is_some()
        {
            self.close_pane(current);
            return;
        }
        if self.selected_mission_id != id {
            if let (Some(layout), Some(current), Some(next)) =
                (&mut self.layout, self.selected_mission_id, id)
            {
                layout.replace(current, next);
            }
            self.save_selected_task_draft();
            self.cached_step3_compiled = None;
            Self::restore_draft(&self.data, id, &mut self.wizard_state);
        }
        self.selected_mission_id = id;
        if self.data.settings.selected_mission_id != id {
            self.data.settings.selected_mission_id = id;
            self.dirty = true;
        }
    }

    fn save_selected_task_draft(&mut self) {
        if let Some(id) = self.selected_mission_id {
            self.dirty |= Self::store_draft(&mut self.data, id, &self.wizard_state);
        }
    }

    fn store_draft(data: &mut AppData, id: Uuid, state: &WizardState) -> bool {
        let Some(mission) = data.missions.iter().find(|m| m.id == id) else {
            return false;
        };
        let drafts = &mut data.settings.task_drafts;
        let draft = state.task_draft(mission);
        if draft == Default::default() {
            drafts.remove(&id).is_some()
        } else if drafts.get(&id) == Some(&draft) {
            false
        } else {
            drafts.insert(id, draft);
            true
        }
    }

    fn restore_draft(data: &AppData, id: Option<Uuid>, state: &mut WizardState) {
        let mission = id.and_then(|id| data.missions.iter().find(|m| m.id == id));
        let draft = mission.and_then(|m| data.settings.task_drafts.get(&m.id));
        state.restore_task_draft(mission, draft.cloned().unwrap_or_default());
    }

    fn sync_drafts(&mut self, force: bool) {
        // Checkpoint at most once per second while typing. Commit changes,
        // task switches and clean exits flush immediately.
        if !force && !self.dirty && self.last_draft_sync.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_draft_sync = Instant::now();
        self.save_selected_task_draft();
        for (&id, pane) in &self.panes {
            self.dirty |= Self::store_draft(&mut self.data, id, &pane.state);
        }
    }

    fn prune_task_drafts(&mut self) {
        let drafts = &mut self.data.settings.task_drafts;
        if !drafts.is_empty() {
            let live: HashSet<Uuid> = self.data.missions.iter().map(|m| m.id).collect();
            let len = drafts.len();
            drafts.retain(|id, _| live.contains(id));
            self.dirty |= drafts.len() != len;
        }
    }

    fn require_saved_plan_draft(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) -> bool {
        let Some(mission) = self
            .data
            .missions
            .iter()
            .find(|m| Some(m.id) == self.selected_mission_id)
        else {
            return false;
        };
        let Some(reason) = self
            .wizard_state
            .plan_lock_reason(mission, &self.data.playbooks)
        else {
            return true;
        };
        self.active_app = ActiveApp::Missions;
        self.return_wizard_step = None;
        self.set_wizard_step(WizardStep::Step2Checks);
        if !self.wizard_state.has_plan_edit() {
            request_form_entry_focus(ctx);
        }
        self.feedback.push_toast(reason, tokens.accent_amber);
        false
    }

    fn sync_sidebar_filter_for_mission(&mut self, id: Uuid) {
        if let Some(m) = self.data.missions.iter().find(|m| m.id == id) {
            let group_key = m.group_key();
            let group_done = is_mission_group_done_in(&self.data.missions, group_key);
            self.left_rail_state.expand_series(group_key);
            match (self.sidebar_filter, group_done) {
                (SidebarFilter::Active, true) => self.sidebar_filter = SidebarFilter::Done,
                (SidebarFilter::Done, false) => self.sidebar_filter = SidebarFilter::Active,
                _ => {}
            }
        }
    }

    fn set_wizard_step(&mut self, step: WizardStep) {
        self.main_view = MainView::Wizard(step);
        if let Some(m_id) = self.selected_mission_id
            && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
        {
            if m.last_step != Some(step) {
                m.last_step = Some(step);
                self.dirty = true;
            }
            if step == WizardStep::Step3Copy {
                self.clear_unread_reports_for_mission(m_id);
            }
        }
    }

    fn save_current_mission_step(&mut self) {
        if let (Some(m_id), MainView::Wizard(cur_step)) = (self.selected_mission_id, self.main_view)
            && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
            && m.last_step != Some(cur_step)
        {
            m.last_step = Some(cur_step);
            self.dirty = true;
        }
    }

    fn resolve_step_for_mission(&self, mission: &Mission) -> WizardStep {
        resolve_step_for_mission_with_playbooks(mission, &self.data.playbooks)
    }

    fn return_to_active_pr_wizard(&mut self) {
        let step = self.return_wizard_step.take().unwrap_or_else(|| {
            self.selected_mission_id
                .and_then(|id| self.data.missions.iter().find(|m| m.id == id))
                .map(|m| self.resolve_step_for_mission(m))
                .unwrap_or(WizardStep::Step1Repo)
        });
        let step = if step == WizardStep::Step3Copy
            && let Some(m_id) = self.selected_mission_id
            && let Some(m) = self.data.missions.iter().find(|m| m.id == m_id)
            && !matches!(m.status, MissionStatus::Dispatched | MissionStatus::Done)
            && !mission_has_step2_plan(m, &self.data.playbooks)
        {
            WizardStep::Step2Checks
        } else {
            step
        };
        self.main_view = MainView::Wizard(step);
        if step == WizardStep::Step3Copy
            && let Some(m_id) = self.selected_mission_id
        {
            self.clear_unread_reports_for_mission(m_id);
        }
    }

    fn apply_top_bar_actions(
        &mut self,
        ctx: &egui::Context,
        actions: crate::ui::top_bar::TopBarActions,
        tokens: &ThemeTokens,
    ) {
        if let Some(target_app) = actions.switch_app {
            self.active_app = target_app;
            if self.is_on_step3()
                && let Some(m_id) = self.selected_mission_id
            {
                self.clear_unread_reports_for_mission(m_id);
            }
        }
        if actions.toggle_theme {
            self.data.settings.theme = self.data.settings.theme.toggle();
            self.dirty = true;
        }
        if actions.toggle_sprint {
            self.toggle_sprint();
        }
        if actions.cycle_sprint_duration {
            self.cycle_sprint_duration();
        }
        if actions.reset_sprint {
            self.reset_sprint();
        }
        if actions.apply_update {
            self.trigger_update_and_restart(ctx, tokens);
        }
        if actions.download_release
            && let Some(release) = self.release_checker.available()
            && let Err(err) = self.installer.start(release, ctx)
        {
            self.feedback
                .push_toast(format!("Update failed: {err}"), tokens.accent_coral);
        }
    }

    fn release_button(&self) -> ReleaseButton<'_> {
        if let Some(progress) = self.installer.progress {
            ReleaseButton::Progress(progress)
        } else if self.release_checker.checking_manually() {
            ReleaseButton::Checking
        } else if let Some(release) = self.release_checker.available() {
            if self.installer.supports(release) && self.update_monitor.available().is_none() {
                ReleaseButton::Download(&release.tag)
            } else {
                ReleaseButton::View(&release.tag)
            }
        } else {
            ReleaseButton::Hidden
        }
    }

    fn request_update_check(&mut self, ctx: &egui::Context) {
        match self.installer.progress {
            None => self.release_checker.request(ctx),
            Some(Progress::Installed) => self.feedback.push_toast(
                "Update installed. Restart to use it.",
                self.current_tokens.accent_mint,
            ),
            Some(_) => self
                .feedback
                .push_toast("Update in progress", self.current_tokens.accent_mint),
        }
    }

    fn trigger_update_and_restart(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        if self.installer.busy() {
            return;
        }
        let Some(candidate) = self.update_monitor.available().cloned() else {
            return;
        };
        self.persist_now(tokens, self.viewed_report_task());
        if DirtyStores::diff(&self.data, &self.last_persisted).any() {
            return;
        }
        match spawn_update_and_restart(&candidate) {
            Ok(()) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(err) => {
                self.feedback
                    .push_toast(format!("Update failed: {err}"), tokens.accent_coral);
            }
        }
    }

    fn apply_left_rail_actions(
        &mut self,
        ctx: &egui::Context,
        actions: crate::ui::left_rail::LeftRailActions,
        tokens: &ThemeTokens,
    ) {
        if actions.new_pr_review {
            self.left_rail_state.close_all_menus();
            self.open_new_pr_modal(ctx, Some(FOCUS_SLOT_NEW_PR_BTN));
        }
        if let Some(id) = actions.split_mission {
            self.open_split(id);
        }
        if let Some(id) = actions.select_mission {
            let prev_id = self.selected_mission_id;
            let same_mission_in_wizard =
                prev_id == Some(id) && matches!(self.main_view, MainView::Wizard(_));
            let had_unread = self
                .data
                .missions
                .iter()
                .any(|m| m.id == id && m.has_unread_reports);
            if !same_mission_in_wizard {
                self.save_current_mission_step();
            }
            self.set_selected_mission(Some(id));
            if had_unread {
                self.return_wizard_step = None;
                self.set_wizard_step(WizardStep::Step3Copy);
            } else if !same_mission_in_wizard {
                self.return_wizard_step = None;
                let step = self
                    .data
                    .missions
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| self.resolve_step_for_mission(m))
                    .unwrap_or(WizardStep::Step1Repo);
                self.main_view = MainView::Wizard(step);
                if step == WizardStep::Step3Copy {
                    self.clear_unread_reports_for_mission(id);
                }
            }
        }
        if let Some((id, _origin)) = actions.toggle_mission_done {
            self.action_toggle_done_for_pass(id, tokens);
        }
        if let Some((group_key, origin)) = actions.toggle_series_done {
            self.action_toggle_done_for_series(ctx, group_key, tokens, Some(origin));
        }
        if let Some(source_id) = actions.start_next_pass
            && self.start_next_pass(source_id, tokens).is_some()
        {
            request_form_entry_focus(ctx);
        }
        if let Some((id, new_title)) = actions.rename_mission {
            let target_info = self
                .data
                .missions
                .iter()
                .find(|m| m.id == id)
                .map(|m| (m.group_key(), m.title.clone()));
            if let Some((group_key, old_title)) = target_info
                && old_title != new_title
            {
                for m in &mut self.data.missions {
                    if m.group_key() == group_key {
                        m.title = new_title.clone();
                    }
                }
                self.dirty = true;
                let msg = if new_title.is_empty() {
                    "Task name cleared".to_string()
                } else {
                    format!("Renamed: {new_title}")
                };
                self.feedback.push_toast(msg, tokens.accent_primary);
            }
        }
        if let Some((source_group_key, target_group_key, insert_after)) =
            actions.reorder_mission_group
        {
            self.reorder_mission_group(source_group_key, target_group_key, insert_after);
        }
        if let Some(id) = actions.duplicate_mission {
            self.duplicate_pr_review(id, tokens);
        }
        if let Some(req) = actions.request_delete {
            self.left_rail_state.close_all_menus();
            self.confirm_modal.open(req);
        }
        if let Some((mission_id, snoozed_until)) = actions.snooze_mission {
            self.snooze_mission(ctx, mission_id, snoozed_until, tokens);
        }
        if actions.snooze_preset_expired {
            self.feedback.push_toast(
                "That snooze time has passed. Choose another time.",
                tokens.accent_amber,
            );
        }
        if let Some(mission_id) = actions.unsnooze_mission {
            self.unsnooze_mission(mission_id, tokens);
        }
        if let Some(req) = actions.request_custom_snooze {
            self.left_rail_state.close_snooze_menu();
            self.custom_snooze_modal.open(req);
        }
        if actions.open_repos {
            self.left_rail_state.cancel_rename();
            self.left_rail_state.close_all_menus();
            if let MainView::Wizard(cur_step) = self.main_view {
                self.return_wizard_step = Some(cur_step);
            }
            self.main_view = MainView::Repos;
        }
        if actions.open_playbooks {
            self.left_rail_state.cancel_rename();
            self.left_rail_state.close_all_menus();
            if let MainView::Wizard(cur_step) = self.main_view {
                self.return_wizard_step = Some(cur_step);
            }
            self.main_view = MainView::Playbooks;
        }
    }

    fn active_deletions(&self) -> impl Iterator<Item = (&Path, &str)> {
        std::iter::once(&self.wizard_state)
            .chain(self.panes.values().map(|pane| &pane.state))
            .chain(&self.pending_deletions)
            .filter_map(WizardState::deleting_worktree)
    }

    fn execute_delete(&mut self, ctx: &egui::Context, target: DeleteTarget, tokens: &ThemeTokens) {
        match target {
            DeleteTarget::Mission { mission_id } => {
                if self.left_rail_state.renaming_mission_id == Some(mission_id) {
                    self.left_rail_state.cancel_rename();
                }
                if self.left_rail_state.open_menu_mission_id == Some(mission_id) {
                    self.left_rail_state.close_menu();
                }
                if self.left_rail_state.open_snooze_menu_mission_id == Some(mission_id) {
                    self.left_rail_state.close_snooze_menu();
                }
                let Some(removed_pos) = self.data.missions.iter().position(|m| m.id == mission_id)
                else {
                    return;
                };
                let group_key = self.data.missions[removed_pos].group_key();
                let was_group_done = is_mission_group_done_in(&self.data.missions, group_key);
                self.data.missions.remove(removed_pos);
                self.reconcile_split();

                // Preserve the mission's own Done/Active status on any remaining passes
                // in the series so deleting the last active pass does not implicitly move
                // the mission to Done just because earlier passes are marked Done.
                let mut remaining_in_group_pos: Option<usize> = None;
                for (idx, m) in self.data.missions.iter_mut().enumerate() {
                    if m.group_key() == group_key {
                        m.mission_done = Some(was_group_done);
                        remaining_in_group_pos = Some(idx);
                    }
                }

                let filter = self.sidebar_filter;
                let matches_filter = |missions: &[Mission], m: &Mission| match filter {
                    SidebarFilter::Active => !is_mission_group_done_in(missions, m.group_key()),
                    SidebarFilter::Done => is_mission_group_done_in(missions, m.group_key()),
                    SidebarFilter::All => true,
                };

                if self.selected_mission_id == Some(mission_id) {
                    let next_visible = remaining_in_group_pos
                        .and_then(|idx| self.data.missions.get(idx))
                        .filter(|m| matches_filter(&self.data.missions, m))
                        .or_else(|| {
                            self.data.missions[removed_pos..]
                                .iter()
                                .chain(self.data.missions[..removed_pos].iter())
                                .find(|m| matches_filter(&self.data.missions, m))
                        })
                        .map(|m| (m.id, self.resolve_step_for_mission(m)));


                    if let Some((next_id, next_step)) = next_visible {
                        self.set_selected_mission(Some(next_id));
                        if matches!(self.main_view, MainView::Wizard(_)) {
                            self.main_view = MainView::Wizard(next_step);
                        }
                    } else {
                        self.set_selected_mission(None);
                        if matches!(self.main_view, MainView::Wizard(_)) {
                            self.main_view = MainView::Wizard(WizardStep::Step1Repo);
                        }
                    }
                }
                self.prune_task_drafts();
                let has_visible_prs = self
                    .data
                    .missions
                    .iter()
                    .any(|m| matches_filter(&self.data.missions, m));
                if !has_visible_prs {
                    request_focus_slot(ctx, FOCUS_SLOT_NEW_PR_BTN);
                } else {
                    request_focus_slot(ctx, FOCUS_SLOT_FIRST_PR_CARD);
                }
                self.dirty = true;
                self.feedback.push_toast("Task deleted", tokens.accent_coral);
            }
            DeleteTarget::MissionSeries { series_key } => {
                let group_ids: Vec<Uuid> = self
                    .data
                    .missions
                    .iter()
                    .filter(|m| m.group_key() == series_key)
                    .map(|m| m.id)
                    .collect();
                if group_ids.is_empty() {
                    return;
                }
                if let Some(renaming_id) = self.left_rail_state.renaming_mission_id
                    && group_ids.contains(&renaming_id)
                {
                    self.left_rail_state.cancel_rename();
                }
                if let Some(menu_id) = self.left_rail_state.open_menu_mission_id
                    && group_ids.contains(&menu_id)
                {
                    self.left_rail_state.close_menu();
                }
                if let Some(snooze_id) = self.left_rail_state.open_snooze_menu_mission_id
                    && group_ids.contains(&snooze_id)
                {
                    self.left_rail_state.close_snooze_menu();
                }
                let first_removed_pos = self
                    .data
                    .missions
                    .iter()
                    .position(|m| m.group_key() == series_key)
                    .unwrap_or(0);
                self.data.missions.retain(|m| m.group_key() != series_key);
                self.reconcile_split();
                let selected_was_removed = self.selected_mission_id.is_some_and(|sel| group_ids.contains(&sel));

                let filter = self.sidebar_filter;
                let matches_filter = |missions: &[Mission], m: &Mission| match filter {
                    SidebarFilter::Active => !is_mission_group_done_in(missions, m.group_key()),
                    SidebarFilter::Done => is_mission_group_done_in(missions, m.group_key()),
                    SidebarFilter::All => true,
                };

                if selected_was_removed {
                    let split = first_removed_pos.min(self.data.missions.len());
                    let next_visible = self.data.missions[split..]
                        .iter()
                        .chain(self.data.missions[..split].iter())
                        .find(|m| matches_filter(&self.data.missions, m))
                        .map(|m| (m.id, self.resolve_step_for_mission(m)));


                    if let Some((next_id, next_step)) = next_visible {
                        self.set_selected_mission(Some(next_id));
                        if matches!(self.main_view, MainView::Wizard(_)) {
                            self.main_view = MainView::Wizard(next_step);
                        }
                    } else {
                        self.set_selected_mission(None);
                        if matches!(self.main_view, MainView::Wizard(_)) {
                            self.main_view = MainView::Wizard(WizardStep::Step1Repo);
                        }
                    }
                }
                self.prune_task_drafts();
                let has_visible_prs = self
                    .data
                    .missions
                    .iter()
                    .any(|m| matches_filter(&self.data.missions, m));
                if !has_visible_prs {
                    request_focus_slot(ctx, FOCUS_SLOT_NEW_PR_BTN);
                } else {
                    request_focus_slot(ctx, FOCUS_SLOT_FIRST_PR_CARD);
                }
                self.dirty = true;
                self.feedback.push_toast("Task deleted", tokens.accent_coral);
            }
            DeleteTarget::ExtraCheck { mission_id, index } => {
                if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == mission_id)
                    && index < m.extra_checks.len()
                {
                    m.extra_checks.remove(index);
                    if self.selected_mission_id == Some(mission_id) {
                        self.wizard_state.checks.on_removed(index);
                    }
                    self.dirty = true;
                    self.feedback
                        .push_toast("Item removed", tokens.accent_coral);
                }
            }
            DeleteTarget::CarriedCheck { mission_id, index } => {
                if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == mission_id)
                    && index < m.carried_checks.len()
                {
                    m.carried_checks.remove(index);
                    if self.selected_mission_id == Some(mission_id) {
                        self.wizard_state.on_carried_check_removed(index);
                    }
                    self.dirty = true;
                    self.feedback
                        .push_toast("Carried item removed", tokens.accent_coral);
                }
            }
            DeleteTarget::Playbook { playbook_id } => {
                let prev_len = self.data.playbooks.len();
                self.data.playbooks.retain(|playbook| playbook.id != playbook_id);
                if self.data.playbooks.len() == prev_len {
                    return;
                }
                for mission in &mut self.data.missions {
                    if mission.playbook_id == Some(playbook_id) {
                        mission.playbook_id = None;
                    }
                }
                for repo in &mut self.data.repos {
                    if repo.default_playbook_id == Some(playbook_id) {
                        repo.default_playbook_id = None;
                    }
                }
                self.playbooks_state.selected_playbook_id =
                    self.data.playbooks.first().map(|playbook| playbook.id);
                request_form_entry_focus(ctx);
                self.dirty = true;
                self.feedback.push_toast("Playbook deleted", tokens.accent_coral);
            }
            DeleteTarget::PlaybookCheck { playbook_id, index } => {
                if let Some(playbook) = self.data.playbooks.iter_mut().find(|p| p.id == playbook_id)
                    && index < playbook.checklist.len()
                {
                    playbook.checklist.remove(index);
                    self.dirty = true;
                    self.feedback.push_toast("Checklist item removed", tokens.accent_coral);
                }
            }
            DeleteTarget::Repo { repo_id } => {
                let prev_len = self.data.repos.len();
                self.data.repos.retain(|r| r.id != repo_id);
                if self.data.repos.len() == prev_len {
                    return;
                }
                for m in &mut self.data.missions {
                    if m.repo_id == Some(repo_id) {
                        m.repo_id = None;
                    }
                }
                self.repos_state.selected_repo_id = self.data.repos.first().map(|r| r.id);
                self.repos_state.clear_inline_editors();
                request_form_entry_focus(ctx);
                self.dirty = true;
                self.feedback
                    .push_toast("Repo deleted", tokens.accent_coral);
            }
            DeleteTarget::RepoTechTag { repo_id, index } => {
                if let Some(r) = self.data.repos.iter_mut().find(|r| r.id == repo_id)
                    && index < r.tech_stack.len()
                {
                    r.tech_stack.remove(index);
                    if self.repos_state.selected_repo_id == Some(repo_id)
                        && let Some(e) = self.repos_state.editing_tag_idx
                    {
                        if e == index {
                            self.repos_state.editing_tag_idx = None;
                            self.repos_state.editing_tag_buf.clear();
                        } else if e > index {
                            self.repos_state.editing_tag_idx = Some(e - 1);
                        }
                    }
                    self.dirty = true;
                    self.feedback.push_toast("Tag removed", tokens.accent_coral);
                }
            }
            DeleteTarget::RepoSensitivePath { repo_id, index } => {
                if let Some(r) = self.data.repos.iter_mut().find(|r| r.id == repo_id)
                    && index < r.sensitive_paths.len()
                {
                    r.sensitive_paths.remove(index);
                    if self.repos_state.selected_repo_id == Some(repo_id)
                        && let Some(e) = self.repos_state.editing_path_idx
                    {
                        if e == index {
                            self.repos_state.editing_path_idx = None;
                            self.repos_state.editing_path_buf.clear();
                        } else if e > index {
                            self.repos_state.editing_path_idx = Some(e - 1);
                        }
                    }
                    self.dirty = true;
                    self.feedback
                        .push_toast("Path removed", tokens.accent_coral);
                }
            }
            DeleteTarget::RepoCustomVar { repo_id, index } => {
                if let Some(r) = self.data.repos.iter_mut().find(|r| r.id == repo_id)
                    && index < r.custom_vars.len()
                {
                    r.custom_vars.remove(index);
                    if self.repos_state.selected_repo_id == Some(repo_id)
                        && let Some(e) = self.repos_state.editing_var_idx
                    {
                        if e == index {
                            self.repos_state.editing_var_idx = None;
                            self.repos_state.editing_var_key.clear();
                            self.repos_state.editing_var_value.clear();
                        } else if e > index {
                            self.repos_state.editing_var_idx = Some(e - 1);
                        }
                    }
                    self.dirty = true;
                    self.feedback.push_toast("Var removed", tokens.accent_coral);
                }
            }
            DeleteTarget::WorktreeCleanup {
                mission_id,
                main_repo_root,
                worktree_path,
                branch,
            } => {
                if self.active_deletions().any(|(path, _)| {
                    crate::repo_inspect::paths_match(path, &worktree_path)
                }) {
                    self.feedback.push_toast("Already deleting this worktree.", tokens.accent_amber);
                    return;
                }
                let state = if self.selected_mission_id == Some(mission_id) {
                    &mut self.wizard_state
                } else if let Some(pane) = self.panes.get_mut(&mission_id) {
                    &mut pane.state
                } else {
                    // Marking a task done can move focus before cleanup is confirmed.
                    self.pending_deletions.push(WizardState::default());
                    self.pending_deletions.last_mut().unwrap()
                };
                if !state.start_force_remove_worktree(
                    ctx,
                    mission_id,
                    main_repo_root,
                    worktree_path,
                    branch,
                ) {
                    self.feedback.push_toast(
                        "Another worktree operation is already running.",
                        tokens.accent_amber,
                    );
                }
            }
            DeleteTarget::SyncWorktree {
                mission_id,
                main_repo_root,
                worktree_path,
                branch,
            } => {
                let target_state = if self.selected_mission_id == Some(mission_id) {
                    &mut self.wizard_state
                } else if let Some(pane) = self.panes.get_mut(&mission_id) {
                    &mut pane.state
                } else {
                    &mut self.wizard_state
                };
                if !target_state.start_sync_origin_worktree_confirmed(
                    ctx,
                    mission_id,
                    main_repo_root,
                    worktree_path,
                    branch,
                ) {
                    self.feedback.push_toast(
                        "Another worktree operation is already running.",
                        tokens.accent_amber,
                    );
                }
            }
        }
    }

    pub fn open_new_pr_modal(
        &mut self,
        ctx: &egui::Context,
        restore_focus_slot: Option<&'static str>,
    ) {
        let prev_focus = ctx.memory(|m| m.focused());
        self.left_rail_state.close_all_menus();
        self.new_pr_modal.open(prev_focus, restore_focus_slot);
    }

    pub fn create_new_pr_review(&mut self, tokens: &ThemeTokens) {
        self.create_new_pr_review_with_mode(MissionMode::Normal, tokens);
    }

    pub fn create_new_pr_review_with_mode(&mut self, mode: MissionMode, tokens: &ThemeTokens) {
        let mission = Mission {
            id: Uuid::new_v4(),
            repo_id: None,
            playbook_id: None,
            status: MissionStatus::Queued,
            mission_done: Some(false),
            include_report_instructions: true,
            mode,
            created_at: Timestamp::now(),
            inline_repo: if mode.is_fast() {
                Some(RepoProfile::default())
            } else {
                None
            },
            last_step: Some(WizardStep::Step1Repo),
            ..Default::default()
        };
        let new_id = mission.id;
        self.save_current_mission_step();
        self.data.missions.insert(0, mission);
        self.set_selected_mission(Some(new_id));
        self.sidebar_filter = SidebarFilter::Active;
        self.left_rail_state.cancel_rename();
        self.left_rail_state.close_all_menus();
        self.return_wizard_step = None;
        self.main_view = MainView::Wizard(WizardStep::Step1Repo);
        self.dirty = true;
        if mode.is_fast() {
            self.feedback.push_toast("New Fast Task", tokens.accent_mint);
        } else {
            self.feedback.push_toast("New Task", tokens.accent_sky);
        }
    }

    pub fn start_next_pass(&mut self, source_mission_id: Uuid, tokens: &ThemeTokens) -> Option<Uuid> {
        self.start_pass_in_series(source_mission_id, None, tokens)
    }

    pub fn start_fix_pass_from_report(
        &mut self,
        source_mission_id: Uuid,
        report_id: Uuid,
        tokens: &ThemeTokens,
    ) -> Option<Uuid> {
        let report = self
            .data
            .missions
            .iter()
            .find(|m| m.id == source_mission_id)?
            .reports
            .iter()
            .find(|r| r.id == report_id)?
            .clone();
        self.start_pass_in_series(source_mission_id, Some((&report, None)), tokens)
    }

    pub fn start_fix_pass_from_report_selection(
        &mut self,
        source_mission_id: Uuid,
        report_id: Uuid,
        selected_indices: &[usize],
        tokens: &ThemeTokens,
    ) -> Option<Uuid> {
        let report = self
            .data
            .missions
            .iter()
            .find(|m| m.id == source_mission_id)?
            .reports
            .iter()
            .find(|r| r.id == report_id)?
            .clone();
        self.start_pass_in_series(
            source_mission_id,
            Some((&report, Some(selected_indices))),
            tokens,
        )
    }

    fn start_pass_in_series(
        &mut self,
        source_mission_id: Uuid,
        report: Option<(&AgentReport, Option<&[usize]>)>,
        tokens: &ThemeTokens,
    ) -> Option<Uuid> {
        let clicked_idx = self
            .data
            .missions
            .iter()
            .position(|m| m.id == source_mission_id)?;

        let series_id = self.data.missions[clicked_idx].group_key();

        // Always increment from the most recently created pass in this mission series
        let latest_idx = self
            .data
            .missions
            .iter()
            .enumerate()
            .filter(|(_, m)| m.group_key() == series_id)
            .max_by_key(|(_, m)| (m.created_at, m.effective_pass_number()))
            .map(|(idx, _)| idx)
            .unwrap_or(clicked_idx);

        self.data.missions[clicked_idx].series_id = Some(series_id);
        self.data.missions[latest_idx].series_id = Some(series_id);
        for mission in &mut self.data.missions {
            if mission.group_key() == series_id {
                mission.mission_done = Some(false);
            }
        }
        if self.data.missions[latest_idx].status != MissionStatus::Done {
            self.data.missions[latest_idx].status = MissionStatus::Done;
            self.data.missions[latest_idx].completed_at = Some(Timestamp::now());
        }

        let next_pass_num = self.data.missions[latest_idx]
            .effective_pass_number()
            .saturating_add(1)
            .max(2);

        let latest_snapshot = self.data.missions[latest_idx].clone();
        let next_mission = match report {
            Some((report, Some(selected_indices))) => latest_snapshot
                .next_pass_from_report_selection(
                    report,
                    selected_indices,
                    next_pass_num,
                    series_id,
                ),
            Some((report, None)) => {
                latest_snapshot.next_pass_from_report(report, next_pass_num, series_id)
            }
            None => latest_snapshot.create_next_pass(next_pass_num, series_id),
        };
        let new_id = next_mission.id;
        let label = next_mission.display_label(&self.data.playbooks, "Task");

        // Insert the new pass right after the existing passes of this series so
        // the mission stays in its exact sidebar position instead of jumping to
        // the top of the list.
        let insert_idx = self
            .data
            .missions
            .iter()
            .rposition(|m| m.group_key() == series_id)
            .map_or(0, |idx| idx + 1);
        self.save_current_mission_step();
        self.data.missions.insert(insert_idx, next_mission);
        self.set_selected_mission(Some(new_id));
        self.sidebar_filter = SidebarFilter::Active;
        self.left_rail_state.expand_series(series_id);
        self.left_rail_state.cancel_rename();
        self.left_rail_state.close_all_menus();
        self.return_wizard_step = None;
        self.main_view = MainView::Wizard(WizardStep::Step2Checks);
        self.dirty = true;
        let (toast_message, toast_color) = if report.is_some() {
            (
                format!("Started Follow-up Pass {next_pass_num}: {label}"),
                tokens.accent_mint,
            )
        } else {
            (
                format!("Started Pass {next_pass_num}: {label}"),
                tokens.accent_primary,
            )
        };
        self.feedback.push_toast(toast_message, toast_color);
        Some(new_id)
    }

    pub fn duplicate_pr_review(&mut self, mission_id: Uuid, tokens: &ThemeTokens) -> Option<Uuid> {
        let mut dup = Mission::duplicate_task(&self.data.missions, mission_id, &self.data.playbooks)?;
        let new_id = dup.id;
        let dup_title = dup.title.clone();
        let target_step = default_step_for_mission(&dup);
        dup.last_step = Some(target_step);
        self.save_current_mission_step();
        self.data.missions.insert(0, dup);
        self.set_selected_mission(Some(new_id));
        self.sidebar_filter = SidebarFilter::Active;
        self.left_rail_state.cancel_rename();
        self.left_rail_state.close_all_menus();
        self.return_wizard_step = None;
        self.main_view = MainView::Wizard(target_step);
        self.dirty = true;
        self.feedback
            .push_toast(format!("Duplicated: {dup_title}"), tokens.accent_sky);
        Some(new_id)
    }

    /// Reorders all missions belonging to `source_group_key` before or after
    /// `target_group_key` in `self.data.missions`, preserving the relative order
    /// of passes within each series and persisting the custom sidebar order.
    pub fn reorder_mission_group(
        &mut self,
        source_group_key: Uuid,
        target_group_key: Uuid,
        insert_after: bool,
    ) -> bool {
        if reorder_mission_group_in_vec(
            &mut self.data.missions,
            source_group_key,
            target_group_key,
            insert_after,
        ) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn write_selected_brief(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
    ) -> Option<CompiledMission> {
        if !self.require_saved_plan_draft(ctx, tokens) {
            return None;
        }
        let compiled = self.compiled_selected()?;
        let missions_dir = self.storage.missions_dir(&self.data.settings);
        let file_name = compiled
            .mission_file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mission.md");

        match write_mission_file(&missions_dir, file_name, &compiled.mission_md) {
            Ok(written) => {
                let id = self.selected_mission_id?;
                let mission = self.data.missions.iter_mut().find(|m| m.id == id)?;
                if mission.last_mission_file.as_ref() != Some(&written) {
                    mission.last_mission_file = Some(written);
                    self.dirty = true;
                }
                Some(compiled)
            }
            Err(err) => {
                self.feedback
                    .push_toast(format!("Write failed: {err}"), tokens.accent_coral);
                None
            }
        }
    }

    fn action_copy_prompt_and_write(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) -> bool {
        let Some(compiled) = self.write_selected_brief(ctx, tokens) else {
            return false;
        };
        let text_to_copy = match self.output_tab {
            OutputTab::OneLiner => &compiled.one_liner,
            OutputTab::FullPrompt => &compiled.full_prompt,
            OutputTab::MissionMarkdown => &compiled.mission_md,
        };
        self.copy_text_safe(ctx, text_to_copy);
        self.mark_prompt_copied(&compiled);
        let origin = burst_origin.unwrap_or_else(|| ctx.content_rect().center());
        self.feedback.spawn_burst(
            origin,
            &[tokens.accent_primary, tokens.accent_sky, tokens.accent_mint],
            28,
        );
        self.feedback
            .push_toast("Prompt copied", tokens.accent_primary);
        true
    }

    fn mark_prompt_copied(&mut self, compiled: &CompiledMission) {
        if let Some(m_id) = self.selected_mission_id
            && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
        {
            m.last_copied_prompt_hash = Some(Mission::prompt_fingerprint(&compiled.mission_md));
            if self.data.settings.auto_mark_dispatched_on_copy && m.status == MissionStatus::Queued
            {
                m.status = MissionStatus::Dispatched;
                m.dispatched_at = Some(Timestamp::now());
            }
            self.dirty = true;
        }
    }

    fn action_copy_full_prompt(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        // The standalone prompt also advertises the local reference file.
        let Some(compiled) = self.write_selected_brief(ctx, tokens) else {
            return;
        };
        self.copy_text_safe(ctx, &compiled.full_prompt);
        self.mark_prompt_copied(&compiled);
        let origin = burst_origin.unwrap_or_else(|| ctx.content_rect().center());
        self.feedback.spawn_burst(
            origin,
            &[tokens.accent_sky, tokens.accent_primary, tokens.accent_mint],
            22,
        );
        self.feedback
            .push_toast("Full prompt copied", tokens.accent_sky);
    }

    fn action_copy_and_open(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        target: OpenTarget,
        launch_ctx: WorktreeLaunchContext,
        burst_origin: Option<Pos2>,
    ) {
        if self.wizard_state.is_opening_worktree() {
            self.feedback
                .push_toast("Another launcher is already running.", tokens.accent_amber);
            return;
        }
        if !self.action_copy_prompt_and_write(ctx, tokens, burst_origin) {
            return;
        }
        if self.data.settings.last_open_target_id.as_deref() != Some(target.id.as_str()) {
            self.data.settings.last_open_target_id = Some(target.id.clone());
        }
        self.dirty = true;
        if !self
            .wizard_state
            .start_open_worktree_in(ctx, target, launch_ctx)
        {
            self.feedback.push_toast(
                "Another launcher is already running.",
                tokens.accent_amber,
            );
        }
    }

    fn action_toggle_done(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let Some(m_id) = self.selected_mission_id else {
            return;
        };
        let Some(group_key) = self
            .data
            .missions
            .iter()
            .find(|m| m.id == m_id)
            .map(Mission::group_key)
        else {
            return;
        };
        self.action_toggle_done_for_series(ctx, group_key, tokens, burst_origin);
    }

    fn action_toggle_done_for_pass(&mut self, mission_id: Uuid, tokens: &ThemeTokens) {
        let Some(pos) = self.data.missions.iter().position(|m| m.id == mission_id) else {
            return;
        };
        let group_key = self.data.missions[pos].group_key();
        let was_pass_done = self.data.missions[pos].status == MissionStatus::Done;
        if was_pass_done {
            self.data.missions[pos].status = MissionStatus::Queued;
            self.data.missions[pos].completed_at = None;
            for m in &mut self.data.missions {
                if m.group_key() == group_key {
                    m.mission_done = Some(false);
                }
            }
            let label = self.data.missions[pos].display_label(&self.data.playbooks, "Task");
            self.feedback
                .push_toast(format!("Reopened: {label}"), tokens.accent_sky);
            if self.selected_mission_id == Some(mission_id)
                && self.sidebar_filter == SidebarFilter::Done
            {
                self.sidebar_filter = SidebarFilter::Active;
            }
        } else {
            let was_group_done = is_mission_group_done_in(&self.data.missions, group_key);
            for m in &mut self.data.missions {
                if m.group_key() == group_key {
                    m.mission_done = Some(was_group_done);
                }
            }
            self.data.missions[pos].status = MissionStatus::Done;
            self.data.missions[pos].completed_at = Some(Timestamp::now());
            let pass_num = self.data.missions[pos].effective_pass_number();
            self.feedback
                .push_toast(format!("Pass {pass_num} done"), tokens.accent_mint);
        }
        self.dirty = true;
    }

    fn action_toggle_done_for_series(
        &mut self,
        ctx: &egui::Context,
        group_key: Uuid,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let group_indices: Vec<usize> = self
            .data
            .missions
            .iter()
            .enumerate()
            .filter(|(_, m)| m.group_key() == group_key)
            .map(|(idx, _)| idx)
            .collect();
        if group_indices.is_empty() {
            return;
        }
        let group_done = is_mission_group_done_in(&self.data.missions, group_key);
        if group_done {
            // Reopen the mission and its latest pass so the mission returns to Active.
            for &idx in &group_indices {
                self.data.missions[idx].mission_done = Some(false);
            }
            let latest_idx = group_indices
                .iter()
                .copied()
                .max_by_key(|&idx| {
                    let m = &self.data.missions[idx];
                    (m.created_at, m.effective_pass_number())
                })
                .unwrap_or(group_indices[0]);
            self.set_mission_status(ctx, latest_idx, MissionStatus::Queued, tokens, burst_origin);
            return;
        }

        // Mark the mission (and any open passes in it) as Done.
        let now = Timestamp::now();
        let group_ids: Vec<Uuid> = group_indices
            .iter()
            .map(|&idx| self.data.missions[idx].id)
            .collect();
        let latest_idx = group_indices
            .iter()
            .copied()
            .max_by_key(|&idx| {
                let m = &self.data.missions[idx];
                (m.created_at, m.effective_pass_number())
            })
            .unwrap_or(group_indices[0]);
        for &idx in &group_indices {
            self.data.missions[idx].mission_done = Some(true);
            if self.data.missions[idx].status != MissionStatus::Done {
                self.data.missions[idx].status = MissionStatus::Done;
                self.data.missions[idx].completed_at = Some(now);
            }
            self.data.missions[idx].snoozed_until = None;
        }
        if let Some(renaming_id) = self.left_rail_state.renaming_mission_id
            && group_ids.contains(&renaming_id)
        {
            self.left_rail_state.cancel_rename();
        }
        if let Some(menu_id) = self.left_rail_state.open_menu_mission_id
            && group_ids.contains(&menu_id)
        {
            self.left_rail_state.close_menu();
        }
        if let Some(snooze_id) = self.left_rail_state.open_snooze_menu_mission_id
            && group_ids.contains(&snooze_id)
        {
            self.left_rail_state.close_snooze_menu();
        }

        if let Some(origin) = burst_origin {
            self.feedback.spawn_burst(
                origin,
                &[tokens.accent_mint, tokens.accent_amber, tokens.accent_sky],
                34,
            );
        }
        self.feedback.push_toast("Done", tokens.accent_mint);
        self.open_worktree_cleanup_for_mission(latest_idx);

        let selected_in_group = self
            .selected_mission_id
            .is_some_and(|sel| group_ids.contains(&sel));
        if selected_in_group {
            let next_active = self.data.missions[latest_idx + 1..]
                .iter()
                .chain(self.data.missions[..latest_idx].iter())
                .find(|m| {
                    !is_mission_group_done_in(&self.data.missions, m.group_key())
                        && !is_mission_group_snoozed_at(&self.data.missions, m.group_key(), now)
                })
                .map(|m| (m.id, self.resolve_step_for_mission(m)));

            self.return_wizard_step = None;

            if let Some((next_id, next_step)) = next_active {
                self.set_selected_mission(Some(next_id));
                if self.sidebar_filter == SidebarFilter::Done {
                    self.sidebar_filter = SidebarFilter::Active;
                }
                if matches!(self.main_view, MainView::Wizard(_)) {
                    self.main_view = MainView::Wizard(next_step);
                    request_form_entry_focus(ctx);
                }
            } else {
                self.set_selected_mission(None);
                if matches!(self.main_view, MainView::Wizard(_)) {
                    self.main_view = MainView::Wizard(WizardStep::Step1Repo);
                    request_form_entry_focus(ctx);
                }
            }
        }
        self.dirty = true;
    }

    fn set_mission_status(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        new_status: MissionStatus,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let mission_id = self.data.missions[idx].id;
        let is_selected = self.selected_mission_id == Some(mission_id);
        let was_done = self.data.missions[idx].status == MissionStatus::Done;
        self.data.missions[idx].status = new_status;
        match new_status {
            MissionStatus::Dispatched => {
                if self.data.missions[idx].dispatched_at.is_none() {
                    self.data.missions[idx].dispatched_at = Some(Timestamp::now());
                }
            }
            MissionStatus::Done => {
                self.data.missions[idx].mission_done = Some(true);
                self.data.missions[idx].completed_at = Some(Timestamp::now());
                self.data.missions[idx].snoozed_until = None;
                if self.left_rail_state.open_snooze_menu_mission_id == Some(mission_id) {
                    self.left_rail_state.close_snooze_menu();
                }
                if !was_done {
                    if let Some(origin) = burst_origin {
                        self.feedback.spawn_burst(
                            origin,
                            &[tokens.accent_mint, tokens.accent_amber, tokens.accent_sky],
                            34,
                        );
                    }
                    self.feedback.push_toast("Done", tokens.accent_mint);
                    self.open_worktree_cleanup_for_mission(idx);
                }

                if self.left_rail_state.renaming_mission_id == Some(mission_id) {
                    self.left_rail_state.cancel_rename();
                }
                if self.left_rail_state.open_menu_mission_id == Some(mission_id) {
                    self.left_rail_state.close_menu();
                }

                if is_selected {
                    let now = Timestamp::now();
                    let next_active = self.data.missions[idx + 1..]
                        .iter()
                        .chain(self.data.missions[..idx].iter())
                        .find(|m| {
                            !is_mission_group_done_in(&self.data.missions, m.group_key())
                                && !is_mission_group_snoozed_at(
                                    &self.data.missions,
                                    m.group_key(),
                                    now,
                                )
                        })
                        .map(|m| (m.id, self.resolve_step_for_mission(m)));

                    self.return_wizard_step = None;

                    if let Some((next_id, next_step)) = next_active {
                        self.set_selected_mission(Some(next_id));
                        if self.sidebar_filter == SidebarFilter::Done {
                            self.sidebar_filter = SidebarFilter::Active;
                        }
                        if matches!(self.main_view, MainView::Wizard(_)) {
                            self.main_view = MainView::Wizard(next_step);
                            request_form_entry_focus(ctx);
                        }
                    } else {
                        self.set_selected_mission(None);
                        if matches!(self.main_view, MainView::Wizard(_)) {
                            self.main_view = MainView::Wizard(WizardStep::Step1Repo);
                            request_form_entry_focus(ctx);
                        }
                    }
                }
            }
            MissionStatus::Queued | MissionStatus::Reviewing => {
                if was_done {
                    let group_key = self.data.missions[idx].group_key();
                    for m in &mut self.data.missions {
                        if m.group_key() == group_key {
                            m.mission_done = Some(false);
                        }
                    }
                    self.data.missions[idx].completed_at = None;
                    let label = self.data.missions[idx]
                        .display_label(&self.data.playbooks, "Task");
                    self.feedback
                        .push_toast(format!("Reopened: {label}"), tokens.accent_sky);
                    if is_selected && self.sidebar_filter == SidebarFilter::Done {
                        self.sidebar_filter = SidebarFilter::Active;
                    }
                }
            }
        }
        self.dirty = true;
    }

    /// Opens the "Clean up worktree?" confirmation when a mission with a linked worktree is done.
    fn open_worktree_cleanup_for_mission(&mut self, idx: usize) {
        if self.confirm_modal.is_open() {
            return;
        }
        let Some(mission) = self.data.missions.get(idx) else {
            return;
        };
        let mission_id = mission.id;
        let branch = mission.branch.clone();
        let (Some(worktree_path), Some(main_repo_root)) = (
            mission.worktree_path.clone(),
            mission.attached_repo_path.clone(),
        ) else {
            return;
        };
        if !main_repo_root.exists()
            || !worktree_path.exists()
            || crate::repo_inspect::paths_match(&main_repo_root, &worktree_path)
        {
            return;
        }

        let item_label = if branch.trim().is_empty() {
            worktree_path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| worktree_path.display().to_string())
        } else {
            branch.clone()
        };

        let shared_with_active = self.data.missions.iter().any(|other| {
            other.id != mission_id
                && !is_mission_group_done_in(&self.data.missions, other.group_key())
                && other
                    .worktree_path
                    .as_ref()
                    .is_some_and(|path| crate::repo_inspect::paths_match(path, &worktree_path))
        });

        let mut description = format!(
            "Confirming force-removes the worktree at {} and discards any uncommitted or untracked changes in it.",
            worktree_path.display()
        );
        if shared_with_active {
            description.push_str(" Other active tasks also target this worktree.");
        }

        self.confirm_modal.open(
            DeleteRequest::new(
                DeleteTarget::WorktreeCleanup {
                    mission_id,
                    main_repo_root,
                    worktree_path,
                    branch,
                },
                "Clean up worktree?",
                item_label,
                description,
            )
            .with_cancel_label("Keep Worktree")
            .with_confirm_label("Force Remove"),
        );
    }

    fn snooze_mission(
        &mut self,
        ctx: &egui::Context,
        mission_id: Uuid,
        snoozed_until: Timestamp,
        tokens: &ThemeTokens,
    ) {
        let Some(idx) = self
            .data
            .missions
            .iter()
            .position(|m| m.id == mission_id)
        else {
            return;
        };
        let group_key = self.data.missions[idx].group_key();
        let label = self.data.missions[idx].display_label(&self.data.playbooks, "Task");

        if is_mission_group_done_in(&self.data.missions, group_key) {
            return;
        }
        for mission in &mut self.data.missions {
            if mission.group_key() == group_key {
                mission.snoozed_until = Some(snoozed_until);
            }
        }

        let group_ids: Vec<Uuid> = self
            .data
            .missions
            .iter()
            .filter(|m| m.group_key() == group_key)
            .map(|m| m.id)
            .collect();
        if let Some(renaming_id) = self.left_rail_state.renaming_mission_id
            && group_ids.contains(&renaming_id)
        {
            self.left_rail_state.cancel_rename();
        }
        if let Some(menu_id) = self.left_rail_state.open_menu_mission_id
            && group_ids.contains(&menu_id)
        {
            self.left_rail_state.close_menu();
        }
        if let Some(snooze_id) = self.left_rail_state.open_snooze_menu_mission_id
            && group_ids.contains(&snooze_id)
        {
            self.left_rail_state.close_snooze_menu();
        }

        let msg = if is_indefinite_snooze(snoozed_until) {
            format!("Snoozed \"{label}\" indefinitely")
        } else {
            format!(
                "Snoozed \"{label}\" — {}",
                format_wake_summary(snoozed_until, &ZonedDateTime::now())
            )
        };
        self.feedback.push_toast(msg, tokens.accent_amber);

        let selected_in_group = self
            .selected_mission_id
            .is_some_and(|selected| group_ids.contains(&selected));
        if selected_in_group
            && self.sidebar_filter == SidebarFilter::Active
            && !self.left_rail_state.snoozed_section_expanded
        {
            let now = Timestamp::now();
            let next_active = self.data.missions[idx + 1..]
                .iter()
                .chain(self.data.missions[..idx].iter())
                .find(|m| {
                    !is_mission_group_done_in(&self.data.missions, m.group_key())
                        && !is_mission_group_snoozed_at(&self.data.missions, m.group_key(), now)
                })
                .map(|m| (m.id, self.resolve_step_for_mission(m)));

            self.return_wizard_step = None;

            if let Some((next_id, next_step)) = next_active {
                self.set_selected_mission(Some(next_id));
                if matches!(self.main_view, MainView::Wizard(_)) {
                    self.main_view = MainView::Wizard(next_step);
                    request_form_entry_focus(ctx);
                }
            } else {
                self.set_selected_mission(None);
                if matches!(self.main_view, MainView::Wizard(_)) {
                    self.main_view = MainView::Wizard(WizardStep::Step1Repo);
                    request_form_entry_focus(ctx);
                }
            }
        }

        self.dirty = true;
        ctx.request_repaint();
    }

    fn unsnooze_mission(&mut self, mission_id: Uuid, tokens: &ThemeTokens) {
        let Some(idx) = self
            .data
            .missions
            .iter()
            .position(|m| m.id == mission_id)
        else {
            return;
        };
        let group_key = self.data.missions[idx].group_key();
        let label = self.data.missions[idx].display_label(&self.data.playbooks, "Task");

        for mission in &mut self.data.missions {
            if mission.group_key() == group_key {
                mission.snoozed_until = None;
            }
        }

        let group_ids: Vec<Uuid> = self
            .data
            .missions
            .iter()
            .filter(|m| m.group_key() == group_key)
            .map(|m| m.id)
            .collect();
        if let Some(snooze_id) = self.left_rail_state.open_snooze_menu_mission_id
            && group_ids.contains(&snooze_id)
        {
            self.left_rail_state.close_snooze_menu();
        }

        self.feedback
            .push_toast(format!("Woke \"{label}\""), tokens.accent_mint);
        self.dirty = true;
    }

    fn tick_snoozes(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        let now = Timestamp::now();
        let mut group_members: HashMap<Uuid, Vec<usize>> = HashMap::new();
        for mission in &self.data.missions {
            if mission.snoozed_until.is_some() {
                group_members.entry(mission.group_key()).or_default();
            }
        }
        if group_members.is_empty() {
            return;
        }

        for (idx, mission) in self.data.missions.iter().enumerate() {
            let group_key = mission.group_key();
            if let Some(members) = group_members.get_mut(&group_key) {
                members.push(idx);
            }
        }
        let done_groups: HashSet<Uuid> = group_members
            .iter()
            .filter_map(|(&key, indices)| {
                crate::model::is_mission_group_done(
                    indices.iter().map(|&idx| &self.data.missions[idx]),
                )
                .then_some(key)
            })
            .collect();

        let mut next_wake: Option<Timestamp> = None;
        let mut woken_groups = Vec::new();
        let mut seen_woken_groups = HashSet::new();

        for mission in &mut self.data.missions {
            let Some(until) = mission.snoozed_until else {
                continue;
            };
            if done_groups.contains(&mission.group_key()) {
                mission.snoozed_until = None;
                self.dirty = true;
                continue;
            }
            if until <= now {
                mission.snoozed_until = None;
                let group_key = mission.group_key();
                if seen_woken_groups.insert(group_key) {
                    woken_groups.push(group_key);
                }
                self.dirty = true;
            } else if !is_indefinite_snooze(until) {
                next_wake = Some(next_wake.map_or(until, |next| next.min(until)));
            }
        }

        for key in woken_groups {
            let members = &group_members[&key];
            let label = self.data.missions[members[0]].display_label(&self.data.playbooks, "Task");
            let latest = members
                .iter()
                .map(|&idx| &self.data.missions[idx])
                .filter(|m| m.snoozed_until.is_none())
                .max_by_key(|m| m.effective_pass_number())
                .expect("at least one pass woke");
            self.feedback
                .push_toast(format!("Woke \"{label}\""), tokens.accent_mint);
            self.desktop_notifier.notify_to(
                "Snooze Ended",
                &format!("\"{label}\" is ready to resume."),
                Destination::Task(latest.id),
            );
        }
        if let Some(until) = next_wake {
            let secs = (until.as_second() - now.as_second()).clamp(1, 60) as u64;
            ctx.request_repaint_after(Duration::from_secs(secs));
        }
    }

    fn apply_palette_action(
        &mut self,
        ctx: &egui::Context,
        action: PaletteAction,
        tokens: &ThemeTokens,
    ) {
        let prev_focus = self.command_palette.take_restore_focus();
        let mut focus_handled = false;

        match action {
            PaletteAction::GoToHome => {
                self.active_app = ActiveApp::Home;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::GoToMissions => {
                self.active_app = ActiveApp::Missions;
                if self.is_on_step3()
                    && let Some(m_id) = self.selected_mission_id
                {
                    self.clear_unread_reports_for_mission(m_id);
                }
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::GoToPortsConfig => {
                self.active_app = ActiveApp::PortsConfig;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::FindInPage => {
                self.left_rail_state.close_all_menus();
                self.find_in_page.open_with_restore(prev_focus);
                focus_handled = true;
            }
            PaletteAction::NewPrReview => {
                self.active_app = ActiveApp::Missions;
                self.left_rail_state.close_all_menus();
                self.new_pr_modal.open(prev_focus, None);
                focus_handled = true;
            }
            PaletteAction::StartNextPass => {
                self.active_app = ActiveApp::Missions;
                if let Some(m_id) = self.selected_mission_id {
                    self.start_next_pass(m_id, tokens);
                    request_form_entry_focus(ctx);
                    focus_handled = true;
                } else {
                    self.feedback
                        .push_toast("Select a task first", tokens.accent_amber);
                }
            }
            PaletteAction::DuplicateCurrentPr => {
                self.active_app = ActiveApp::Missions;
                if let Some(m_id) = self.selected_mission_id {
                    self.duplicate_pr_review(m_id, tokens);
                    request_form_entry_focus(ctx);
                    focus_handled = true;
                } else {
                    self.feedback
                        .push_toast("Select a task first", tokens.accent_amber);
                }
            }
            PaletteAction::CopyPromptAndWrite => {
                self.action_copy_prompt_and_write(ctx, tokens, None);
            }
            PaletteAction::CopyFullPrompt => {
                self.action_copy_full_prompt(ctx, tokens, None);
            }
            PaletteAction::MarkMissionDone => {
                self.action_toggle_done(ctx, tokens, Some(ctx.content_rect().center()));
                focus_handled = true;
            }
            PaletteAction::ToggleTheme => {
                self.data.settings.theme = self.data.settings.theme.toggle();
                self.dirty = true;
            }
            PaletteAction::ToggleSprint => {
                self.toggle_sprint_with_toast(tokens);
            }
            PaletteAction::CycleWorkspaceFocus => {
                cycle_workspace_focus(ctx, true);
                focus_handled = true;
            }
            PaletteAction::ExportAgentsMd => {
                let target_repo = self
                    .selected_mission_id
                    .and_then(|id| self.data.missions.iter().find(|m| m.id == id))
                    .and_then(|m| m.repo_id)
                    .or(self.repos_state.selected_repo_id)
                    .and_then(|rid| self.data.repos.iter().find(|r| r.id == rid));
                if let Some(repo) = target_repo {
                    let md = crate::compiler::render_agents_md(repo);
                    self.copy_text_safe(ctx, &md);
                    self.feedback.spawn_burst(
                        ctx.content_rect().center(),
                        &[tokens.accent_primary, tokens.accent_sky, tokens.accent_mint],
                        22,
                    );
                    self.feedback.push_toast(
                        format!("Copied AGENTS.md ({})", repo.name),
                        tokens.accent_mint,
                    );
                } else {
                    self.feedback
                        .push_toast("No repo selected", tokens.accent_amber);
                }
            }
            PaletteAction::NewRepo => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                let repo = make_blank_repo();
                let new_id = repo.id;
                self.data.repos.push(repo);
                self.repos_state.selected_repo_id = Some(new_id);
                self.repos_state.clear_inline_editors();
                self.active_app = ActiveApp::Missions;
                self.main_view = MainView::Repos;
                request_focus_slot(ctx, FOCUS_SLOT_REPO_NAME);
                self.dirty = true;
                self.feedback.push_toast("Repo added", tokens.accent_mint);
                focus_handled = true;
            }
            PaletteAction::NewPlaybook => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                let playbook = make_blank_playbook();
                let new_id = playbook.id;
                self.data.playbooks.push(playbook);
                self.playbooks_state.selected_playbook_id = Some(new_id);
                self.active_app = ActiveApp::Missions;
                self.main_view = MainView::Playbooks;
                request_focus_slot(ctx, FOCUS_SLOT_PLAYBOOK_NAME);
                self.dirty = true;
                self.feedback.push_toast("Playbook created", tokens.accent_mint);
                focus_handled = true;
            }
            PaletteAction::GoToRepos => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                self.active_app = ActiveApp::Missions;
                self.main_view = MainView::Repos;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::GoToPlaybooks => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                self.active_app = ActiveApp::Missions;
                self.main_view = MainView::Playbooks;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::SelectMission(id) => {
                if self.selected_mission_id != Some(id) {
                    self.save_current_mission_step();
                }
                let had_unread = self
                    .data
                    .missions
                    .iter()
                    .any(|m| m.id == id && m.has_unread_reports);
                self.active_app = ActiveApp::Missions;
                self.return_wizard_step = None;
                self.set_selected_mission(Some(id));
                self.sync_sidebar_filter_for_mission(id);
                if had_unread {
                    self.set_wizard_step(WizardStep::Step3Copy);
                } else {
                    let step = self
                        .data
                        .missions
                        .iter()
                        .find(|m| m.id == id)
                        .map(|m| self.resolve_step_for_mission(m))
                        .unwrap_or(WizardStep::Step1Repo);
                    self.main_view = MainView::Wizard(step);
                }
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::SwitchRepo(repo_id) => {
                let default_playbook = self
                    .data
                    .repos
                    .iter()
                    .find(|repo| repo.id == repo_id)
                    .and_then(|repo| {
                        repo.default_playbook_id.map(|playbook_id| {
                            let fresh_review = self
                                .data
                                .playbooks
                                .iter()
                                .find(|playbook| playbook.id == playbook_id)
                                .map(|playbook| playbook.fresh_review);
                            (playbook_id, fresh_review)
                        })
                    });
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    if m.is_fast_mode() {
                        self.feedback
                            .push_toast("Fast tasks use inline repo", tokens.accent_amber);
                    } else {
                        m.repo_id = Some(repo_id);
                        m.playbook_id = default_playbook.map(|(playbook_id, _)| playbook_id);
                        if let Some((_, Some(fresh_review))) = default_playbook {
                            m.fresh_review = fresh_review;
                        }
                        self.dirty = true;
                    }
                }
                self.repos_state.selected_repo_id = Some(repo_id);
            }
            PaletteAction::SwitchPlaybook(playbook_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    if m.is_fast_mode() {
                        self.feedback
                            .push_toast("Fast tasks use inline repo context", tokens.accent_amber);
                    } else {
                        m.playbook_id = Some(playbook_id);
                        if let Some(playbook) = self
                            .data
                            .playbooks
                            .iter()
                            .find(|playbook| playbook.id == playbook_id)
                        {
                            m.fresh_review = playbook.fresh_review;
                        }
                        self.dirty = true;
                    }
                }
                self.playbooks_state.selected_playbook_id = Some(playbook_id);
            }
            PaletteAction::OpenWorktreeIn(target_id) => {
                let target = self
                    .data
                    .settings
                    .open_targets
                    .iter()
                    .find(|t| t.id == target_id && t.enabled)
                    .cloned();
                let launch_ctx = self.selected_mission_id.and_then(|m_id| {
                    let mission = self.data.missions.iter().find(|m| m.id == m_id)?;
                    WorktreeLaunchContext::from_mission(
                        mission,
                        &self.data.repos,
                        &self.data.playbooks,
                    )
                });
                match (target, launch_ctx) {
                    (Some(target), Some(launch_ctx)) => {
                        if self.data.settings.last_open_target_id.as_deref()
                            != Some(target.id.as_str())
                        {
                            self.data.settings.last_open_target_id = Some(target.id.clone());
                            self.dirty = true;
                        }
                        if !self
                            .wizard_state
                            .start_open_worktree_in(ctx, target, launch_ctx)
                        {
                            self.feedback.push_toast(
                                "Another launcher is already running.",
                                tokens.accent_amber,
                            );
                        }
                    }
                    (_, None) => {
                        self.feedback.push_toast(
                            "Select a worktree or repo on the active task first.",
                            tokens.accent_amber,
                        );
                    }
                    (None, _) => {
                        self.feedback.push_toast(
                            "That launcher is no longer enabled.",
                            tokens.accent_amber,
                        );
                    }
                }
            }
            PaletteAction::CopyAndOpenWorktreeIn(target_id) => {
                let target = self
                    .data
                    .settings
                    .open_targets
                    .iter()
                    .find(|t| t.id == target_id && t.enabled)
                    .cloned();
                let launch_ctx = self.selected_mission_id.and_then(|m_id| {
                    let mission = self.data.missions.iter().find(|m| m.id == m_id)?;
                    WorktreeLaunchContext::from_mission(
                        mission,
                        &self.data.repos,
                        &self.data.playbooks,
                    )
                });
                match (target, launch_ctx) {
                    (Some(target), Some(launch_ctx)) => {
                        self.action_copy_and_open(ctx, tokens, target, launch_ctx, None);
                    }
                    (_, None) => {
                        self.feedback.push_toast(
                            "Select a worktree or repo on the active task first.",
                            tokens.accent_amber,
                        );
                    }
                    (None, _) => {
                        self.feedback.push_toast(
                            "That launcher is no longer enabled.",
                            tokens.accent_amber,
                        );
                    }
                }
            }
            PaletteAction::KillPort(port) => {
                self.ports_state.start_kill_port(ctx, port);
            }
            PaletteAction::ApplyUpdate => {
                self.trigger_update_and_restart(ctx, tokens);
            }
            PaletteAction::CheckForUpdates => self.request_update_check(ctx),
        }

        if !focus_handled && let Some(prev) = prev_focus {
            restore_focus_id(ctx, prev);
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        if self.confirm_modal.is_open()
            || self.new_pr_modal.is_open()
            || self.custom_snooze_modal.is_open()
        {
            return;
        }

        let open_palette = ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K));
        if open_palette {
            if self.command_palette.is_open {
                self.command_palette.close();
                if let Some(prev) = self.command_palette.take_restore_focus() {
                    restore_focus_id(ctx, prev);
                }
            } else {
                self.left_rail_state.close_all_menus();
                let prev_focus = ctx.memory(|m| m.focused());
                self.command_palette.open_with_restore(prev_focus);
            }
            return;
        }

        if self.command_palette.is_open {
            return;
        }

        // Cmd+F / Ctrl+F opens (or re-focuses) the Find-in-Page bar. Handled
        // before the Missions-only guard below so it works across ALL views
        // (Home, PortsConfig, and every Missions view).
        if ctx.input_mut(|i| {
            !i.modifiers.shift
                && !i.modifiers.alt
                && i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
        }) {
            if self.find_in_page.is_open {
                self.find_in_page.refocus_input();
            } else {
                self.left_rail_state.close_all_menus();
                let prev_focus = ctx.memory(|m| m.focused());
                self.find_in_page.open_with_restore(prev_focus);
            }
            return;
        }

        // While the find bar is open, own the Find-in-Page navigation keys.
        // The bar is non-modal: every other page shortcut still works, and
        // the page itself stays fully interactive.
        if self.find_in_page.is_open {
            let rail_menu_open = self.left_rail_state.is_menu_open()
                || self.left_rail_state.is_snooze_menu_open();
            let find_input_focused = ctx.memory(|m| m.has_focus(find_input_id()));
            let mut close_requested = false;
            let mut jump_next = false;
            let mut jump_prev = false;
            ctx.input_mut(|i| {
                let no_cmd_or_alt = !i.modifiers.command && !i.modifiers.alt;
                if !rail_menu_open
                    && no_cmd_or_alt
                    && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                {
                    close_requested = true;
                } else if !i.modifiers.alt
                    && i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::G,
                    )
                {
                    jump_prev = true;
                } else if !i.modifiers.alt
                    && !i.modifiers.shift
                    && i.consume_key(egui::Modifiers::COMMAND, egui::Key::G)
                {
                    jump_next = true;
                } else if no_cmd_or_alt && i.consume_key(egui::Modifiers::SHIFT, egui::Key::F3) {
                    jump_prev = true;
                } else if no_cmd_or_alt && i.consume_key(egui::Modifiers::NONE, egui::Key::F3) {
                    jump_next = true;
                } else if find_input_focused
                    && no_cmd_or_alt
                    && i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter)
                {
                    // Consumed before the find bar's TextEdit renders so focus
                    // STAYS in the find input, exactly like Chrome.
                    jump_prev = true;
                } else if find_input_focused
                    && no_cmd_or_alt
                    && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                {
                    jump_next = true;
                }
            });
            if close_requested {
                self.find_in_page.close();
                if let Some(prev) = self.find_in_page.take_restore_focus() {
                    restore_focus_id(ctx, prev);
                }
                ctx.request_repaint();
                return;
            }
            if jump_next {
                self.find_in_page.next_match();
                ctx.request_repaint();
                return;
            }
            if jump_prev {
                self.find_in_page.prev_match();
                ctx.request_repaint();
                return;
            }
        }

        if self.active_app != ActiveApp::Missions {
            return;
        }

        // Modifiers may already be released by the end of a busy frame.
        // Match the press itself, and never let the editor submit that Enter.
        use egui::Key::{D, Enter, N, Num1, Num2, Num3, O};
        let shortcut = ctx.input_mut(|input| {
            let mut shortcut = None;
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } = event
                    && modifiers.command
                    && !modifiers.alt
                    && matches!(
                        (*key, modifiers.shift),
                        (Enter, _) | (O, true) | (D | N | Num1 | Num2 | Num3, false)
                    )
                {
                    if !repeat {
                        shortcut.get_or_insert((*key, modifiers.shift));
                    }
                    return false;
                }
                true
            });
            shortcut
        });
        let Some((key, shift)) = shortcut else {
            return;
        };
        if key == Enter && shift {
            self.action_copy_full_prompt(ctx, tokens, None);
        } else if key == Enter {
            self.action_copy_prompt_and_write(ctx, tokens, None);
        } else if key == O {
            let launch_ctx = self.selected_mission_id.and_then(|m_id| {
                let mission = self.data.missions.iter().find(|m| m.id == m_id)?;
                WorktreeLaunchContext::from_mission(
                    mission,
                    &self.data.repos,
                    &self.data.playbooks,
                )
            });
            let target = self
                .wizard_state
                .preferred_open_target(&self.data.settings);
            match (target, launch_ctx) {
                (Some(target), Some(launch_ctx)) => {
                    self.action_copy_and_open(ctx, tokens, target, launch_ctx, None);
                }
                (_, None) => {
                    self.feedback.push_toast(
                        "Select a worktree or repo on the active task first.",
                        tokens.accent_amber,
                    );
                }
                (None, _) => {
                    self.feedback.push_toast(
                        "No enabled launcher is available on this machine.",
                        tokens.accent_amber,
                    );
                }
            }
        } else if key == D {
            self.action_toggle_done(ctx, tokens, Some(ctx.content_rect().center()));
        } else if key == N {
            self.left_rail_state.close_all_menus();
            self.open_new_pr_modal(ctx, None);
        } else if let Some(m_id) = self.selected_mission_id {
            if key == Num1 {
                self.set_wizard_step(WizardStep::Step1Repo);
                request_form_entry_focus(ctx);
            } else if key == Num2 {
                self.set_wizard_step(WizardStep::Step2Checks);
                request_form_entry_focus(ctx);
            } else if key == Num3 {
                let already_on_step3 = self.main_view == MainView::Wizard(WizardStep::Step3Copy);
                let lock_reason = self
                    .data
                    .missions
                    .iter()
                    .find(|m| m.id == m_id)
                    .and_then(|m| self.wizard_state.plan_lock_reason(m, &self.data.playbooks));
                if already_on_step3 || lock_reason.is_none() {
                    self.set_wizard_step(WizardStep::Step3Copy);
                    request_form_entry_focus(ctx);
                } else if let Some(reason) = lock_reason {
                    self.feedback.push_toast(reason, tokens.accent_amber);
                }
            }
        }
    }

    fn toggle_sprint(&mut self) -> bool {
        if self.sprint_running {
            self.sprint_running = false;
        } else {
            if self.sprint_remaining.is_zero() {
                let mins = self.data.settings.default_sprint_minutes.max(1);
                self.sprint_remaining = Duration::from_secs(u64::from(mins) * 60);
            }
            self.sprint_running = true;
            self.sprint_session_active = true;
        }
        self.sprint_last_tick = Instant::now();
        self.sync_focus_menu_bar();
        self.sprint_running
    }

    fn toggle_sprint_with_toast(&mut self, tokens: &ThemeTokens) {
        let msg = if self.toggle_sprint() {
            "Sprint started"
        } else {
            "Sprint paused"
        };
        self.feedback.push_toast(msg, tokens.accent_sky);
    }

    fn reset_sprint(&mut self) {
        let mins = self.data.settings.default_sprint_minutes.max(1);
        self.sprint_running = false;
        self.sprint_session_active = false;
        self.sprint_remaining = Duration::from_secs(u64::from(mins) * 60);
        self.sprint_last_tick = Instant::now();
        self.sync_focus_menu_bar();
    }

    fn cycle_sprint_duration(&mut self) {
        self.data.settings.default_sprint_minutes =
            match self.data.settings.default_sprint_minutes {
                0..=5 => 15,
                6..=15 => 25,
                _ => 5,
            };
        self.reset_sprint();
        self.dirty = true;
    }

    fn sync_focus_menu_bar(&mut self) {
        self.focus_menu_bar.sync(self.focus_menu_bar_snapshot());
    }

    fn drain_menu_bar_commands(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        for cmd in self.focus_menu_bar.drain_commands() {
            match cmd {
                MenuBarCommand::CheckForUpdates => self.request_update_check(ctx),
                MenuBarCommand::TogglePauseResume => {
                    self.toggle_sprint_with_toast(tokens);
                }
                MenuBarCommand::Reset => {
                    self.reset_sprint();
                }
                MenuBarCommand::ShowApp => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
    }

    fn tick_sprint_timer(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        let now = Instant::now();
        if !self.sprint_running {
            self.sprint_last_tick = now;
            return;
        }
        let elapsed = now.duration_since(self.sprint_last_tick);
        self.sprint_last_tick = now;
        if self.sprint_remaining > elapsed {
            self.sprint_remaining -= elapsed;
        } else {
            self.sprint_remaining = Duration::ZERO;
            self.sprint_running = false;
            self.sync_focus_menu_bar();
            self.feedback.spawn_burst(
                ctx.content_rect().center_top() + egui::vec2(0.0, 48.0),
                &[tokens.accent_amber, tokens.accent_mint, tokens.accent_primary],
                36,
            );
            self.feedback.push_toast("Sprint done", tokens.accent_mint);
            self.desktop_notifier.notify(
                "Focus Sprint Complete",
                "Your ShipDeck focus sprint has finished.",
            );
        }
    }

    fn viewed_report_task(&self) -> Option<Uuid> {
        self.selected_mission_id.filter(|_| self.is_on_step3())
    }

    fn poll_external_mission_changes(&mut self, tokens: &ThemeTokens, viewing_step3_id: Option<Uuid>) {
        if let Some(deadline) = self.retry_save_at {
            // Never reload on top of unsaved edits after a failed write.
            if Instant::now() >= deadline {
                self.dirty = true;
            }
            return;
        }
        if self.dirty || self.last_disk_sync.elapsed() < REPORT_POLL_INTERVAL {
            return;
        }
        self.reload_external_missions(tokens, viewing_step3_id);
    }

    pub fn poll_external_mission_changes_now(&mut self, tokens: &ThemeTokens) {
        self.reload_external_missions(tokens, self.viewed_report_task());
    }

    fn reload_external_missions(&mut self, tokens: &ThemeTokens, viewing_step3_id: Option<Uuid>) {
        self.last_disk_sync = Instant::now();

        let changed = file_mtime(&self.storage.missions_index_path()) != self.known_missions_mtime;
        if self.retry_save_at.is_some()
            || (!changed && !self.storage.has_matching_report(&self.data.missions))
        {
            return;
        }
        if let Err(error) = self.sync_missions(false, tokens, viewing_step3_id) {
            self.feedback
                .push_toast(format!("Report sync failed: {error}"), tokens.accent_coral);
            return;
        }
        for other in self.panes.values_mut() {
            other.preview = None;
        }
        self.reconcile_split();
        // The reload may not flag `dirty`, so drop the Step 3 prompt cache explicitly.
        self.cached_step3_compiled = None;
        if let Some(sel_id) = self.selected_mission_id
            && !self.data.missions.iter().any(|m| m.id == sel_id)
        {
            let filter = self.sidebar_filter;
            let fallback = self
                .data
                .missions
                .iter()
                .find(|m| match filter {
                    SidebarFilter::Active => {
                        !is_mission_group_done_in(&self.data.missions, m.group_key())
                    }
                    SidebarFilter::Done => {
                        is_mission_group_done_in(&self.data.missions, m.group_key())
                    }
                    SidebarFilter::All => true,
                })
                .map(|m| m.id);
            self.set_selected_mission(fallback);
        }
        self.prune_task_drafts();
    }

    /// One transaction for both the idle poll and interactive saves. Don't
    /// publish reports, notify, or consume inbox files on a failed write.
    fn sync_missions(
        &mut self,
        local_changes: bool,
        tokens: &ThemeTokens,
        viewing: Option<Uuid>,
    ) -> Result<(), String> {
        let storage = &self.storage;
        let mut notices = Vec::new();
        let mut done_title = None;
        let (missions, mtime) = storage.with_missions_lock(|| {
            let mut missions = if local_changes {
                let mut working = self.data.missions.clone();
                storage.try_merge_external_mission_reports(&mut working)?;
                working
            } else {
                storage.load_missions()?
            };
            let batch = storage.stage_report_inbox(&mut missions);
            let mut needs_write = local_changes || batch.added > 0;
            let previous: HashMap<_, _> = self.data.missions.iter().map(|m| (m.id, m)).collect();
            for mission in &mut missions {
                let Some(old) = previous.get(&mission.id) else {
                    continue;
                };
                if let Some(report) = mission
                    .reports
                    .iter()
                    .rev()
                    .find(|r| !old.reports.iter().any(|prior| prior.id == r.id))
                {
                    if viewing != Some(mission.id) && !mission.has_unread_reports {
                        mission.has_unread_reports = true;
                        needs_write = true;
                    }
                    notices.push(ReportNotice::new(
                        mission,
                        mission.display_label(&self.data.playbooks, "Task"),
                        report,
                    ));
                }
            }
            if !local_changes && notices.is_empty() {
                done_title = missions.iter().find_map(|m| {
                    let old = previous.get(&m.id)?;
                    ((old.status != m.status || old.mission_done != m.mission_done)
                        && is_mission_group_done_in(&missions, m.group_key())
                        && !is_mission_group_done_in(&self.data.missions, old.group_key()))
                    .then(|| m.display_label(&self.data.playbooks, "Task"))
                });
            }
            if needs_write {
                storage.save_missions(&missions)?;
            }
            batch.acknowledge();
            Ok((missions, file_mtime(&storage.missions_index_path())))
        })?;

        if !local_changes {
            // An external writer can also replace the row under a live edit.
            // Recover its text using the same original-row check as a restart.
            let reconcile = |id, state: &mut WizardState| {
                if state.has_plan_edit()
                    && let Some(old) = self.data.missions.iter().find(|m| m.id == id)
                    && let Some(new) = missions.iter().find(|m| m.id == id)
                    && (old.extra_checks != new.extra_checks || old.carried_checks != new.carried_checks)
                {
                    state.restore_task_draft(Some(new), state.task_draft(old));
                }
            };
            if let Some(id) = self.selected_mission_id {
                reconcile(id, &mut self.wizard_state);
            }
            for (&id, pane) in &mut self.panes {
                reconcile(id, &mut pane.state);
            }
        }
        self.known_missions_mtime = mtime;
        self.last_persisted.missions = missions.clone();
        self.data.missions = missions;
        self.cached_step3_compiled = None;
        if let Some(first) = notices.first() {
            if let Some(m) = self.data.missions.iter().find(|m| m.id == first.mission) {
                let title = m.display_label(&self.data.playbooks, "Task");
                self.feedback
                    .push_toast(format!("Report: {title}"), tokens.accent_sky);
            }
            for notice in notices {
                notice.send(self.desktop_notifier.as_ref());
            }
        } else if let Some(title) = done_title {
            self.feedback
                .push_toast(format!("Done: {title}"), tokens.accent_mint);
        }
        Ok(())
    }

    fn collect_workspace_port_hints(&self) -> Vec<WorkspacePortHint> {
        let mut hints = Vec::new();
        for m in &self.data.missions {
            if is_mission_group_done_in(&self.data.missions, m.group_key()) {
                continue;
            }
            let task_label = m.display_label(&self.data.playbooks, "Task");
            if let Some(wt_path) = &m.worktree_path {
                let label = if !m.branch.trim().is_empty() {
                    format!("{task_label} ({})", m.branch.trim())
                } else {
                    task_label
                };
                hints.push(WorkspacePortHint {
                    label,
                    path: wt_path.clone(),
                });
            }
        }
        for repo in &self.data.repos {
            if let Some(path) = &repo.local_path {
                let label = if !repo.name.trim().is_empty() {
                    repo.name.trim().to_string()
                } else {
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Repo")
                        .to_string()
                };
                hints.push(WorkspacePortHint {
                    label,
                    path: path.clone(),
                });
            }
        }
        for m in &self.data.missions {
            if is_mission_group_done_in(&self.data.missions, m.group_key()) {
                continue;
            }
            if let Some(attached) = &m.attached_repo_path {
                let label = m
                    .attached_repo_display_name()
                    .map(str::to_string)
                    .unwrap_or_else(|| m.display_label(&self.data.playbooks, "Task"));
                hints.push(WorkspacePortHint {
                    label,
                    path: attached.clone(),
                });
            }
        }
        hints
    }

    fn accepts_task_drops(&self) -> bool {
        self.active_app == ActiveApp::Missions
            && matches!(self.main_view, MainView::Wizard(_))
            && !self.command_palette.is_open
            && !self.confirm_modal.is_open()
            && !self.new_pr_modal.is_open()
            && !self.custom_snooze_modal.is_open()
    }

    fn handle_drag_and_drop(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        if !self.accepts_task_drops() {
            return;
        }
        let Some(m_id) = self.selected_mission_id else {
            return;
        };

        let (hovered_files, dropped_files) =
            ctx.input(|i| (i.raw.hovered_files.clone(), i.raw.dropped_files.clone()));

        if !hovered_files.is_empty() {
            let screen = ctx.content_rect();
            egui::Area::new(egui::Id::unique("shipdeck_dnd_overlay"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let painter = ui.painter();
                    painter.rect_filled(
                        screen,
                        egui::CornerRadius::ZERO,
                        color_with_alpha(tokens.bg_canvas, if tokens.is_dark { 170 } else { 155 }),
                    );
                    painter.rect_stroke(
                        screen.shrink(12.0),
                        egui::CornerRadius::same(14),
                        egui::Stroke::new(2.0, color_with_alpha(tokens.accent_primary, 200)),
                        egui::StrokeKind::Inside,
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(screen), |ui| {
                        ui.centered_and_justified(|ui| {
                            Frame::new()
                                .fill(tokens.bg_surface)
                                .stroke(egui::Stroke::new(1.5, tokens.accent_primary))
                                .corner_radius(egui::CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(20, 14))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(
                                            "Drop folder to attach repo · Drop PNG image to attach reference · Drop repo file to add Starting File",
                                        )
                                        .size(13.5)
                                        .strong()
                                        .color(tokens.text_primary),
                                    );
                                });
                        });
                    });
                });
        }

        for file in dropped_files {
            let path = file.path().to_path_buf();
            if path.as_os_str().is_empty() {
                continue;
            }
            if path.is_dir() {
                match crate::repo_inspect::inspect_git_workspace(&path) {
                    Ok(info) => {
                        if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id) {
                            info.apply_to_mission(m, &path, None);
                            let stored_path = m
                                .attached_repo_path
                                .clone()
                                .unwrap_or_else(|| path.clone());
                            self.wizard_state.attached_repo_path_buf =
                                stored_path.display().to_string();
                            self.wizard_state.invalidate_attached_git_cache();
                            let wt_count = info.worktrees.len();
                            let toast_msg = if info.is_git_repo && wt_count > 1 {
                                format!(
                                    "Attached folder '{}' — {} checkouts detected",
                                    info.repo_name, wt_count
                                )
                            } else if info.is_git_repo {
                                if let Some(wt) = info.default_checkout() {
                                    format!(
                                        "Attached folder '{}' ({})",
                                        info.repo_name,
                                        wt.branch_label()
                                    )
                                } else {
                                    format!("Attached folder '{}'", info.repo_name)
                                }
                            } else {
                                format!("Attached folder '{}'", info.repo_name)
                            };
                            self.dirty = true;
                            self.feedback.push_toast(toast_msg, tokens.accent_mint);
                        }
                    }
                    Err(err) => {
                        self.feedback.push_toast(err, tokens.accent_coral);
                    }
                }
            } else if crate::storage::reference_images::is_supported_image_path(&path) {
                match crate::storage::reference_images::save_from_file(
                    self.storage.root_dir(),
                    &path,
                ) {
                    Ok(saved) => {
                        let md = crate::storage::reference_images::markdown(&saved);
                        if !self.wizard_state.checks.draft.is_empty()
                            && !self.wizard_state.checks.draft.ends_with('\n')
                        {
                            self.wizard_state.checks.draft.push('\n');
                        }
                        self.wizard_state.checks.draft.push_str(&md);
                        if self.main_view != MainView::Wizard(WizardStep::Step2Checks) {
                            self.return_wizard_step = None;
                            self.set_wizard_step(WizardStep::Step2Checks);
                        }
                        self.feedback
                            .push_toast("Attached reference image", tokens.accent_mint);
                    }
                    Err(err) => {
                        self.feedback.push_toast(err, tokens.accent_coral);
                    }
                }
            } else if path.is_file() {
                let working_dir = self
                    .data
                    .missions
                    .iter()
                    .find(|m| m.id == m_id)
                    .and_then(|m| {
                        let repo = m.resolve_repo(&self.data.repos);
                        m.effective_working_dir(repo).map(Path::to_path_buf)
                    });
                let entry = resolve_dropped_starting_file(&path, working_dir.as_deref());
                if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                    && !m.reference_files.iter().any(|existing| existing == &entry)
                {
                    m.reference_files.push(entry.clone());
                    self.dirty = true;
                    self.feedback.push_toast(
                        format!("Added starting file {entry}"),
                        tokens.accent_sky,
                    );
                }
            }
        }
    }

    fn copy_text_safe(&self, ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_owned());
        let _ = clipboard::copy_to_clipboard(text);
    }

    fn persist_now(&mut self, tokens: &ThemeTokens, viewing_step3_id: Option<Uuid>) {
        self.retry_save_at = None;
        let dirty = DirtyStores::diff(&self.data, &self.last_persisted);
        if !dirty.any() {
            self.dirty = false;
            return;
        }

        // Keep the last recovery draft on disk until the committed task is safe.
        if dirty.missions
            && let Err(err) = self.sync_missions(true, tokens, viewing_step3_id)
        {
            self.feedback
                .push_toast(format!("Save error: {err}"), tokens.accent_coral);
            self.retry_save_at = Some(Instant::now() + REPORT_POLL_INTERVAL);
            self.dirty = false;
            return;
        }
        if dirty.settings {
            match self.storage.save_settings(&self.data.settings) {
                Ok(()) => self.last_persisted.settings = self.data.settings.clone(),
                Err(err) => self
                    .feedback
                    .push_toast(format!("Save error: {err}"), tokens.accent_coral),
            }
        }
        if dirty.repos {
            match self.storage.save_repos(&self.data.repos) {
                Ok(()) => self.last_persisted.repos = self.data.repos.clone(),
                Err(err) => self
                    .feedback
                    .push_toast(format!("Save error: {err}"), tokens.accent_coral),
            }
        }
        if dirty.playbooks {
            match self.storage.save_playbooks(&self.data.playbooks) {
                Ok(()) => self.last_persisted.playbooks = self.data.playbooks.clone(),
                Err(err) => self
                    .feedback
                    .push_toast(format!("Save error: {err}"), tokens.accent_coral),
            }
        }

        if (dirty.settings && self.data.settings != self.last_persisted.settings)
            || (dirty.repos && self.data.repos != self.last_persisted.repos)
            || (dirty.playbooks && self.data.playbooks != self.last_persisted.playbooks)
        {
            self.retry_save_at = Some(Instant::now() + REPORT_POLL_INTERVAL);
        }
        self.dirty = false;
    }
}

fn resolve_dropped_starting_file(file_path: &Path, working_dir: Option<&Path>) -> String {
    if let Some(root) = working_dir {
        if let Ok(rel) = file_path.strip_prefix(root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
        if let (Ok(c_file), Ok(c_root)) =
            (std::fs::canonicalize(file_path), std::fs::canonicalize(root))
            && let Ok(rel) = c_file.strip_prefix(&c_root)
        {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    file_path.display().to_string()
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn resolve_step_for_mission_with_playbooks(
    mission: &Mission,
    playbooks: &[crate::model::Playbook],
) -> WizardStep {
    let step = mission
        .last_step
        .unwrap_or_else(|| default_step_for_mission(mission));
    if step == WizardStep::Step3Copy
        && !matches!(mission.status, MissionStatus::Dispatched | MissionStatus::Done)
        && !mission_has_step2_plan(mission, playbooks)
    {
        WizardStep::Step2Checks
    } else {
        step
    }
}

pub fn default_step_for_mission(mission: &Mission) -> WizardStep {
    match mission.status {
        MissionStatus::Dispatched | MissionStatus::Done => WizardStep::Step3Copy,
        MissionStatus::Queued | MissionStatus::Reviewing => {
            if mission.is_follow_up_pass() || !mission.carried_checks.is_empty() {
                WizardStep::Step2Checks
            } else {
                WizardStep::Step1Repo
            }
        }
    }
}

impl eframe::App for ShipDeckApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick_background_focus(ctx);
        // Only the running desktop app schedules network work, never headless renders.
        if let Some(result) = self.installer.poll() {
            match result {
                Ok(()) => {
                    // The running executable was replaced in place. Reuse the local
                    // monitor's relaunch path without copying the bundle a second time.
                    self.update_monitor.check_now();
                    self.feedback.push_toast(
                        "Update installed. Restart when ready.",
                        self.current_tokens.accent_mint,
                    );
                }
                Err(err) => self.feedback.push_toast(
                    format!("Update failed: {err}"),
                    self.current_tokens.accent_coral,
                ),
            }
        }
        if self.installer.progress.is_none()
            && let Some(notice) = self.release_checker.tick(ctx)
        {
            let (message, color) = match notice {
                Ok(message) => (message, self.current_tokens.accent_mint),
                Err(message) => (message, self.current_tokens.accent_coral),
            };
            self.feedback.push_toast(message, color);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_in_ui(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.sync_drafts(true);
        if self.dirty || self.retry_save_at.is_some() {
            let tokens = self.current_tokens;
            self.persist_now(&tokens, self.viewed_report_task());
        }
        self.focus_menu_bar.clear();
    }
}

/// Moves every mission in `source_group_key` before or immediately after the
/// first contiguous run of `target_group_key` so sidebar group order updates
/// deterministically without scattering passes of either series.
fn reorder_mission_group_in_vec(
    missions: &mut Vec<Mission>,
    source_group_key: Uuid,
    target_group_key: Uuid,
    insert_after: bool,
) -> bool {
    if source_group_key == target_group_key {
        return false;
    }
    let mut moved: Vec<Mission> = Vec::new();
    let mut remaining: Vec<Mission> = Vec::with_capacity(missions.len());
    for mission in missions.drain(..) {
        if mission.group_key() == source_group_key {
            moved.push(mission);
        } else {
            remaining.push(mission);
        }
    }
    if moved.is_empty() {
        *missions = remaining;
        return false;
    }
    let Some(first_target_idx) = remaining
        .iter()
        .position(|m| m.group_key() == target_group_key)
    else {
        remaining.extend(moved);
        *missions = remaining;
        return false;
    };
    let insert_idx = if insert_after {
        let mut end = first_target_idx + 1;
        while end < remaining.len() && remaining[end].group_key() == target_group_key {
            end += 1;
        }
        end
    } else {
        first_target_idx
    };
    remaining.splice(insert_idx..insert_idx, moved);
    *missions = remaining;
    true
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use uuid::Uuid;

    use super::{MainView, ShipDeckApp, WizardStep};
    use crate::menu_bar::{FocusMenuBar, FocusMenuBarSnapshot, MenuBarCommand};
    use crate::model::ReportVerdict;
    use crate::storage::StorageManager;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let path = std::env::temp_dir().join(format!("shipdeck_{prefix}_{}", Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn cleanup_tracks_its_pane_and_survives_close_without_duplicate_workers() {
        let tmp = TempDir::new("split_cleanup");
        let mut app = ShipDeckApp::new(StorageManager::with_root(&tmp.0));
        let [first, second] = [Uuid::new_v4(), Uuid::new_v4()];
        app.data.missions = [first, second]
            .map(|id| crate::model::Mission { id, ..Default::default() })
            .into();
        app.set_selected_mission(Some(first));
        app.open_split(second);
        let ctx = egui::Context::default();
        let tokens = app.current_tokens;
        // The main-checkout guard rejects this without invoking Git. The result
        // stays queued until the next frame, independent of thread scheduling.
        let path = tmp.0.join("detached");
        let cleanup = |mission_id| super::DeleteTarget::WorktreeCleanup {
            mission_id,
            main_repo_root: path.clone(),
            worktree_path: path.clone(),
            branch: " ".into(),
        };
        app.execute_delete(&ctx, cleanup(first), &tokens);
        assert!(!app.wizard_state.is_wt_mutating());
        assert!(app.panes[&first].state.is_wt_mutating());
        app.focus_pane(first);
        app.close_pane(first);
        app.execute_delete(&ctx, cleanup(second), &tokens);
        assert!(!app.wizard_state.is_wt_mutating());
        assert_eq!(app.active_deletions().collect::<Vec<_>>(), [(path.as_path(), "detached")]);
    }

    #[test]
    fn deleting_either_split_task_keeps_the_surviving_editor() {
        for delete_focused in [false, true] {
            let tmp = TempDir::new("split_delete");
            let mut app = ShipDeckApp::new(StorageManager::with_root(&tmp.0));
            let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
            app.data.missions = ids
                .into_iter()
                .map(|id| crate::model::Mission {
                    id,
                    ..Default::default()
                })
                .collect();
            app.set_selected_mission(Some(ids[0]));
            app.wizard_state.checks.draft = "left".into();
            app.open_split(ids[2]);
            app.wizard_state.checks.draft = "right".into();
            let target = if delete_focused {
                super::DeleteTarget::Mission { mission_id: ids[2] }
            } else {
                super::DeleteTarget::MissionSeries { series_key: ids[0] }
            };
            let tokens = app.current_tokens;
            app.execute_delete(&egui::Context::default(), target, &tokens);
            assert!(app.layout.is_none());
            assert_eq!(
                app.selected_mission_id,
                Some(if delete_focused { ids[0] } else { ids[2] })
            );
            assert_eq!(
                app.wizard_state.checks.draft,
                if delete_focused { "left" } else { "right" }
            );
        }
    }

    #[test]
    fn task_drafts_survive_selection_changes_and_deleted_tasks_are_pruned() {
        let tmp = TempDir::new("task_drafts");
        let mut app = ShipDeckApp::new(StorageManager::with_root(&tmp.0));
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        app.data.missions.extend([
            crate::model::Mission {
                id: first,
                ..Default::default()
            },
            crate::model::Mission {
                id: second,
                ..Default::default()
            },
        ]);
        app.set_selected_mission(Some(first));

        app.wizard_state.checks.draft = "Unsaved requirement".into();
        app.wizard_state.draft_report_agent = "Reviewer".into();
        app.wizard_state.draft_report_verdict = ReportVerdict::Blocked;
        app.wizard_state.draft_report_summary = "Still investigating".into();
        app.wizard_state.draft_report_finding = "Potential regression".into();
        app.wizard_state.draft_finding_severity = crate::model::FindingSeverity::Blocker;
        app.wizard_state.draft_finding_title = "Nil pointer deref".into();
        app.wizard_state.draft_finding_location = "src/auth.rs:42".into();
        app.wizard_state.draft_finding_details = "Guard missing before unwrap".into();
        app.wizard_state.draft_report_findings = vec![crate::model::ReportFinding {
            severity: crate::model::FindingSeverity::Minor,
            title: "Tighten error message".into(),
            file: Some("src/lib.rs".into()),
            line: Some(10),
            details: "Include path".into(),
        }];
        app.set_selected_mission(Some(second));
        assert!(app.wizard_state.checks.draft.is_empty());
        assert_eq!(
            app.wizard_state.draft_finding_severity,
            crate::model::FindingSeverity::Major
        );
        assert!(app.wizard_state.draft_finding_title.is_empty());
        assert!(app.wizard_state.draft_report_findings.is_empty());
        app.wizard_state.checks.draft = "Second task draft".into();
        app.set_selected_mission(Some(first));

        assert_eq!(app.wizard_state.checks.draft, "Unsaved requirement");
        assert_eq!(app.wizard_state.draft_report_agent, "Reviewer");
        assert_eq!(
            app.wizard_state.draft_report_verdict,
            ReportVerdict::Blocked
        );
        assert_eq!(app.wizard_state.draft_report_summary, "Still investigating");
        assert_eq!(
            app.wizard_state.draft_report_finding,
            "Potential regression"
        );
        assert_eq!(
            app.wizard_state.draft_finding_severity,
            crate::model::FindingSeverity::Blocker
        );
        assert_eq!(app.wizard_state.draft_finding_title, "Nil pointer deref");
        assert_eq!(app.wizard_state.draft_finding_location, "src/auth.rs:42");
        assert_eq!(
            app.wizard_state.draft_finding_details,
            "Guard missing before unwrap"
        );
        assert_eq!(app.wizard_state.draft_report_findings.len(), 1);
        assert_eq!(
            app.wizard_state.draft_report_findings[0].title,
            "Tighten error message"
        );

        app.data.missions.retain(|m| m.id != second);
        app.prune_task_drafts();
        assert!(!app.data.settings.task_drafts.contains_key(&second));
    }

    #[test]
    fn closing_flushes_each_pass_draft_and_never_applies_a_stale_row_edit() {
        let temp = TempDir::new("draft_exit");
        let storage = StorageManager::with_root(&temp.0);
        let first = crate::model::Mission {
            extra_checks: vec!["Saved requirement".into()],
            ..Default::default()
        };
        let first_id = first.id;
        let second = first.create_next_pass(2, first_id);
        let second_id = second.id;
        storage.save_missions(&[first, second]).unwrap();
        let mut app = ShipDeckApp::new(storage.clone());
        app.wizard_state.checks.draft = "New unsaved requirement".into();
        app.open_split(second_id);
        app.wizard_state.draft_report_summary = "Partially verified".into();
        app.wizard_state
            .draft_report_findings
            .push(crate::model::ReportFinding {
                title: "Needs attention".into(),
                ..Default::default()
            });
        app.wizard_state.editing_carried_check_idx = Some(0);
        app.wizard_state.editing_carried_check_buf = "Pending revision".into();
        eframe::App::on_exit(&mut app, None);

        let mut reopened = ShipDeckApp::new(storage.clone());
        assert_eq!(reopened.selected_mission_id, Some(second_id));
        assert!(reopened.wizard_state.add_report_open);
        assert_eq!(
            reopened.wizard_state.draft_report_summary,
            "Partially verified"
        );
        assert_eq!(
            reopened.wizard_state.draft_report_findings[0].title,
            "Needs attention"
        );
        assert_eq!(reopened.wizard_state.editing_carried_check_idx, Some(0));
        assert!(
            !reopened
                .compiled_selected()
                .unwrap()
                .mission_md
                .contains("Pending revision")
        );
        reopened.set_selected_mission(Some(first_id));
        assert_eq!(
            reopened.wizard_state.checks.draft,
            "New unsaved requirement"
        );
        assert!(!reopened.wizard_state.add_report_open);
        assert!(reopened.wizard_state.draft_report_summary.is_empty());

        let mut live = ShipDeckApp::new(storage.clone());
        let mut missions = storage.load_missions().unwrap();
        missions[1].carried_checks[0].text = "Replaced elsewhere".into();
        storage.save_missions(&missions).unwrap();
        let tokens = live.current_tokens;
        live.sync_missions(false, &tokens, None).unwrap();
        assert_eq!(live.wizard_state.editing_carried_check_idx, None);
        assert_eq!(live.wizard_state.checks.draft, "Pending revision");

        let recovered = ShipDeckApp::new(storage);
        assert_eq!(recovered.wizard_state.editing_carried_check_idx, None);
        assert_eq!(recovered.wizard_state.checks.draft, "Pending revision");
    }

    #[test]
    fn failed_task_save_keeps_inbox_and_edits_until_retry() {
        let temp = TempDir::new("report_retry");
        let storage = StorageManager::with_root(&temp.0);
        let task = crate::model::Mission::default();
        let id = task.id;
        storage.save_missions(&[task]).unwrap();
        let mut app = ShipDeckApp::new(storage.clone());
        let tokens = app.current_tokens;
        app.data.missions[0].title = "Preserve my edits".into();
        app.dirty = true;
        std::fs::create_dir_all(storage.report_inbox_dir()).unwrap();
        let drop = storage.report_inbox_dir().join("reply.toml");
        std::fs::write(&drop, format!("task_id = \"{id}\"\nsummary = \"Verified\"")).unwrap();
        storage
            .with_missions_lock(|| {
                app.persist_now(&tokens, None);
                Ok(())
            })
            .unwrap();
        assert!(app.retry_save_at.is_some());
        assert!(drop.exists());
        assert!(app.data.missions[0].reports.is_empty());
        app.poll_external_mission_changes_now(&tokens);
        assert_eq!(app.data.missions[0].title, "Preserve my edits");
        app.retry_save_at = Some(Instant::now());
        app.poll_external_mission_changes(&tokens, None);
        assert!(app.dirty);
        app.persist_now(&tokens, None);
        assert!(!drop.exists());
        assert!(app.retry_save_at.is_none());
        let saved = storage.load_missions().unwrap();
        assert_eq!(saved[0].title, "Preserve my edits");
        assert_eq!(saved[0].reports.len(), 1);
        assert!(saved[0].has_unread_reports);
    }

    #[test]
    fn both_copy_actions_route_unsaved_requirement_to_plan() {
        let tmp = TempDir::new("copy_draft_guard");
        let mut app = ShipDeckApp::new(StorageManager::with_root(&tmp.0));
        let id = Uuid::new_v4();
        app.data.missions.push(crate::model::Mission {
            id,
            ..Default::default()
        });
        app.set_selected_mission(Some(id));
        let ctx = egui::Context::default();
        let tokens = app.current_tokens;

        app.wizard_state.checks.draft = "Unsaved".into();
        app.action_copy_full_prompt(&ctx, &tokens, None);
        assert_eq!(app.active_app, super::ActiveApp::Missions);
        assert_eq!(app.main_view, MainView::Wizard(WizardStep::Step2Checks));

        app.main_view = MainView::Wizard(WizardStep::Step3Copy);
        app.wizard_state.checks.draft = "Still unsaved".into();
        app.action_copy_prompt_and_write(&ctx, &tokens, None);
        assert_eq!(app.main_view, MainView::Wizard(WizardStep::Step2Checks));
    }

    #[test]
    fn pending_requirement_locks_prompt_even_when_saved_checks_exist() {
        let mission = crate::model::Mission {
            extra_checks: vec!["Saved check".into()],
            ..Default::default()
        };
        assert_eq!(
            crate::ui::wizard::step2_lock_reason(&mission, &[], "Unsaved requirement"),
            Some("Click Add to save your requirement to continue")
        );
        assert_eq!(
            crate::ui::wizard::step2_lock_reason(&mission, &[], ""),
            None
        );
    }

    #[test]
    fn tick_snoozes_clears_stale_done_wakes_expired_and_keeps_future_passes() {
        let tmp = TempDir::new("tick_snoozes");
        let mut app = ShipDeckApp::new(StorageManager::with_root(&tmp.0));
        let now = jiff::Timestamp::now();
        let expired = jiff::Timestamp::from_second(now.as_second() - 120).unwrap();
        let future = jiff::Timestamp::from_second(now.as_second() + 3600).unwrap();
        let stale = Uuid::new_v4();
        let sleeping = Uuid::new_v4();
        let waking = Uuid::new_v4();
        let pass = |series_id, mission_done, snoozed_until| crate::model::Mission {
            series_id: Some(series_id),
            mission_done,
            snoozed_until,
            ..Default::default()
        };
        app.data.missions = vec![
            pass(stale, Some(true), Some(future)),
            pass(stale, Some(true), Some(expired)),
            pass(sleeping, Some(false), Some(future)),
            pass(waking, Some(false), None),
            pass(waking, Some(false), Some(expired)),
            pass(waking, Some(false), Some(expired)),
            pass(waking, Some(false), Some(future)),
        ];
        app.data.missions[3].title = "First waking pass".into();
        app.dirty = false;

        let ctx = egui::Context::default();
        let tokens = app.current_tokens;
        app.tick_snoozes(&ctx, &tokens);

        assert!(app.data.missions[0].snoozed_until.is_none());
        assert!(app.data.missions[1].snoozed_until.is_none());
        assert_eq!(app.data.missions[0].mission_done, Some(true));
        assert!(
            app.data.missions[2]
                .snoozed_until
                .is_some_and(|until| until > now)
        );
        assert!(app.data.missions[4].snoozed_until.is_none());
        assert!(app.data.missions[5].snoozed_until.is_none());
        assert!(
            app.data.missions[6]
                .snoozed_until
                .is_some_and(|until| until > now)
        );
        assert_eq!(
            app.feedback.latest_toast_message(),
            Some("Woke \"First waking pass\"")
        );
        assert!(app.dirty);
    }

    struct RecordingMenuBar {
        last: Arc<Mutex<Option<FocusMenuBarSnapshot>>>,
        commands: Arc<Mutex<VecDeque<MenuBarCommand>>>,
    }

    impl FocusMenuBar for RecordingMenuBar {
        fn sync(&mut self, snapshot: FocusMenuBarSnapshot) {
            *self.last.lock().unwrap() = Some(snapshot);
        }

        fn drain_commands(&mut self) -> Vec<MenuBarCommand> {
            self.commands.lock().unwrap().drain(..).collect()
        }

        fn clear(&mut self) {}
    }

    struct RecordingNotifier {
        events: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl crate::notify::DesktopNotifier for RecordingNotifier {
        fn notify(&self, title: &str, body: &str) {
            self.events
                .lock()
                .unwrap()
                .push((title.to_string(), body.to_string()));
        }
    }

    #[test]
    fn minimized_window_delivers_and_persists_unread_reports_and_snooze_wakes_once() {
        use crate::notify::{DesktopNotifier, Destination};

        #[derive(Default)]
        struct Clicks(VecDeque<Destination>);
        impl DesktopNotifier for Clicks {
            fn notify(&self, _: &str, _: &str) {}
            fn next_click(&mut self) -> Option<Destination> {
                self.0.pop_front()
            }
        }

        let tmp = TempDir::new("background_reports");
        let storage = StorageManager::with_root(&tmp.0);
        let mission = crate::model::Mission {
            title: "Background task".into(),
            snoozed_until: Some(jiff::Timestamp::UNIX_EPOCH),
            ..Default::default()
        };
        let id = mission.id;
        storage.save_missions(&[mission]).unwrap();
        let notifications = Arc::new(Mutex::new(Vec::new()));
        let mut app =
            ShipDeckApp::new(storage).with_desktop_notifier(Box::new(RecordingNotifier {
                events: Arc::clone(&notifications),
            }));
        app.active_app = super::ActiveApp::Missions;
        app.main_view = MainView::Wizard(WizardStep::Step3Copy);
        app.last_disk_sync = Instant::now() - Duration::from_secs(3);
        let inbox = app.storage.report_inbox_dir();
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(
            inbox.join("done.toml"),
            format!("mission_id = \"{id}\"\nagent = \"Codex\"\nverdict = \"complete\"\nsummary = \"Done\"\n"),
        ).unwrap();
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .minimized = Some(true);
        for _ in 0..2 {
            let _ = ctx.run_logic(&input, |ctx| app.tick_background_focus(ctx));
        }
        let saved = app.storage.load_missions().unwrap();
        assert_eq!(saved[0].reports.len(), 1);
        assert!(saved[0].has_unread_reports);
        assert!(saved[0].snoozed_until.is_none());
        let events = notifications.lock().unwrap();
        let titles: Vec<_> = events.iter().map(|(title, _)| title.as_str()).collect();
        assert_eq!(titles, ["Agent Report Ready", "Snooze Ended"]);
        drop(events);

        // Deliver a queued response to a freshly constructed app before its first paint.
        let report = saved[0].reports[0].id;
        let mut reopened = ShipDeckApp::new(StorageManager::with_root(&tmp.0))
            .with_desktop_notifier(Box::new(Clicks(VecDeque::from([Destination::Report(
                id, report,
            )]))));
        reopened.active_app = super::ActiveApp::PortsConfig;
        let output = ctx.run_logic(&input, |ctx| reopened.tick_background_focus(ctx));
        let commands = &output.viewport_commands[&egui::ViewportId::ROOT];
        assert!(commands.contains(&egui::ViewportCommand::Minimized(false)));
        assert!(commands.contains(&egui::ViewportCommand::Focus));
        assert!(reopened.is_on_step3());
        assert_eq!(reopened.wizard_state.scroll_to_report, Some((id, report)));
        assert!(!reopened.data.missions[0].has_unread_reports);
    }

    #[test]
    fn background_focus_completion_restart_and_dismiss_sync_menu_bar() {
        let tmp = TempDir::new("focus_completion");
        let storage = StorageManager::with_root(&tmp.0);
        let last = Arc::new(Mutex::new(None));
        let commands = Arc::new(Mutex::new(VecDeque::new()));
        let notifications = Arc::new(Mutex::new(Vec::new()));
        let mut app = ShipDeckApp::new(storage)
            .with_focus_menu_bar(Box::new(RecordingMenuBar {
                last: Arc::clone(&last),
                commands: Arc::clone(&commands),
            }))
            .with_desktop_notifier(Box::new(RecordingNotifier {
                events: Arc::clone(&notifications),
            }));
        let ctx = egui::Context::default();

        assert_eq!(*last.lock().unwrap(), Some(FocusMenuBarSnapshot::Hidden));

        app.toggle_sprint();
        app.sprint_remaining = Duration::from_millis(1);
        app.sprint_last_tick = Instant::now() - Duration::from_millis(20);
        app.tick_background_focus(&ctx);

        let default_minutes = app.data.settings.default_sprint_minutes.max(1);
        assert_eq!(
            *last.lock().unwrap(),
            Some(FocusMenuBarSnapshot::Done { default_minutes })
        );
        assert!(!app.sprint_running);
        assert!(app.sprint_remaining.is_zero());
        assert_eq!(
            *notifications.lock().unwrap(),
            vec![(
                "Focus Sprint Complete".to_string(),
                "Your ShipDeck focus sprint has finished.".to_string(),
            )]
        );

        commands
            .lock()
            .unwrap()
            .push_back(MenuBarCommand::TogglePauseResume);
        app.tick_background_focus(&ctx);
        assert!(app.sprint_running);
        assert!(app.sprint_remaining.as_secs() >= u64::from(default_minutes) * 60 - 2);
        assert!(matches!(
            *last.lock().unwrap(),
            Some(FocusMenuBarSnapshot::Running { .. })
        ));

        commands.lock().unwrap().push_back(MenuBarCommand::Reset);
        app.tick_background_focus(&ctx);
        assert!(!app.sprint_running);
        assert_eq!(*last.lock().unwrap(), Some(FocusMenuBarSnapshot::Hidden));
    }

    #[test]
    fn done_with_linked_worktree_opens_cleanup_modal() {
        use crate::model::{Mission, MissionStatus, ThemeMode};
        use crate::ui::confirm_modal::DeleteTarget;
        use crate::ui::theme::ThemeTokens;

        let tmp = TempDir::new("worktree_cleanup");
        let storage = StorageManager::with_root(&tmp.0);
        let mut app = ShipDeckApp::new(storage);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let ctx = egui::Context::default();

        let main_repo = tmp.0.join("repo");
        let worktree = tmp.0.join("repo-worktrees").join("feat-cleanup");
        std::fs::create_dir_all(&main_repo).expect("create main repo dir");
        std::fs::create_dir_all(&worktree).expect("create worktree dir");

        let mission = Mission {
            title: "Cleanup".to_string(),
            attached_repo_path: Some(main_repo.clone()),
            worktree_path: Some(worktree.clone()),
            branch: "feat/cleanup".to_string(),
            ..Mission::default()
        };
        let mission_id = mission.id;

        app.data.missions = vec![mission];
        app.set_selected_mission(Some(mission_id));
        app.main_view = MainView::Wizard(WizardStep::Step1Repo);
        app.set_mission_status(&ctx, 0, MissionStatus::Done, &tokens, None);

        assert_eq!(app.data.missions[0].status, MissionStatus::Done);
        assert!(app.confirm_modal.is_open());
        let pending = app.confirm_modal.pending().expect("pending confirmation");
        assert_eq!(pending.cancel_label.as_deref(), Some("Keep Worktree"));
        assert_eq!(pending.confirm_label.as_deref(), Some("Force Remove"));
        match &pending.target {
            DeleteTarget::WorktreeCleanup {
                mission_id: target_id,
                worktree_path,
                branch,
                ..
            } => {
                assert_eq!(*target_id, mission_id);
                assert_eq!(worktree_path, &worktree);
                assert_eq!(branch, "feat/cleanup");
            }
            other => panic!("unexpected target: {other:?}"),
        }

        // A mission targeting the main checkout must never open the cleanup popup.
        let _ = app.confirm_modal.close();
        let main_only = Mission {
            title: "Main checkout".to_string(),
            attached_repo_path: Some(main_repo),
            worktree_path: None,
            branch: "main".to_string(),
            ..Mission::default()
        };
        let main_id = main_only.id;

        app.data.missions = vec![main_only];
        app.set_selected_mission(Some(main_id));
        app.set_mission_status(&ctx, 0, MissionStatus::Done, &tokens, None);

        assert_eq!(app.data.missions[0].status, MissionStatus::Done);
        assert!(!app.confirm_modal.is_open());
    }
}

