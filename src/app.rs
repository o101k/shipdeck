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
    ActiveTab, AutonomyLevel, FocusChip, Mission, MissionStatus, OutputTab, ThemeMode,
};
use crate::presets::focus_chips_catalog;
use crate::quick_add::parse_quick_add;
use crate::storage::mission_writer::write_mission_file;
use crate::storage::{AppData, StorageManager};
use crate::ui::command_palette::{CommandPaletteState, PaletteAction, render_command_palette};
use crate::ui::dispatch_dock::render_dispatch_dock;
use crate::ui::left_rail::{QueueFilter, render_left_rail};
use crate::ui::particles::DopamineEngine;
use crate::ui::theme::{ThemeTokens, apply_theme};
use crate::ui::top_bar::render_top_bar;
use crate::ui::workspace::{WorkspaceState, render_workspace};

struct GitProbeResult {
    mission_id: Uuid,
    repo_id: Uuid,
    status: GitStatus,
}

pub struct SquadDeckApp {
    pub storage: StorageManager,
    pub data: AppData,
    pub chips_catalog: Vec<FocusChip>,
    pub active_tab: ActiveTab,
    pub output_tab: OutputTab,
    pub selected_mission_id: Option<Uuid>,
    pub quick_add_input: String,
    pub focus_quick_add: bool,
    pub queue_filter: QueueFilter,
    pub workspace_state: WorkspaceState,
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

        let sprint_mins = data.settings.default_sprint_minutes.max(1);
        let mut dopamine = DopamineEngine::default();
        for warn in warnings {
            dopamine.push_toast(warn, Color32::from_rgb(0xF5, 0x9E, 0x0B));
        }

        let workspace_state = WorkspaceState {
            selected_repo_id: data.repos.first().map(|r| r.id),
            selected_template_id: data.templates.first().map(|t| t.id),
            selected_blueprint_id: data.blueprints.first().map(|b| b.id),
            ..Default::default()
        };

        Self {
            storage,
            data,
            chips_catalog: focus_chips_catalog(),
            active_tab: ActiveTab::Missions,
            output_tab: OutputTab::OneLiner,
            selected_mission_id,
            quick_add_input: String::new(),
            focus_quick_add: false,
            queue_filter: QueueFilter::All,
            workspace_state,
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
            &mut self.active_tab,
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
            self.selected_mission_id,
            &mut self.quick_add_input,
            &mut self.focus_quick_add,
            &mut self.queue_filter,
        );
        self.apply_left_rail_actions(left_actions, &tokens);

        if self.active_tab == ActiveTab::Missions {
            let compiled = self.compiled_selected();
            let (mut autonomy, mut style, status, last_file) = self
                .selected_mission_id
                .and_then(|id| self.data.missions.iter().find(|m| m.id == id))
                .map(|m| {
                    (
                        m.autonomy,
                        m.dispatch_style,
                        Some(m.status),
                        m.last_mission_file.as_deref().map(PathBuf::from),
                    )
                })
                .unwrap_or((
                    self.data.settings.default_autonomy,
                    self.data.settings.default_dispatch_style,
                    None,
                    None,
                ));

            let next_queued_id = self
                .data
                .missions
                .iter()
                .find(|m| m.status == MissionStatus::Queued && Some(m.id) != self.selected_mission_id)
                .map(|m| m.id);

            let prev_autonomy = autonomy;
            let prev_style = style;
            let dock_actions = render_dispatch_dock(
                ui,
                &tokens,
                &mut autonomy,
                &mut style,
                &mut self.output_tab,
                status,
                last_file.as_deref(),
                compiled.as_ref(),
                next_queued_id,
            );

            if (autonomy != prev_autonomy || style != prev_style)
                && let Some(id) = self.selected_mission_id
                && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == id)
            {
                m.autonomy = autonomy;
                m.dispatch_style = style;
                self.dirty = true;
            }

            if let Some(origin) = dock_actions.copy_one_liner_and_write {
                self.action_copy_one_liner_and_write(&ctx, &tokens, Some(origin));
            }
            if let Some(origin) = dock_actions.copy_full_prompt {
                self.action_copy_full_prompt(&ctx, &tokens, Some(origin));
            }
            if dock_actions.copy_file_path
                && let Some(c) = compiled.as_ref()
            {
                let p = c.mission_file_path.display().to_string();
                self.copy_text_safe(&ctx, &p);
                self.dopamine
                    .push_toast("Copied mission file path", tokens.accent_sky);
            }
            if let Some(origin) = dock_actions.toggle_done {
                self.action_toggle_done(&tokens, Some(origin));
            }
            if let Some(next_id) = dock_actions.jump_next_queued {
                self.selected_mission_id = Some(next_id);
            }
        }

        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(tokens.bg_canvas)
                    .inner_margin(Margin::same(12)),
            )
            .show(ui, |ui| {
                let ws_actions = render_workspace(
                    ui,
                    &tokens,
                    self.active_tab,
                    &mut self.data,
                    &mut self.selected_mission_id,
                    &self.chips_catalog,
                    &self.git_status_cache,
                    self.git_probe_rx.is_some(),
                    &mut self.workspace_state,
                );
                if ws_actions.dirty {
                    self.dirty = true;
                }
                if let Some((msg, col)) = ws_actions.toast {
                    self.dopamine.push_toast(msg, col);
                }
                if let Some((origin, palette)) = ws_actions.burst {
                    self.dopamine.spawn_burst(origin, &palette, 22);
                }
                if let Some(txt) = ws_actions.copy_text {
                    self.copy_text_safe(&ctx, &txt);
                }
                if let Some((mission_id, path)) = ws_actions.request_git_probe {
                    self.start_git_probe(mission_id, path);
                }
                if ws_actions.create_first_mission {
                    self.create_quick_mission("PR: New mission", &tokens);
                }
                if let Some(tab) = ws_actions.switch_tab {
                    self.active_tab = tab;
                }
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

    fn apply_top_bar_actions(&mut self, actions: crate::ui::top_bar::TopBarActions, tokens: &ThemeTokens) {
        if actions.open_command_palette {
            self.command_palette.open();
        }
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
        if let Some(raw) = actions.quick_add_submitted {
            self.create_quick_mission(&raw, tokens);
            self.quick_add_input.clear();
        }
        if let Some(id) = actions.select_mission {
            self.selected_mission_id = Some(id);
            self.active_tab = ActiveTab::Missions;
        }
        if let Some(id) = actions.cycle_status
            && let Some(pos) = self.data.missions.iter().position(|m| m.id == id)
        {
            let next_status = self.data.missions[pos].status.next();
            self.set_mission_status(pos, next_status, tokens, None);
        }
        if let Some(id) = actions.delete_mission {
            self.data.missions.retain(|m| m.id != id);
            if self.selected_mission_id == Some(id) {
                self.selected_mission_id = self.data.missions.first().map(|m| m.id);
            }
            self.dirty = true;
            self.dopamine
                .push_toast("Deleted mission", tokens.accent_coral);
        }
    }

    fn create_quick_mission(&mut self, raw: &str, tokens: &ThemeTokens) {
        let parsed = parse_quick_add(raw, &self.data.repos);
        let fallback_repo = self
            .selected_mission_id
            .and_then(|id| self.data.missions.iter().find(|m| m.id == id))
            .and_then(|m| m.repo_id)
            .or_else(|| self.data.repos.first().map(|r| r.id));
        let repo_id = parsed.matched_repo_id.or(fallback_repo);
        let repo = repo_id.and_then(|id| self.data.repos.iter().find(|r| r.id == id));

        let template_id = repo
            .and_then(|r| r.default_template_id)
            .or_else(|| self.data.templates.first().map(|t| t.id));
        let base_branch = repo
            .map(|r| r.default_base_branch.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "main".to_string());

        let mission = Mission {
            id: Uuid::new_v4(),
            title: parsed.title,
            pr_ref: parsed.pr_ref,
            branch: parsed.branch,
            base_branch,
            repo_id,
            template_id,
            status: MissionStatus::Queued,
            dispatch_style: self.data.settings.default_dispatch_style,
            autonomy: self.data.settings.default_autonomy,
            created_at: Utc::now(),
            ..Default::default()
        };
        let new_id = mission.id;
        self.data.missions.insert(0, mission);
        self.selected_mission_id = Some(new_id);
        self.active_tab = ActiveTab::Missions;
        self.dirty = true;
        self.dopamine
            .push_toast("Added PR mission to queue", tokens.accent_sky);
    }

    fn action_copy_one_liner_and_write(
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
                self.copy_text_safe(ctx, &compiled.one_liner);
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
                    26,
                );
                self.dopamine.push_toast(
                    format!("Copied One-Liner & wrote {file_name}"),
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
                            "Mission Done! {}/{} today",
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
            PaletteAction::CopyOneLinerAndWrite => {
                self.action_copy_one_liner_and_write(ctx, tokens, None);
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
                        .push_toast(format!("Autonomy: {}", next.label()), accent);
                } else {
                    self.dopamine.push_toast(
                        "Select a mission to change autonomy",
                        tokens.accent_amber,
                    );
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
                    .or(self.workspace_state.selected_repo_id)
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
                        .push_toast("No repository selected to export", tokens.accent_amber);
                }
            }
            PaletteAction::RestoreSamplePresets => {
                crate::presets::merge_sample_presets(&mut self.data);
                self.dirty = true;
                self.dopamine
                    .push_toast("Restored missing sample presets", tokens.accent_sky);
            }
            PaletteAction::FocusQuickAdd => {
                self.focus_quick_add = true;
                self.active_tab = ActiveTab::Missions;
            }
            PaletteAction::SwitchTab(tab) => {
                self.active_tab = tab;
            }
            PaletteAction::SelectMission(id) => {
                self.selected_mission_id = Some(id);
                self.active_tab = ActiveTab::Missions;
            }
            PaletteAction::SwitchRepo(repo_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    m.repo_id = Some(repo_id);
                    self.dirty = true;
                }
                self.workspace_state.selected_repo_id = Some(repo_id);
            }
            PaletteAction::SwitchSquad(tpl_id) => {
                if let Some(m_id) = self.selected_mission_id
                    && let Some(m) = self.data.missions.iter_mut().find(|m| m.id == m_id)
                {
                    m.template_id = Some(tpl_id);
                    m.disabled_step_ids.clear();
                    self.dirty = true;
                }
                self.workspace_state.selected_template_id = Some(tpl_id);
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

        // When Command Palette is open, let it own all keyboard events cleanly.
        if self.command_palette.is_open {
            return;
        }

        let (cmd_enter_shift, cmd_enter, cmd_d, cmd_n, cmd_1, cmd_2, cmd_3, cmd_4) =
            ctx.input(|i| {
                let cmd = i.modifiers.command;
                (
                    cmd && i.modifiers.shift && i.key_pressed(egui::Key::Enter),
                    cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Enter),
                    cmd && i.key_pressed(egui::Key::D),
                    cmd && i.key_pressed(egui::Key::N),
                    cmd && i.key_pressed(egui::Key::Num1),
                    cmd && i.key_pressed(egui::Key::Num2),
                    cmd && i.key_pressed(egui::Key::Num3),
                    cmd && i.key_pressed(egui::Key::Num4),
                )
            });

        if cmd_enter_shift {
            self.action_copy_full_prompt(ctx, tokens, None);
        } else if cmd_enter {
            self.action_copy_one_liner_and_write(ctx, tokens, None);
        } else if cmd_d {
            self.action_toggle_done(tokens, Some(ctx.content_rect().center()));
        } else if cmd_n {
            self.focus_quick_add = true;
            self.active_tab = ActiveTab::Missions;
        } else if cmd_1 {
            self.active_tab = ActiveTab::Missions;
        } else if cmd_2 {
            self.active_tab = ActiveTab::Repos;
        } else if cmd_3 {
            self.active_tab = ActiveTab::Squads;
        } else if cmd_4 {
            self.active_tab = ActiveTab::Blueprints;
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
                    .push_toast("Refreshed git branch & status", tokens.accent_sky);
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
            self.dopamine
                .push_toast("Focus Sprint complete! Ship or take a breather.", tokens.accent_mint);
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

impl eframe::App for SquadDeckApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_in_ui(ui);
    }
}
