use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use egui::{CentralPanel, Color32, Frame, Margin, Pos2};
use uuid::Uuid;

use crate::clipboard;
use crate::compiler::{CompiledMission, compile_mission};
use crate::git_probe::{GitStatus, probe_repo};
use crate::model::{
    AutonomyLevel, FocusChip, Mission, MissionStatus, OutputTab, ThemeMode,
};
use crate::presets::focus_chips_catalog;
use crate::storage::mission_writer::write_mission_file;
use crate::storage::{AppData, StorageManager};
use crate::ui::command_palette::{CommandPaletteState, PaletteAction, render_command_palette};
use crate::ui::left_rail::{SidebarFilter, render_left_rail};
use crate::ui::particles::DopamineEngine;
use crate::ui::simple_repos::{SimpleReposState, render_simple_repos};
use crate::ui::simple_templates::{SimpleTemplatesState, render_simple_templates};
use crate::ui::theme::{ThemeTokens, apply_theme};
use crate::ui::top_bar::render_top_bar;
use crate::ui::wizard::{WizardState, WizardStep, render_wizard};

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

struct GitProbeResult {
    mission_id: Uuid,
    repo_id: Uuid,
    status: GitStatus,
}

pub struct SquadDeckApp {
    pub storage: StorageManager,
    pub data: AppData,
    pub chips_catalog: Vec<FocusChip>,
    pub main_view: MainView,
    pub output_tab: OutputTab,
    pub selected_mission_id: Option<Uuid>,
    pub sidebar_filter: SidebarFilter,
    pub wizard_state: WizardState,
    pub repos_state: SimpleReposState,
    pub templates_state: SimpleTemplatesState,
    pub command_palette: CommandPaletteState,
    pub dopamine: DopamineEngine,
    pub git_status_cache: BTreeMap<Uuid, GitStatus>,
    git_probe_rx: Option<Receiver<GitProbeResult>>,
    dirty: bool,
    last_theme_applied: Option<ThemeMode>,
    sprint_running: bool,
    sprint_remaining: Duration,
    sprint_last_tick: Instant,
}

impl SquadDeckApp {
    pub fn new(storage: StorageManager) -> Self {
        let (mut data, warnings) = match storage.load_or_seed() {
            Ok(res) => res,
            Err(err) => (
                crate::presets::seed_initial_data(),
                vec![format!("Storage fallback active: {err}")],
            ),
        };

        let today = Local::now().date_naive();
        data.stats.refresh_for_date(today);

        let selected_mission_id = data
            .missions
            .iter()
            .find(|m| m.status != MissionStatus::Done)
            .or_else(|| data.missions.first())
            .map(|m| m.id);

        let initial_step = selected_mission_id
            .and_then(|id| data.missions.iter().find(|m| m.id == id))
            .map(default_step_for_mission)
            .unwrap_or(WizardStep::Step1Repo);

        let sprint_mins = data.settings.default_sprint_minutes.max(1);
        let mut dopamine = DopamineEngine::default();
        for warn in warnings {
            dopamine.push_toast(warn, Color32::from_rgb(0xF5, 0x9E, 0x0B));
        }

        let repos_state = SimpleReposState {
            selected_repo_id: data.repos.first().map(|r| r.id),
            ..Default::default()
        };
        let templates_state = SimpleTemplatesState {
            selected_template_id: data.templates.first().map(|t| t.id),
            ..Default::default()
        };

        Self {
            storage,
            data,
            chips_catalog: focus_chips_catalog(),
            main_view: MainView::Wizard(initial_step),
            output_tab: OutputTab::OneLiner,
            selected_mission_id,
            sidebar_filter: SidebarFilter::Active,
            wizard_state: WizardState::default(),
            repos_state,
            templates_state,
            command_palette: CommandPaletteState::default(),
            dopamine,
            git_status_cache: BTreeMap::new(),
            git_probe_rx: None,
            dirty: false,
            last_theme_applied: None,
            sprint_running: false,
            sprint_remaining: Duration::from_secs(u64::from(sprint_mins) * 60),
            sprint_last_tick: Instant::now(),
        }
    }

    pub fn compiled_selected(&self) -> Option<CompiledMission> {
        let m_id = self.selected_mission_id?;
        let mission = self.data.missions.iter().find(|m| m.id == m_id)?;
        let repo = mission
            .repo_id
            .and_then(|rid| self.data.repos.iter().find(|r| r.id == rid));
        let template = mission
            .template_id
            .and_then(|tid| self.data.templates.iter().find(|t| t.id == tid));
        let missions_dir = self.storage.missions_dir(&self.data.settings);
        Some(compile_mission(
            mission,
            repo,
            template,
            &self.chips_catalog,
            &missions_dir,
            Utc::now(),
        ))
    }

    pub fn render_ui(&mut self, ctx: &egui::Context) {
        let mut root_ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("squaddeck_root_ui"),
            egui::UiBuilder::new().max_rect(ctx.content_rect()),
        );
        self.render_in_ui(&mut root_ui);
    }

    pub fn render_in_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let tokens = if self.last_theme_applied != Some(self.data.settings.theme) {
            self.last_theme_applied = Some(self.data.settings.theme);
            apply_theme(&ctx, self.data.settings.theme)
        } else {
            ThemeTokens::for_mode(self.data.settings.theme)
        };

        self.poll_git_probe(&tokens);
        self.tick_sprint_timer(&ctx, &tokens);
        self.handle_global_shortcuts(&ctx, &tokens);

        let top_actions = render_top_bar(
            ui,
            &tokens,
            self.data.settings.theme,
            self.data.stats.cleared_today,
            self.data.stats.daily_goal,
            self.data.stats.streak_days,
            self.dopamine.displayed_daily_progress,
            self.sprint_remaining.as_secs(),
            self.sprint_running,
            self.data.settings.default_sprint_minutes,
        );
        self.apply_top_bar_actions(top_actions, &tokens);

        let left_actions = render_left_rail(
            ui,
            &tokens,
            &self.data.missions,
            &self.data.repos,
            self.data.templates.len(),
            self.selected_mission_id,
            &mut self.sidebar_filter,
            self.main_view == MainView::Repos,
            self.main_view == MainView::Templates,
        );
        self.apply_left_rail_actions(left_actions, &tokens);

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(tokens.bg_canvas)
                    .inner_margin(Margin::symmetric(24, 18)),
            )
            .show(ui, |ui| {
                // Centered single-focus column (max_width = 760px, full panel height)
                let avail_rect = ui.available_rect_before_wrap();
                let target_w = avail_rect.width().min(760.0);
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
                        match self.main_view {
                                MainView::Wizard(step) => {
                                    let compiled = if step == WizardStep::Step4Copy {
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
                                        &self.git_status_cache,
                                        self.git_probe_rx.is_some(),
                                        &mut self.output_tab,
                                        compiled.as_ref(),
                                        &mut self.wizard_state,
                                    );
                                    if w_actions.dirty {
                                        self.dirty = true;
                                    }
                                    if let Some((msg, col)) = w_actions.toast {
                                        self.dopamine.push_toast(msg, col);
                                    }
                                    if let Some(next_step) = w_actions.next_step {
                                        self.main_view = MainView::Wizard(next_step);
                                    }
                                    if let Some((mission_id, path)) = w_actions.request_git_probe {
                                        self.start_git_probe(mission_id, path);
                                    }
                                    if let Some(origin) = w_actions.copy_prompt_and_write {
                                        self.action_copy_prompt_and_write(
                                            &ctx,
                                            &tokens,
                                            Some(origin),
                                        );
                                    }
                                    if let Some(origin) = w_actions.copy_full_prompt {
                                        self.action_copy_full_prompt(&ctx, &tokens, Some(origin));
                                    }
                                    if w_actions.copy_file_path
                                        && let Some(c) = compiled.as_ref()
                                    {
                                        let p = c.mission_file_path.display().to_string();
                                        self.copy_text_safe(&ctx, &p);
                                        self.dopamine
                                            .push_toast("Copied .md file path", tokens.accent_sky);
                                    }
                                    if let Some(origin) = w_actions.toggle_done {
                                        self.action_toggle_done(&tokens, Some(origin));
                                    }
                                    if w_actions.start_next_pr {
                                        self.create_new_pr_review(&tokens);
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
                                        self.dopamine.push_toast(msg, col);
                                    }
                                    if let Some((origin, palette)) = r_actions.burst {
                                        self.dopamine.spawn_burst(origin, &palette, 22);
                                    }
                                    if let Some(txt) = r_actions.copy_text {
                                        self.copy_text_safe(&ctx, &txt);
                                    }
                                    if r_actions.back_to_pr {
                                        self.return_to_active_pr_wizard();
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
                                        self.dopamine.push_toast(msg, col);
                                    }
                                    if t_actions.back_to_pr {
                                        self.return_to_active_pr_wizard();
                                    }
                                }
                            }
                        },
                    );
            });

        if let Some(palette_action) =
            render_command_palette(&ctx, &tokens, &mut self.command_palette, &self.data)
        {
            self.apply_palette_action(&ctx, palette_action, &tokens);
        }

        let target_progress = (self.data.stats.cleared_today as f32)
            / (self.data.stats.daily_goal.max(1) as f32);
        self.dopamine.tick_and_render(
            &ctx,
            &tokens,
            target_progress.clamp(0.0, 1.0),
            self.sprint_running,
        );

        if self.dirty {
            self.persist_now(&tokens);
        }
    }

    fn return_to_active_pr_wizard(&mut self) {
        let step = self
            .selected_mission_id
            .and_then(|id| self.data.missions.iter().find(|m| m.id == id))
            .map(default_step_for_mission)
            .unwrap_or(WizardStep::Step1Repo);
        self.main_view = MainView::Wizard(step);
    }

    fn apply_top_bar_actions(
        &mut self,
        actions: crate::ui::top_bar::TopBarActions,
        tokens: &ThemeTokens,
    ) {
        if actions.toggle_theme {
            self.data.settings.theme = self.data.settings.theme.toggle();
            self.dirty = true;
        }
        if actions.cycle_daily_goal {
            self.data.stats.daily_goal = match self.data.stats.daily_goal {
                0..=3 => 5,
                4..=5 => 8,
                6..=8 => 10,
                _ => 3,
            };
            self.dirty = true;
            self.dopamine.push_toast(
                format!("Daily goal set to {} PRs", self.data.stats.daily_goal),
                tokens.accent_mint,
            );
        }
        if actions.toggle_sprint {
            self.sprint_running = !self.sprint_running;
            self.sprint_last_tick = Instant::now();
        }
        if actions.cycle_sprint_duration {
            self.data.settings.default_sprint_minutes =
                match self.data.settings.default_sprint_minutes {
                    0..=5 => 15,
                    6..=15 => 25,
                    _ => 5,
                };
            self.sprint_running = false;
            self.sprint_remaining =
                Duration::from_secs(u64::from(self.data.settings.default_sprint_minutes) * 60);
            self.dirty = true;
        }
        if actions.reset_sprint {
            self.sprint_running = false;
            self.sprint_remaining =
                Duration::from_secs(u64::from(self.data.settings.default_sprint_minutes) * 60);
        }
    }

    fn apply_left_rail_actions(
        &mut self,
        actions: crate::ui::left_rail::LeftRailActions,
        tokens: &ThemeTokens,
    ) {
        if actions.new_pr_review {
            self.create_new_pr_review(tokens);
        }
        if let Some(id) = actions.select_mission {
            self.selected_mission_id = Some(id);
            let step = self
                .data
                .missions
                .iter()
                .find(|m| m.id == id)
                .map(default_step_for_mission)
                .unwrap_or(WizardStep::Step1Repo);
            self.main_view = MainView::Wizard(step);
        }
        if let Some(id) = actions.delete_mission {
            self.data.missions.retain(|m| m.id != id);
            if self.selected_mission_id == Some(id) {
                self.selected_mission_id = self.data.missions.first().map(|m| m.id);
            }
            self.dirty = true;
            self.dopamine
                .push_toast("Removed PR review", tokens.accent_coral);
        }
        if actions.open_repos {
            self.main_view = MainView::Repos;
        }
        if actions.open_templates {
            self.main_view = MainView::Templates;
        }
    }

    pub fn create_new_pr_review(&mut self, tokens: &ThemeTokens) {
        let default_template_id = self.data.templates.first().map(|t| t.id);
        let mission = Mission {
            id: Uuid::new_v4(),
            title: String::new(),
            pr_ref: String::new(),
            branch: String::new(),
            base_branch: "main".to_string(),
            repo_id: None,
            template_id: default_template_id,
            status: MissionStatus::Queued,
            dispatch_style: self.data.settings.default_dispatch_style,
            autonomy: self.data.settings.default_autonomy,
            created_at: Utc::now(),
            ..Default::default()
        };
        let new_id = mission.id;
        self.data.missions.insert(0, mission);
        self.selected_mission_id = Some(new_id);
        self.sidebar_filter = SidebarFilter::Active;
        self.wizard_state.new_extra_check.clear();
        self.wizard_state.customize_subagents_open = false;
        self.main_view = MainView::Wizard(WizardStep::Step1Repo);
        self.dirty = true;
        self.dopamine
            .push_toast("Started new PR review — Step 1: Pick Repo", tokens.accent_sky);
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
                        m.dispatched_at = Some(Utc::now());
                    }
                    self.dirty = true;
                }
                let origin = burst_origin.unwrap_or_else(|| ctx.content_rect().center());
                self.dopamine.spawn_burst(
                    origin,
                    &[tokens.accent_primary, tokens.accent_sky, tokens.accent_mint],
                    28,
                );
                self.dopamine.push_toast(
                    "Copied! Paste it into your agent now.",
                    tokens.accent_primary,
                );
            }
            Err(err) => {
                self.dopamine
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
        self.dopamine.spawn_burst(
            origin,
            &[tokens.accent_sky, tokens.accent_primary, tokens.accent_mint],
            22,
        );
        self.dopamine.push_toast(
            format!("Copied Full Prompt (~{} tokens)", compiled.approx_tokens_full),
            tokens.accent_sky,
        );
    }

    fn action_toggle_done(&mut self, tokens: &ThemeTokens, burst_origin: Option<Pos2>) {
        let Some(m_id) = self.selected_mission_id else {
            return;
        };
        let Some(pos) = self.data.missions.iter().position(|m| m.id == m_id) else {
            return;
        };
        let target = if self.data.missions[pos].status == MissionStatus::Done {
            MissionStatus::Queued
        } else {
            MissionStatus::Done
        };
        self.set_mission_status(pos, target, tokens, burst_origin);
    }

    fn set_mission_status(
        &mut self,
        idx: usize,
        new_status: MissionStatus,
        tokens: &ThemeTokens,
        burst_origin: Option<Pos2>,
    ) {
        let was_done = self.data.missions[idx].status == MissionStatus::Done;
        self.data.missions[idx].status = new_status;
        match new_status {
            MissionStatus::Dispatched => {
                if self.data.missions[idx].dispatched_at.is_none() {
                    self.data.missions[idx].dispatched_at = Some(Utc::now());
                }
            }
            MissionStatus::Done => {
                self.data.missions[idx].completed_at = Some(Utc::now());
                if !was_done {
                    self.data.stats.record_completion(Local::now().date_naive());
                    if let Some(origin) = burst_origin {
                        self.dopamine.spawn_burst(
                            origin,
                            &[tokens.accent_mint, tokens.accent_amber, tokens.accent_sky],
                            34,
                        );
                    }
                    self.dopamine.push_toast(
                        format!(
                            "PR Done! {}/{} today",
                            self.data.stats.cleared_today,
                            self.data.stats.daily_goal.max(1)
                        ),
                        tokens.accent_mint,
                    );
                }
            }
            MissionStatus::Queued | MissionStatus::Reviewing => {}
        }
        self.dirty = true;
    }

    fn apply_palette_action(
        &mut self,
        ctx: &egui::Context,
        action: PaletteAction,
        tokens: &ThemeTokens,
    ) {
        match action {
            PaletteAction::NewPrReview => {
                self.create_new_pr_review(tokens);
            }
            PaletteAction::CopyPromptAndWrite => {
                self.action_copy_prompt_and_write(ctx, tokens, None);
            }
            PaletteAction::CopyFullPrompt => {
                self.action_copy_full_prompt(ctx, tokens, None);
            }
            PaletteAction::MarkMissionDone => {
                self.action_toggle_done(tokens, Some(ctx.content_rect().center()));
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
                    self.dopamine
                        .push_toast(format!("Agent freedom: {}", next.label()), accent);
                } else {
                    self.dopamine
                        .push_toast("Select a PR first", tokens.accent_amber);
                }
            }
            PaletteAction::ToggleSprint => {
                self.sprint_running = !self.sprint_running;
                self.sprint_last_tick = Instant::now();
                let msg = if self.sprint_running {
                    "Focus Sprint started"
                } else {
                    "Focus Sprint paused"
                };
                self.dopamine.push_toast(msg, tokens.accent_sky);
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
                    self.dopamine.spawn_burst(
                        ctx.content_rect().center(),
                        &[tokens.accent_primary, tokens.accent_sky, tokens.accent_mint],
                        22,
                    );
                    self.dopamine.push_toast(
                        format!("Copied AGENTS.md for {}", repo.name),
                        tokens.accent_mint,
                    );
                } else {
                    self.dopamine
                        .push_toast("No repo selected to export", tokens.accent_amber);
                }
            }
            PaletteAction::RestoreSamplePresets => {
                crate::presets::merge_sample_presets(&mut self.data);
                self.dirty = true;
                self.dopamine
                    .push_toast("Restored sample presets", tokens.accent_sky);
            }
            PaletteAction::GoToRepos => {
                self.main_view = MainView::Repos;
            }
            PaletteAction::GoToTemplates => {
                self.main_view = MainView::Templates;
            }
            PaletteAction::SelectMission(id) => {
                self.selected_mission_id = Some(id);
                let step = self
                    .data
                    .missions
                    .iter()
                    .find(|m| m.id == id)
                    .map(default_step_for_mission)
                    .unwrap_or(WizardStep::Step1Repo);
                self.main_view = MainView::Wizard(step);
            }
            PaletteAction::SwitchRepo(repo_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    m.repo_id = Some(repo_id);
                    self.dirty = true;
                }
                self.repos_state.selected_repo_id = Some(repo_id);
            }
            PaletteAction::SwitchTemplate(tpl_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    m.template_id = Some(tpl_id);
                    m.disabled_step_ids.clear();
                    self.dirty = true;
                }
                self.templates_state.selected_template_id = Some(tpl_id);
            }
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        let open_palette = ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::K));
        if open_palette {
            if self.command_palette.is_open {
                self.command_palette.close();
            } else {
                self.command_palette.open();
            }
            return;
        }

        if self.command_palette.is_open {
            return;
        }

        let (cmd_enter_shift, cmd_enter, cmd_d, cmd_n) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            (
                cmd && i.modifiers.shift && i.key_pressed(egui::Key::Enter),
                cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Enter),
                cmd && i.key_pressed(egui::Key::D),
                cmd && i.key_pressed(egui::Key::N),
            )
        });

        if cmd_enter_shift {
            self.action_copy_full_prompt(ctx, tokens, None);
        } else if cmd_enter {
            self.action_copy_prompt_and_write(ctx, tokens, None);
        } else if cmd_d {
            self.action_toggle_done(tokens, Some(ctx.content_rect().center()));
        } else if cmd_n {
            self.create_new_pr_review(tokens);
        }
    }

    fn start_git_probe(&mut self, mission_id: Uuid, path: PathBuf) {
        let repo_id = self
            .data
            .missions
            .iter()
            .find(|m| m.id == mission_id)
            .and_then(|m| m.repo_id)
            .unwrap_or_else(Uuid::new_v4);
        let (tx, rx) = mpsc::channel();
        self.git_probe_rx = Some(rx);
        std::thread::spawn(move || {
            let status = probe_repo(&path);
            let _ = tx.send(GitProbeResult {
                mission_id,
                repo_id,
                status,
            });
        });
    }

    fn poll_git_probe(&mut self, tokens: &ThemeTokens) {
        let Some(rx) = &self.git_probe_rx else {
            return;
        };
        if let Ok(res) = rx.try_recv() {
            self.git_probe_rx = None;
            if let Some(branch) = &res.status.branch
                && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == res.mission_id)
            {
                m.branch = branch.clone();
                self.dirty = true;
            }
            if let Some(err) = &res.status.error {
                self.dopamine
                    .push_toast(format!("Git probe: {err}"), tokens.accent_amber);
            } else {
                self.dopamine
                    .push_toast("Detected git branch & status", tokens.accent_sky);
            }
            self.git_status_cache.insert(res.repo_id, res.status);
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
            self.dopamine.spawn_burst(
                ctx.content_rect().center_top() + egui::vec2(0.0, 48.0),
                &[tokens.accent_amber, tokens.accent_mint, tokens.accent_primary],
                36,
            );
            self.dopamine.push_toast(
                "Focus Sprint complete! Ship or take a breather.",
                tokens.accent_mint,
            );
        }
    }

    fn copy_text_safe(&self, ctx: &egui::Context, text: &str) {
        ctx.copy_text(text.to_owned());
        let _ = clipboard::copy_to_clipboard(text);
    }

    fn persist_now(&mut self, tokens: &ThemeTokens) {
        if let Err(err) = self.storage.save_all(&self.data) {
            self.dopamine
                .push_toast(format!("Save error: {err}"), tokens.accent_coral);
        }
        self.dirty = false;
    }
}

pub fn default_step_for_mission(mission: &Mission) -> WizardStep {
    match mission.status {
        MissionStatus::Dispatched | MissionStatus::Done => WizardStep::Step4Copy,
        MissionStatus::Queued | MissionStatus::Reviewing => {
            if mission.repo_id.is_some() {
                WizardStep::Step2PrBranch
            } else {
                WizardStep::Step1Repo
            }
        }
    }
}

impl eframe::App for SquadDeckApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_in_ui(ui);
    }
}

