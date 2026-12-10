use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use jiff::{Timestamp, ZonedDateTime};
use egui::{CentralPanel, Color32, Frame, Margin, Pos2};
use uuid::Uuid;

use crate::clipboard;
use crate::compiler::{CompiledMission, compile_mission};
use crate::menu_bar::{FocusMenuBar, FocusMenuBarSnapshot, MenuBarCommand, NoopFocusMenuBar};
use crate::model::{
    AutonomyLevel, FocusChip, Mission, MissionMode, MissionStatus, OutputTab, RepoProfile,
    ThemeMode,
};
use crate::presets::focus_chips_catalog;
use crate::snooze::{format_wake_summary, is_indefinite_snooze};
use crate::storage::mission_writer::write_mission_file;
use crate::storage::{AppData, DirtyStores, StorageManager};
use crate::ui::command_palette::{CommandPaletteState, PaletteAction, render_command_palette};
use crate::ui::confirm_modal::{
    ConfirmDeleteOutcome, ConfirmDeleteState, DeleteTarget, render_confirm_delete_modal,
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
use crate::ui::ports_config::{PortsConfigState, render_ports_config};
use crate::ui::simple_repos::{
    FOCUS_SLOT_REPO_NAME, SimpleReposState, make_blank_repo, render_simple_repos,
};
use crate::ui::simple_templates::{
    FOCUS_SLOT_TPL_NAME, SimpleTemplatesState, make_blank_template, render_simple_templates,
};
use crate::ui::snooze_modal::{
    CustomSnoozeModalState, CustomSnoozeOutcome, render_custom_snooze_modal,
};
use crate::ui::theme::{ThemeTokens, apply_theme, apply_theme_tokens, install_fonts};
use crate::ui::top_bar::render_top_bar;
use crate::ui::widgets::{
    anchor_focus_to_central_panel, begin_focus_frame, cycle_workspace_focus, request_focus_slot,
    request_form_entry_focus, restore_focus_id, set_focus_region_bounds,
};
use crate::ui::wizard::{
    WizardState, WizardStep, mission_has_step2_plan, render_wizard, step2_lock_reason,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveApp {
    #[default]
    Home,
    SquadDeck,
    PortsConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainView {
    Wizard(WizardStep),
    Repos,
    Templates,
}

impl Default for MainView {
    fn default() -> Self {
        Self::Wizard(WizardStep::Step1Repo)
    }
}

pub struct ShipDeckApp {
    pub storage: StorageManager,
    pub data: AppData,
    pub chips_catalog: Vec<FocusChip>,
    pub active_app: ActiveApp,
    pub main_view: MainView,
    return_wizard_step: Option<WizardStep>,
    pub output_tab: OutputTab,
    pub selected_mission_id: Option<Uuid>,
    pub sidebar_filter: SidebarFilter,
    pub left_rail_state: LeftRailState,
    pub wizard_state: WizardState,
    pub repos_state: SimpleReposState,
    pub templates_state: SimpleTemplatesState,
    pub ports_state: PortsConfigState,
    pub command_palette: CommandPaletteState,
    pub confirm_modal: ConfirmDeleteState,
    pub new_pr_modal: NewPrModalState,
    pub custom_snooze_modal: CustomSnoozeModalState,
    pub feedback: FeedbackEngine,
    last_disk_sync: Instant,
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
                    .find(|m| m.status != MissionStatus::Done)
                    .map(|m| m.id)
            });
        data.settings.selected_mission_id = selected_mission_id;

        let initial_step = selected_mission_id
            .and_then(|id| data.missions.iter().find(|m| m.id == id))
            .map(default_step_for_mission)
            .unwrap_or(WizardStep::Step1Repo);

        let initial_sidebar_filter = match selected_mission_id
            .and_then(|id| data.missions.iter().find(|m| m.id == id))
        {
            Some(sel) => {
                let group_key = sel.group_key();
                let all_done = data
                    .missions
                    .iter()
                    .filter(|m| m.group_key() == group_key)
                    .all(|m| m.status == MissionStatus::Done);
                if all_done {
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
        let templates_state =
            SimpleTemplatesState::with_selected(data.templates.first().map(|t| t.id));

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

        Self {
            storage,
            data,
            chips_catalog: focus_chips_catalog(),
            active_app: ActiveApp::Home,
            main_view: MainView::Wizard(initial_step),
            return_wizard_step: None,
            output_tab: OutputTab::OneLiner,
            selected_mission_id,
            sidebar_filter: initial_sidebar_filter,
            left_rail_state,
            wizard_state: WizardState::default(),
            repos_state,
            templates_state,
            ports_state: PortsConfigState::default(),
            command_palette: CommandPaletteState::default(),
            confirm_modal: ConfirmDeleteState::default(),
            new_pr_modal: NewPrModalState::default(),
            custom_snooze_modal: CustomSnoozeModalState::default(),
            feedback,
            last_disk_sync: Instant::now(),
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
        }
    }

    pub fn with_focus_menu_bar(mut self, focus_menu_bar: Box<dyn FocusMenuBar>) -> Self {
        self.focus_menu_bar = focus_menu_bar;
        self.sync_focus_menu_bar();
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

    pub fn tick_background_focus(&mut self, ctx: &egui::Context) {
        let tokens = self.current_tokens;
        self.drain_menu_bar_commands(ctx, &tokens);
        self.tick_sprint_timer(ctx, &tokens);
        self.sync_focus_menu_bar();
        if self.sprint_running {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.request_repaint_for_next_snooze(ctx);
    }

    fn request_repaint_for_next_snooze(&self, ctx: &egui::Context) {
        let now = Timestamp::now();
        let next = self
            .data
            .missions
            .iter()
            .filter(|m| m.status != MissionStatus::Done)
            .filter_map(|m| m.snoozed_until)
            .filter(|until| *until > now && !is_indefinite_snooze(*until))
            .min();
        if let Some(until) = next {
            let secs = (until.as_second() - now.as_second()).clamp(1, 60) as u64;
            ctx.request_repaint_after(Duration::from_secs(secs));
        }
    }

    pub fn compiled_selected(&self) -> Option<CompiledMission> {
        let m_id = self.selected_mission_id?;
        let mission = self.data.missions.iter().find(|m| m.id == m_id)?;
        let repo = mission.resolve_repo(&self.data.repos);
        let template = mission.resolve_template(&self.data.templates);
        let missions_dir = self.storage.missions_dir(&self.data.settings);
        Some(compile_mission(
            mission,
            repo,
            template,
            &self.chips_catalog,
            &missions_dir,
            Timestamp::now(),
        ))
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

        self.poll_external_mission_changes(&tokens);
        if let Some((msg, col)) = self.ports_state.poll_worker(&tokens) {
            self.feedback.push_toast(msg, col);
        }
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
                || self.left_rail_state.is_snooze_menu_open(),
        );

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
        );
        self.apply_top_bar_actions(top_actions);

        // Wake expired snoozes before the sidebar renders so they reappear immediately.
        self.tick_snoozes(&ctx, &tokens);

        if self.active_app == ActiveApp::SquadDeck {
            let left_actions = render_left_rail(
                ui,
                &tokens,
                &self.data.missions,
                &self.data.repos,
                &self.data.templates,
                self.selected_mission_id,
                &mut self.sidebar_filter,
                &mut self.left_rail_state,
                self.main_view == MainView::Repos,
                self.main_view == MainView::Templates,
            );
            self.apply_left_rail_actions(&ctx, left_actions, &tokens);
        } else {
            set_focus_region_bounds(&ctx, None, Some(0.0));
        }

        let view_group_key = match self.active_app {
            ActiveApp::Home => 100u64,
            ActiveApp::PortsConfig => 200u64,
            ActiveApp::SquadDeck => match self.main_view {
                MainView::Wizard(_) => 0u64,
                MainView::Repos => 1u64,
                MainView::Templates => 2u64,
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
            ActiveApp::SquadDeck | ActiveApp::PortsConfig => 760.0,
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
                                    if h_actions.open_squaddeck {
                                        self.active_app = ActiveApp::SquadDeck;
                                        request_form_entry_focus(&ctx);
                                    }
                                    if h_actions.open_ports_config {
                                        self.active_app = ActiveApp::PortsConfig;
                                        request_form_entry_focus(&ctx);
                                    }
                                }
                                ActiveApp::PortsConfig => {
                                    let p_actions =
                                        render_ports_config(ui, &tokens, &mut self.ports_state);
                                    if let Some((msg, col)) = p_actions.toast {
                                        self.feedback.push_toast(msg, col);
                                    }
                                    if let Some(port) = p_actions.kill_port {
                                        self.ports_state.start_kill_port(&ctx, port);
                                    }
                                    if p_actions.back_to_home {
                                        self.active_app = ActiveApp::Home;
                                        request_form_entry_focus(&ctx);
                                    }
                                }
                                ActiveApp::SquadDeck => match self.main_view {
                                    MainView::Wizard(step) => {
                                        let compiled = if step == WizardStep::Step3Copy {
                                            self.compiled_selected()
                                        } else {
                                            None
                                        };
                                        let w_actions = render_wizard(
                                            ui,
                                            &tokens,
                                            step,
                                            &mut self.data,
                                            self.selected_mission_id,
                                            &self.chips_catalog,
                                            &mut self.output_tab,
                                            compiled.as_ref(),
                                            &mut self.wizard_state,
                                        );
                                        if w_actions.dirty {
                                            self.dirty = true;
                                        }
                                        if let Some((msg, col)) = w_actions.toast {
                                            self.feedback.push_toast(msg, col);
                                        }
                                        if let Some(next_step) = w_actions.next_step {
                                            self.main_view = MainView::Wizard(next_step);
                                            request_form_entry_focus(&ctx);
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
                                            && let Some(c) = compiled.as_ref()
                                        {
                                            let p = c.mission_file_path.display().to_string();
                                            self.copy_text_safe(&ctx, &p);
                                            self.feedback.push_toast(
                                                "Path copied",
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
                                        if w_actions.open_templates {
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Templates;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if w_actions.create_new_template {
                                            let tpl = make_blank_template();
                                            let new_id = tpl.id;
                                            self.data.templates.push(tpl);
                                            if let Some(m_id) = self.selected_mission_id
                                                && let Some(m) = self
                                                    .data
                                                    .missions
                                                    .iter_mut()
                                                    .find(|m| m.id == m_id)
                                                && !m.is_fast_mode()
                                            {
                                                m.template_id = Some(new_id);
                                            }
                                            self.templates_state.selected_template_id =
                                                Some(new_id);
                                            self.templates_state.expanded_step_id = None;
                                            self.templates_state.directive_open = false;
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Templates;
                                            request_focus_slot(&ctx, FOCUS_SLOT_TPL_NAME);
                                            self.dirty = true;
                                            self.feedback.push_toast(
                                                "Created reusable template",
                                                tokens.accent_mint,
                                            );
                                        }
                                        if let Some((mission_id, report_id)) =
                                            w_actions.create_fix_mission_from_report
                                            && let Some(source) = self
                                                .data
                                                .missions
                                                .iter()
                                                .find(|m| m.id == mission_id)
                                                .cloned()
                                            && let Some(report) = source
                                                .reports
                                                .iter()
                                                .find(|r| r.id == report_id)
                                                .cloned()
                                        {
                                            let follow_up = source.from_report_findings(
                                                &report,
                                                &self.data.templates,
                                            );
                                            let new_id = follow_up.id;
                                            let label = follow_up.display_label(
                                                &self.data.templates,
                                                "Fix Mission",
                                            );
                                            self.data.missions.insert(0, follow_up);
                                            self.set_selected_mission(Some(new_id));
                                            self.wizard_state.reset_step2_editors();
                                            self.main_view =
                                                MainView::Wizard(WizardStep::Step2Checks);
                                            request_form_entry_focus(&ctx);
                                            self.dirty = true;
                                            self.feedback.push_toast(
                                                format!("Created '{label}'"),
                                                tokens.accent_mint,
                                            );
                                        }
                                        if let Some((mission_id, lesson)) =
                                            w_actions.save_repo_lesson
                                        {
                                            let trimmed = lesson.trim();
                                            if !trimmed.is_empty()
                                                && let Some(m) = self
                                                    .data
                                                    .missions
                                                    .iter_mut()
                                                    .find(|m| m.id == mission_id)
                                            {
                                                let bullet = if trimmed.starts_with("- ") {
                                                    trimmed.to_string()
                                                } else {
                                                    format!("- {trimmed}")
                                                };
                                                let updated_repo_name = if m.is_fast_mode() {
                                                    if let Some(inline) = m.inline_repo.as_mut() {
                                                        append_convention_line(
                                                            &mut inline.conventions,
                                                            &bullet,
                                                        );
                                                        Some(if inline.name.trim().is_empty() {
                                                            "inline repo".to_string()
                                                        } else {
                                                            inline.name.trim().to_string()
                                                        })
                                                    } else {
                                                        None
                                                    }
                                                } else if let Some(rid) = m.repo_id
                                                    && let Some(repo) = self
                                                        .data
                                                        .repos
                                                        .iter_mut()
                                                        .find(|r| r.id == rid)
                                                {
                                                    append_convention_line(
                                                        &mut repo.conventions,
                                                        &bullet,
                                                    );
                                                    Some(if repo.name.trim().is_empty() {
                                                        "repo".to_string()
                                                    } else {
                                                        repo.name.trim().to_string()
                                                    })
                                                } else {
                                                    None
                                                };
                                                if let Some(rname) = updated_repo_name {
                                                    self.dirty = true;
                                                    self.feedback.push_toast(
                                                        format!("Saved lesson to {rname}"),
                                                        tokens.accent_mint,
                                                    );
                                                }
                                            }
                                        }
                                        if let Some(tpl_id) = w_actions.edit_template {
                                            self.templates_state.selected_template_id =
                                                Some(tpl_id);
                                            self.templates_state.expanded_step_id = None;
                                            self.templates_state.directive_open = false;
                                            self.return_wizard_step = Some(step);
                                            self.main_view = MainView::Templates;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(local_id) = w_actions.save_local_as_template
                                            && let Some(m_id) = self.selected_mission_id
                                            && let Some(m) = self
                                                .data
                                                .missions
                                                .iter_mut()
                                                .find(|m| m.id == m_id)
                                            && let Some(pos) = m
                                                .local_templates
                                                .iter()
                                                .position(|t| t.id == local_id)
                                        {
                                            let local_tpl = m.local_templates.remove(pos);
                                            let mut tpl = crate::model::OrchestrationTemplate {
                                                id: Uuid::new_v4(),
                                                name: if local_tpl.name.trim().is_empty() {
                                                    "Custom Squad Template".to_string()
                                                } else {
                                                    local_tpl.name.trim().to_string()
                                                },
                                                slug: format!(
                                                    "custom-tpl-{}",
                                                    &Uuid::new_v4().to_string()[..5]
                                                ),
                                                description: local_tpl.description,
                                                category: "Custom".to_string(),
                                                orchestrator_system_directive: local_tpl
                                                    .orchestrator_system_directive,
                                                steps: local_tpl.steps,
                                                final_output_contract: local_tpl
                                                    .final_output_contract,
                                                is_sample: false,
                                            };
                                            for s in &mut tpl.steps {
                                                let old_id = s.id;
                                                let new_step_id = Uuid::new_v4();
                                                s.id = new_step_id;
                                                if let Some(d_pos) = m
                                                    .disabled_step_ids
                                                    .iter()
                                                    .position(|id| *id == old_id)
                                                {
                                                    m.disabled_step_ids[d_pos] = new_step_id;
                                                }
                                            }
                                            let new_tpl_id = tpl.id;
                                            let saved_name = tpl.name.clone();
                                            self.data.templates.push(tpl);
                                            m.template_id = Some(new_tpl_id);
                                            self.wizard_state.pr_squad_editor_open = false;
                                            self.wizard_state.reset_step2_editors();
                                            self.templates_state.selected_template_id =
                                                Some(new_tpl_id);
                                            self.dirty = true;
                                            self.feedback.push_toast(
                                                format!(
                                                    "Saved reusable template: {saved_name}"
                                                ),
                                                tokens.accent_mint,
                                            );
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
                                        if r_actions.open_templates {
                                            self.main_view = MainView::Templates;
                                            request_form_entry_focus(&ctx);
                                        }
                                        if let Some(repo_id) = r_actions.create_template_for_repo {
                                            let tpl = make_blank_template();
                                            let new_id = tpl.id;
                                            self.data.templates.push(tpl);
                                            if let Some(r) = self
                                                .data
                                                .repos
                                                .iter_mut()
                                                .find(|r| r.id == repo_id)
                                            {
                                                r.default_template_id = Some(new_id);
                                            }
                                            self.templates_state.selected_template_id =
                                                Some(new_id);
                                            self.templates_state.expanded_step_id = None;
                                            self.templates_state.directive_open = false;
                                            self.main_view = MainView::Templates;
                                            request_focus_slot(&ctx, FOCUS_SLOT_TPL_NAME);
                                            self.dirty = true;
                                            self.feedback.push_toast(
                                                "Template created & linked to repo",
                                                tokens.accent_mint,
                                            );
                                        }
                                        if let Some(req) = r_actions.request_delete {
                                            self.confirm_modal.open(req);
                                        }
                                    }
                                    MainView::Templates => {
                                        let t_actions = render_simple_templates(
                                            ui,
                                            &tokens,
                                            &mut self.data,
                                            &mut self.templates_state,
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

        if let Some(palette_action) =
            render_command_palette(&ctx, &tokens, &mut self.command_palette, &self.data)
        {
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

        if self.active_app != prev_active_app || self.main_view != prev_main_view {
            anchor_focus_to_central_panel(&ctx);
        }

        self.feedback
            .tick_and_render(&ctx, &tokens, self.sprint_running);

        if self.dirty {
            self.persist_now(&tokens);
        }
    }

    fn set_selected_mission(&mut self, id: Option<Uuid>) {
        self.selected_mission_id = id;
        if self.data.settings.selected_mission_id != id {
            self.data.settings.selected_mission_id = id;
            self.dirty = true;
        }
    }

    fn sync_sidebar_filter_for_mission(&mut self, id: Uuid) {
        if let Some(m) = self.data.missions.iter().find(|m| m.id == id) {
            let group_key = m.group_key();
            let group_all_done = self
                .data
                .missions
                .iter()
                .filter(|other| other.group_key() == group_key)
                .all(|other| other.status == MissionStatus::Done);
            self.left_rail_state.expand_series(group_key);
            match (self.sidebar_filter, group_all_done) {
                (SidebarFilter::Active, true) => self.sidebar_filter = SidebarFilter::Done,
                (SidebarFilter::Done, false) => self.sidebar_filter = SidebarFilter::Active,
                _ => {}
            }
        }
    }

    fn return_to_active_pr_wizard(&mut self) {
        let step = self.return_wizard_step.take().unwrap_or_else(|| {
            self.selected_mission_id
                .and_then(|id| self.data.missions.iter().find(|m| m.id == id))
                .map(default_step_for_mission)
                .unwrap_or(WizardStep::Step1Repo)
        });
        let step = if step == WizardStep::Step3Copy
            && let Some(m_id) = self.selected_mission_id
            && let Some(m) = self.data.missions.iter().find(|m| m.id == m_id)
            && !matches!(m.status, MissionStatus::Dispatched | MissionStatus::Done)
            && !mission_has_step2_plan(m, &self.data.templates)
        {
            WizardStep::Step2Checks
        } else {
            step
        };
        self.main_view = MainView::Wizard(step);
    }

    fn apply_top_bar_actions(&mut self, actions: crate::ui::top_bar::TopBarActions) {
        if let Some(target_app) = actions.switch_app {
            self.active_app = target_app;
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
        if let Some(id) = actions.select_mission {
            let prev_id = self.selected_mission_id;
            let same_mission_in_wizard =
                prev_id == Some(id) && matches!(self.main_view, MainView::Wizard(_));
            let same_series_step = match (prev_id, self.main_view) {
                (Some(prev), MainView::Wizard(cur_step)) => {
                    let prev_group = self
                        .data
                        .missions
                        .iter()
                        .find(|m| m.id == prev)
                        .map(Mission::group_key);
                    let next_mission = self.data.missions.iter().find(|m| m.id == id);
                    match (prev_group, next_mission) {
                        (Some(pg), Some(nm)) if pg == nm.group_key() => {
                            if cur_step == WizardStep::Step3Copy
                                && !matches!(nm.status, MissionStatus::Dispatched | MissionStatus::Done)
                                && !mission_has_step2_plan(nm, &self.data.templates)
                            {
                                Some(WizardStep::Step2Checks)
                            } else {
                                Some(cur_step)
                            }
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            self.set_selected_mission(Some(id));
            if !same_mission_in_wizard {
                self.return_wizard_step = None;
                let step = same_series_step.unwrap_or_else(|| {
                    self.data
                        .missions
                        .iter()
                        .find(|m| m.id == id)
                        .map(default_step_for_mission)
                        .unwrap_or(WizardStep::Step1Repo)
                });
                self.main_view = MainView::Wizard(step);
            }
        }
        if let Some((id, origin)) = actions.toggle_mission_done {
            self.action_toggle_done_for_mission(ctx, id, tokens, Some(origin));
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
                .map(|m| (m.series_id, m.title.clone()));
            if let Some((series_id, old_title)) = target_info
                && old_title != new_title
            {
                if let Some(sid) = series_id {
                    for m in &mut self.data.missions {
                        if m.series_id == Some(sid) {
                            m.title = new_title.clone();
                        }
                    }
                } else if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == id) {
                    m.title = new_title.clone();
                }
                self.dirty = true;
                let msg = if new_title.is_empty() {
                    "Mission name cleared".to_string()
                } else {
                    format!("Renamed: {new_title}")
                };
                self.feedback.push_toast(msg, tokens.accent_primary);
            }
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
        if actions.open_templates {
            self.left_rail_state.cancel_rename();
            self.left_rail_state.close_all_menus();
            if let MainView::Wizard(cur_step) = self.main_view {
                self.return_wizard_step = Some(cur_step);
            }
            self.main_view = MainView::Templates;
        }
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
                self.data.missions.remove(removed_pos);

                let filter = self.sidebar_filter;
                let matches_filter = |m: &Mission| match filter {
                    SidebarFilter::Active => m.status != MissionStatus::Done,
                    SidebarFilter::Done => m.status == MissionStatus::Done,
                    SidebarFilter::All => true,
                };

                if self.selected_mission_id == Some(mission_id) {
                    let next_visible = self.data.missions[removed_pos..]
                        .iter()
                        .chain(self.data.missions[..removed_pos].iter())
                        .find(|m| matches_filter(m))
                        .map(|m| (m.id, default_step_for_mission(m)));

                    self.wizard_state.new_extra_check.clear();
                    self.wizard_state.customize_subagents_open = false;
                    self.wizard_state.pr_squad_editor_open = false;
                    self.wizard_state.reset_step2_editors();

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
                let has_visible_prs = self.data.missions.iter().any(matches_filter);
                if !has_visible_prs {
                    request_focus_slot(ctx, FOCUS_SLOT_NEW_PR_BTN);
                } else {
                    request_focus_slot(ctx, FOCUS_SLOT_FIRST_PR_CARD);
                }
                self.dirty = true;
                self.feedback.push_toast("Mission deleted", tokens.accent_coral);
            }
            DeleteTarget::ExtraCheck { mission_id, index } => {
                if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == mission_id)
                    && index < m.extra_checks.len()
                {
                    m.extra_checks.remove(index);
                    if self.selected_mission_id == Some(mission_id) {
                        self.wizard_state.on_extra_check_removed(index);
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
            DeleteTarget::LocalSquad {
                mission_id,
                template_id,
            } => {
                let AppData {
                    missions,
                    templates,
                    ..
                } = &mut self.data;
                if let Some(m) = missions.iter_mut().find(|m| m.id == mission_id)
                    && m.remove_local_template(template_id, templates)
                {
                    if self.selected_mission_id == Some(mission_id) {
                        self.wizard_state.reset_step2_editors();
                        self.wizard_state.pr_squad_editor_open = false;
                    }
                    self.dirty = true;
                    self.feedback
                        .push_toast("Squad deleted", tokens.accent_coral);
                }
            }
            DeleteTarget::LocalSquadStep {
                mission_id,
                template_id,
                step_id,
            } => {
                if let Some(m) = self.data.missions.iter_mut().find(|m| m.id == mission_id) {
                    let removed_name = m.local_template_mut(template_id).and_then(|tpl| {
                        let pos = tpl.steps.iter().position(|s| s.id == step_id)?;
                        Some(tpl.steps.remove(pos).name)
                    });
                    if let Some(name) = removed_name {
                        m.disabled_step_ids.retain(|id| *id != step_id);
                        if self.wizard_state.expanded_local_step_id == Some(step_id) {
                            self.wizard_state.expanded_local_step_id = None;
                        }
                        self.dirty = true;
                        self.feedback
                            .push_toast(format!("Removed {name}"), tokens.accent_coral);
                    }
                }
            }
            DeleteTarget::Template { template_id } => {
                let deleted_step_ids: Vec<Uuid> = self
                    .data
                    .templates
                    .iter()
                    .find(|t| t.id == template_id)
                    .map(|t| t.steps.iter().map(|s| s.id).collect())
                    .unwrap_or_default();
                let prev_len = self.data.templates.len();
                self.data.templates.retain(|t| t.id != template_id);
                if self.data.templates.len() == prev_len {
                    return;
                }
                for m in &mut self.data.missions {
                    m.template_customizations.remove(&template_id);
                    m.disabled_step_ids
                        .retain(|id| !deleted_step_ids.contains(id));
                    if m.template_id == Some(template_id) {
                        m.template_id = None;
                    }
                }
                for r in &mut self.data.repos {
                    if r.default_template_id == Some(template_id) {
                        r.default_template_id = None;
                    }
                }
                self.templates_state.selected_template_id =
                    self.data.templates.first().map(|t| t.id);
                self.templates_state.expanded_step_id = None;
                self.templates_state.directive_open = false;
                request_form_entry_focus(ctx);
                self.dirty = true;
                self.feedback
                    .push_toast("Template deleted", tokens.accent_coral);
            }
            DeleteTarget::TemplateStep {
                template_id,
                step_id,
            } => {
                let removed_name = self
                    .data
                    .templates
                    .iter_mut()
                    .find(|t| t.id == template_id)
                    .and_then(|tpl| {
                        let pos = tpl.steps.iter().position(|s| s.id == step_id)?;
                        Some(tpl.steps.remove(pos).name)
                    });
                if let Some(name) = removed_name {
                    for m in &mut self.data.missions {
                        m.disabled_step_ids.retain(|id| *id != step_id);
                        m.clear_step_customization(template_id, step_id);
                    }
                    if self.templates_state.expanded_step_id == Some(step_id) {
                        self.templates_state.expanded_step_id = None;
                    }
                    self.dirty = true;
                    self.feedback
                        .push_toast(format!("Removed {name}"), tokens.accent_coral);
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
        let mut mission = Mission {
            id: Uuid::new_v4(),
            repo_id: None,
            template_id: None,
            status: MissionStatus::Queued,
            dispatch_style: self.data.settings.default_dispatch_style,
            autonomy: self.data.settings.default_autonomy,
            mode,
            created_at: Timestamp::now(),
            inline_repo: if mode.is_fast() {
                Some(RepoProfile::default())
            } else {
                None
            },
            ..Default::default()
        };
        if mode.is_fast() {
            mission.ensure_fast_local_template_idx();
        }
        let new_id = mission.id;
        self.data.missions.insert(0, mission);
        self.set_selected_mission(Some(new_id));
        self.sidebar_filter = SidebarFilter::Active;
        self.left_rail_state.cancel_rename();
        self.left_rail_state.close_all_menus();
        self.wizard_state.new_extra_check.clear();
        self.wizard_state.customize_subagents_open = false;
        self.wizard_state.pr_squad_editor_open = false;
        self.wizard_state.reset_step2_editors();
        self.return_wizard_step = None;
        self.main_view = MainView::Wizard(WizardStep::Step1Repo);
        self.dirty = true;
        if mode.is_fast() {
            self.feedback.push_toast("New Fast Mission", tokens.accent_mint);
        } else {
            self.feedback.push_toast("New Mission", tokens.accent_sky);
        }
    }

    pub fn start_next_pass(&mut self, source_mission_id: Uuid, tokens: &ThemeTokens) -> Option<Uuid> {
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

        self.data.missions[latest_idx].series_id = Some(series_id);
        if self.data.missions[latest_idx].status != MissionStatus::Done {
            self.data.missions[latest_idx].status = MissionStatus::Done;
            self.data.missions[latest_idx].completed_at = Some(Timestamp::now());
        }

        let next_pass_num = self.data.missions[latest_idx]
            .effective_pass_number()
            .saturating_add(1)
            .max(2);

        let latest_snapshot = self.data.missions[latest_idx].clone();
        let next_mission = latest_snapshot.next_pass(next_pass_num, series_id);
        let new_id = next_mission.id;
        let label = next_mission.display_label(&self.data.templates, "Mission");

        self.data.missions.insert(0, next_mission);
        self.set_selected_mission(Some(new_id));
        self.sidebar_filter = SidebarFilter::Active;
        self.left_rail_state.expand_series(series_id);
        self.left_rail_state.cancel_rename();
        self.left_rail_state.close_all_menus();
        self.wizard_state.new_extra_check.clear();
        self.wizard_state.customize_subagents_open = false;
        self.wizard_state.pr_squad_editor_open = false;
        self.wizard_state.reset_step2_editors();
        self.return_wizard_step = None;
        self.main_view = MainView::Wizard(WizardStep::Step2Checks);
        self.dirty = true;
        self.feedback.push_toast(
            format!("Started Pass {next_pass_num}: {label}"),
            tokens.accent_primary,
        );
        Some(new_id)
    }

    pub fn duplicate_pr_review(&mut self, mission_id: Uuid, tokens: &ThemeTokens) -> Option<Uuid> {
        let orig = self
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)?
            .clone();
        let dup = orig.duplicated(&self.data.templates);
        let new_id = dup.id;
        let dup_title = dup.title.clone();
        let target_step = default_step_for_mission(&dup);
        self.data.missions.insert(0, dup);
        self.set_selected_mission(Some(new_id));
        self.sidebar_filter = SidebarFilter::Active;
        self.left_rail_state.cancel_rename();
        self.left_rail_state.close_all_menus();
        self.wizard_state.new_extra_check.clear();
        self.wizard_state.customize_subagents_open = false;
        self.wizard_state.pr_squad_editor_open = false;
        self.wizard_state.reset_step2_editors();
        self.return_wizard_step = None;
        self.main_view = MainView::Wizard(target_step);
        self.dirty = true;
        self.feedback
            .push_toast(format!("Duplicated: {dup_title}"), tokens.accent_sky);
        Some(new_id)
    }

    fn action_copy_prompt_and_write(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let Some(compiled) = self.compiled_selected() else {
            return;
        };
        let missions_dir = self.storage.missions_dir(&self.data.settings);
        let file_name = compiled
            .mission_file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mission.md");

        match write_mission_file(&missions_dir, file_name, &compiled.mission_md) {
            Ok(written) => {
                let text_to_copy = match self.output_tab {
                    OutputTab::OneLiner => &compiled.one_liner,
                    OutputTab::FullPrompt => &compiled.full_prompt,
                    OutputTab::MissionMarkdown => &compiled.mission_md,
                };
                self.copy_text_safe(ctx, text_to_copy);
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    m.last_mission_file = Some(written);
                    if self.data.settings.auto_mark_dispatched_on_copy
                        && m.status == MissionStatus::Queued
                    {
                        m.status = MissionStatus::Dispatched;
                        m.dispatched_at = Some(Timestamp::now());
                    }
                    self.dirty = true;
                }
                let origin = burst_origin.unwrap_or_else(|| ctx.content_rect().center());
                self.feedback.spawn_burst(
                    origin,
                    &[tokens.accent_primary, tokens.accent_sky, tokens.accent_mint],
                    28,
                );
                self.feedback
                    .push_toast("Prompt copied", tokens.accent_primary);
            }
            Err(err) => {
                self.feedback
                    .push_toast(format!("Write failed: {err}"), tokens.accent_coral);
            }
        }
    }

    fn action_copy_full_prompt(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let Some(compiled) = self.compiled_selected() else {
            return;
        };
        self.copy_text_safe(ctx, &compiled.full_prompt);
        let origin = burst_origin.unwrap_or_else(|| ctx.content_rect().center());
        self.feedback.spawn_burst(
            origin,
            &[tokens.accent_sky, tokens.accent_primary, tokens.accent_mint],
            22,
        );
        self.feedback
            .push_toast("Full prompt copied", tokens.accent_sky);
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
        self.action_toggle_done_for_mission(ctx, m_id, tokens, burst_origin);
    }

    fn action_toggle_done_for_mission(
        &mut self,
        ctx: &egui::Context,
        mission_id: Uuid,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let Some(pos) = self.data.missions.iter().position(|m| m.id == mission_id) else {
            return;
        };
        let target = if self.data.missions[pos].status == MissionStatus::Done {
            MissionStatus::Queued
        } else {
            MissionStatus::Done
        };
        self.set_mission_status(ctx, pos, target, tokens, burst_origin);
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
                        .find(|m| m.status != MissionStatus::Done && !m.is_snoozed_at(now))
                        .map(|m| (m.id, default_step_for_mission(m)));

                    self.wizard_state.new_extra_check.clear();
                    self.wizard_state.customize_subagents_open = false;
                    self.wizard_state.pr_squad_editor_open = false;
                    self.wizard_state.reset_step2_editors();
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
                    self.data.missions[idx].completed_at = None;
                    let label = self.data.missions[idx]
                        .display_label(&self.data.templates, "Mission");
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
        let label = self.data.missions[idx].display_label(&self.data.templates, "Mission");

        for mission in &mut self.data.missions {
            if mission.group_key() == group_key && mission.status != MissionStatus::Done {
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
                .find(|m| m.status != MissionStatus::Done && !m.is_snoozed_at(now))
                .map(|m| (m.id, default_step_for_mission(m)));

            self.wizard_state.new_extra_check.clear();
            self.wizard_state.customize_subagents_open = false;
            self.wizard_state.pr_squad_editor_open = false;
            self.wizard_state.reset_step2_editors();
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
        let label = self.data.missions[idx].display_label(&self.data.templates, "Mission");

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
        let mut woken_groups: Vec<Uuid> = Vec::new();
        let mut woke_any = false;
        let mut cleared_stale_done = false;

        for mission in &mut self.data.missions {
            let Some(until) = mission.snoozed_until else {
                continue;
            };
            if mission.status == MissionStatus::Done {
                mission.snoozed_until = None;
                cleared_stale_done = true;
                continue;
            }
            if until <= now {
                mission.snoozed_until = None;
                let group_key = mission.group_key();
                if !woken_groups.contains(&group_key) {
                    woken_groups.push(group_key);
                }
                woke_any = true;
            }
        }

        for group_key in woken_groups {
            if let Some(mission) = self
                .data
                .missions
                .iter()
                .find(|m| m.group_key() == group_key)
            {
                let label = mission.display_label(&self.data.templates, "Mission");
                self.feedback
                    .push_toast(format!("Woke \"{label}\""), tokens.accent_mint);
            }
        }
        if woke_any || cleared_stale_done {
            self.dirty = true;
        }
        self.request_repaint_for_next_snooze(ctx);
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
            PaletteAction::GoToSquadDeck => {
                self.active_app = ActiveApp::SquadDeck;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::GoToPortsConfig => {
                self.active_app = ActiveApp::PortsConfig;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::NewPrReview => {
                self.active_app = ActiveApp::SquadDeck;
                self.left_rail_state.close_all_menus();
                self.new_pr_modal.open(prev_focus, None);
                focus_handled = true;
            }
            PaletteAction::StartNextPass => {
                self.active_app = ActiveApp::SquadDeck;
                if let Some(m_id) = self.selected_mission_id {
                    self.start_next_pass(m_id, tokens);
                    request_form_entry_focus(ctx);
                    focus_handled = true;
                } else {
                    self.feedback
                        .push_toast("Select a mission first", tokens.accent_amber);
                }
            }
            PaletteAction::DuplicateCurrentPr => {
                self.active_app = ActiveApp::SquadDeck;
                if let Some(m_id) = self.selected_mission_id {
                    self.duplicate_pr_review(m_id, tokens);
                    request_form_entry_focus(ctx);
                    focus_handled = true;
                } else {
                    self.feedback
                        .push_toast("Select a mission first", tokens.accent_amber);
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
            PaletteAction::CycleAgentAutonomy => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    let next = m.autonomy.next();
                    m.autonomy = next;
                    self.dirty = true;
                    let accent = match next {
                        AutonomyLevel::Autonomous => tokens.accent_mint,
                        AutonomyLevel::Guided => tokens.accent_sky,
                        AutonomyLevel::Strict => tokens.accent_amber,
                    };
                    self.feedback
                        .push_toast(format!("Autonomy: {}", next.label()), accent);
                } else {
                    self.feedback
                        .push_toast("Select a mission first", tokens.accent_amber);
                }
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
                    let tpl = repo
                        .default_template_id
                        .and_then(|tid| self.data.templates.iter().find(|t| t.id == tid));
                    let md = crate::compiler::render_agents_md(repo, tpl);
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
                self.active_app = ActiveApp::SquadDeck;
                self.main_view = MainView::Repos;
                request_focus_slot(ctx, FOCUS_SLOT_REPO_NAME);
                self.dirty = true;
                self.feedback.push_toast("Repo added", tokens.accent_mint);
                focus_handled = true;
            }
            PaletteAction::NewTemplate => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                let tpl = make_blank_template();
                let new_id = tpl.id;
                self.data.templates.push(tpl);
                self.templates_state.selected_template_id = Some(new_id);
                self.templates_state.expanded_step_id = None;
                self.templates_state.directive_open = false;
                self.active_app = ActiveApp::SquadDeck;
                self.main_view = MainView::Templates;
                request_focus_slot(ctx, FOCUS_SLOT_TPL_NAME);
                self.dirty = true;
                self.feedback
                    .push_toast("Template created", tokens.accent_mint);
                focus_handled = true;
            }
            PaletteAction::GoToRepos => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                self.active_app = ActiveApp::SquadDeck;
                self.main_view = MainView::Repos;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::GoToTemplates => {
                if let MainView::Wizard(cur_step) = self.main_view {
                    self.return_wizard_step = Some(cur_step);
                }
                self.active_app = ActiveApp::SquadDeck;
                self.main_view = MainView::Templates;
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::SelectMission(id) => {
                self.active_app = ActiveApp::SquadDeck;
                self.return_wizard_step = None;
                self.set_selected_mission(Some(id));
                self.sync_sidebar_filter_for_mission(id);
                let step = self
                    .data
                    .missions
                    .iter()
                    .find(|m| m.id == id)
                    .map(default_step_for_mission)
                    .unwrap_or(WizardStep::Step1Repo);
                self.main_view = MainView::Wizard(step);
                request_form_entry_focus(ctx);
                focus_handled = true;
            }
            PaletteAction::SwitchRepo(repo_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    if m.is_fast_mode() {
                        self.feedback
                            .push_toast("Fast missions use inline repo", tokens.accent_amber);
                    } else {
                        m.repo_id = Some(repo_id);
                        self.dirty = true;
                    }
                }
                self.repos_state.selected_repo_id = Some(repo_id);
            }
            PaletteAction::SwitchTemplate(tpl_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    if m.is_fast_mode() {
                        self.feedback
                            .push_toast("Fast missions use inline squad", tokens.accent_amber);
                    } else {
                        m.template_id = Some(tpl_id);
                        self.wizard_state.pr_squad_editor_open = false;
                        self.wizard_state.reset_step2_editors();
                        self.dirty = true;
                    }
                }
                self.templates_state.selected_template_id = Some(tpl_id);
            }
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

        if self.active_app != ActiveApp::SquadDeck {
            return;
        }

        let (cmd_enter_shift, cmd_enter, cmd_d, cmd_n, cmd_1, cmd_2, cmd_3) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            (
                cmd && i.modifiers.shift && i.key_pressed(egui::Key::Enter),
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Enter),
                cmd && i.key_pressed(egui::Key::D),
                cmd && i.key_pressed(egui::Key::N),
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Num1),
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Num2),
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Num3),
            )
        });

        if cmd_enter_shift {
            self.action_copy_full_prompt(ctx, tokens, None);
        } else if cmd_enter {
            self.action_copy_prompt_and_write(ctx, tokens, None);
        } else if cmd_d {
            self.action_toggle_done(ctx, tokens, Some(ctx.content_rect().center()));
        } else if cmd_n {
            self.left_rail_state.close_all_menus();
            self.open_new_pr_modal(ctx, None);
        } else if let Some(m_id) = self.selected_mission_id {
            if cmd_1 {
                self.main_view = MainView::Wizard(WizardStep::Step1Repo);
                request_form_entry_focus(ctx);
            } else if cmd_2 {
                self.main_view = MainView::Wizard(WizardStep::Step2Checks);
                request_form_entry_focus(ctx);
            } else if cmd_3 {
                let already_on_step3 = self.main_view == MainView::Wizard(WizardStep::Step3Copy);
                let lock_reason = self
                    .data
                    .missions
                    .iter()
                    .find(|m| m.id == m_id)
                    .and_then(|m| {
                        step2_lock_reason(
                            m,
                            &self.data.templates,
                            &self.wizard_state.new_extra_check,
                        )
                    });
                if already_on_step3 || lock_reason.is_none() {
                    self.main_view = MainView::Wizard(WizardStep::Step3Copy);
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
        }
    }

    fn poll_external_mission_changes(&mut self, tokens: &ThemeTokens) {
        if self.dirty || self.last_disk_sync.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.last_disk_sync = Instant::now();

        let ingested_inbox = self.storage.ingest_report_inbox(&mut self.data.missions);
        if ingested_inbox > 0 {
            self.dirty = true;
            self.feedback.push_toast(
                format!("Ingested {ingested_inbox} inbox report(s)"),
                tokens.accent_sky,
            );
            return;
        }

        let m_mtime = file_mtime(&self.storage.missions_index_path());
        if m_mtime == self.known_missions_mtime {
            return;
        }
        self.known_missions_mtime = m_mtime;

        let Ok(new_missions) = self.storage.load_missions() else {
            return;
        };

        let mut new_report_title: Option<String> = None;
        let mut newly_done_title: Option<String> = None;
        for nm in &new_missions {
            if let Some(old) = self.data.missions.iter().find(|m| m.id == nm.id) {
                let label = || nm.display_label(&self.data.templates, "Mission");
                if nm.reports.len() > old.reports.len() && new_report_title.is_none() {
                    new_report_title = Some(label());
                }
                if nm.status == MissionStatus::Done
                    && old.status != MissionStatus::Done
                    && newly_done_title.is_none()
                {
                    newly_done_title = Some(label());
                }
            }
        }

        self.last_persisted.missions = new_missions.clone();
        self.data.missions = new_missions;
        if let Some(sel_id) = self.selected_mission_id
            && !self.data.missions.iter().any(|m| m.id == sel_id)
        {
            let filter = self.sidebar_filter;
            let fallback = self
                .data
                .missions
                .iter()
                .find(|m| match filter {
                    SidebarFilter::Active => m.status != MissionStatus::Done,
                    SidebarFilter::Done => m.status == MissionStatus::Done,
                    SidebarFilter::All => true,
                })
                .map(|m| m.id);
            self.set_selected_mission(fallback);
        }

        if let Some(title) = new_report_title {
            self.feedback
                .push_toast(format!("Report: {title}"), tokens.accent_sky);
        } else if let Some(title) = newly_done_title {
            self.feedback
                .push_toast(format!("Done: {title}"), tokens.accent_mint);
        }
    }

    fn copy_text_safe(&self, ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_owned());
        let _ = clipboard::copy_to_clipboard(text);
    }

    fn persist_now(&mut self, tokens: &ThemeTokens) {
        let dirty = DirtyStores::diff(&self.data, &self.last_persisted);
        if !dirty.any() {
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
        if dirty.templates {
            match self.storage.save_templates(&self.data.templates) {
                Ok(()) => self.last_persisted.templates = self.data.templates.clone(),
                Err(err) => self
                    .feedback
                    .push_toast(format!("Save error: {err}"), tokens.accent_coral),
            }
        }
        if dirty.blueprints {
            match self.storage.save_blueprints(&self.data.blueprints) {
                Ok(()) => self.last_persisted.blueprints = self.data.blueprints.clone(),
                Err(err) => self
                    .feedback
                    .push_toast(format!("Save error: {err}"), tokens.accent_coral),
            }
        }

        if dirty.missions {
            let storage = &self.storage;
            let missions = &mut self.data.missions;
            let save_res = storage.with_missions_lock(|| {
                let merged_reports = storage.merge_external_mission_reports(missions)
                    + storage.ingest_report_inbox(missions);
                storage.save_missions(missions)?;
                Ok(merged_reports)
            });

            match save_res {
                Ok(merged_reports) => {
                    self.last_persisted.missions = self.data.missions.clone();
                    self.known_missions_mtime =
                        file_mtime(&self.storage.missions_index_path());
                    if merged_reports > 0 {
                        self.feedback.push_toast(
                            format!("Merged {merged_reports} report(s)"),
                            tokens.accent_sky,
                        );
                    }
                }
                Err(err) => {
                    self.feedback
                        .push_toast(format!("Save error: {err}"), tokens.accent_coral);
                }
            }
        }

        self.dirty = false;
    }
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

pub fn default_step_for_mission(mission: &Mission) -> WizardStep {
    match mission.status {
        MissionStatus::Dispatched | MissionStatus::Done => WizardStep::Step3Copy,
        MissionStatus::Queued | MissionStatus::Reviewing => {
            if mission.is_follow_up_pass() || !mission.carried_checks.is_empty() {
                WizardStep::Step2Checks
            } else if mission.is_fast_mode() {
                if mission.has_inline_repo_content()
                    || !mission.extra_checks.is_empty()
                    || mission.has_local_steps()
                {
                    WizardStep::Step2Checks
                } else {
                    WizardStep::Step1Repo
                }
            } else if mission.repo_id.is_some() {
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
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_in_ui(ui);
    }

    fn on_exit(&mut self) {
        self.focus_menu_bar.clear();
    }
}

fn append_convention_line(target: &mut String, line: &str) {
    if target.trim().is_empty() {
        *target = line.to_string();
    } else {
        let trimmed = target.trim_end().to_string();
        *target = format!("{trimmed}\n{line}");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use uuid::Uuid;

    use super::ShipDeckApp;
    use crate::menu_bar::{FocusMenuBar, FocusMenuBarSnapshot, MenuBarCommand};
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

    #[test]
    fn background_focus_completion_restart_and_dismiss_sync_menu_bar() {
        let tmp = TempDir::new("focus_completion");
        let storage = StorageManager::with_root(&tmp.0);
        let last = Arc::new(Mutex::new(None));
        let commands = Arc::new(Mutex::new(VecDeque::new()));
        let mut app = ShipDeckApp::new(storage).with_focus_menu_bar(Box::new(RecordingMenuBar {
            last: Arc::clone(&last),
            commands: Arc::clone(&commands),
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
}

