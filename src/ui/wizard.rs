use std::collections::BTreeMap;
use std::path::PathBuf;

use egui::{Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Sense, Stroke, Ui};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::git_probe::{GitStatus, WorktreeInfo};
use crate::model::{
    AutonomyLevel, FindingSeverity, FocusChip, MissionStatus, OutputTab, RepoProfile,
    ReportVerdict,
};
use crate::quick_add::parse_quick_add;
use crate::storage::AppData;

use super::theme::{ThemeTokens, color_with_alpha, parse_hex_color};
use super::widgets::{badge_pill, pill_chip, section_card, shortcut_label, stage_color};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WizardStep {
    #[default]
    Step1Repo,
    Step2PrBranch,
    Step3Checks,
    Step4Copy,
}

impl WizardStep {
    pub fn all() -> &'static [Self] {
        &[
            Self::Step1Repo,
            Self::Step2PrBranch,
            Self::Step3Checks,
            Self::Step4Copy,
        ]
    }

    pub fn number(self) -> usize {
        match self {
            Self::Step1Repo => 1,
            Self::Step2PrBranch => 2,
            Self::Step3Checks => 3,
            Self::Step4Copy => 4,
        }
    }

    pub fn short_title(self) -> &'static str {
        match self {
            Self::Step1Repo => "1. Repo",
            Self::Step2PrBranch => "2. PR & Branch",
            Self::Step3Checks => "3. What to Check",
            Self::Step4Copy => "4. Copy & Send",
        }
    }
}

#[derive(Default)]
pub struct WizardState {
    pub add_repo_open: bool,
    pub new_repo_name: String,
    pub new_repo_path: String,
    pub new_repo_guidance: String,
    pub new_extra_check: String,
    pub customize_subagents_open: bool,
}

pub struct WizardActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub next_step: Option<WizardStep>,
    pub request_git_probe: Option<(Uuid, PathBuf)>,
    pub request_worktree_scan: Option<PathBuf>,
    pub copy_prompt_and_write: Option<Pos2>,
    pub copy_full_prompt: Option<Pos2>,
    pub copy_file_path: bool,
    pub toggle_done: Option<Pos2>,
    pub start_next_pr: bool,
}

impl WizardActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            next_step: None,
            request_git_probe: None,
            request_worktree_scan: None,
            copy_prompt_and_write: None,
            copy_full_prompt: None,
            copy_file_path: false,
            toggle_done: None,
            start_next_pr: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_wizard(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    step: WizardStep,
    data: &mut AppData,
    selected_mission_id: Option<Uuid>,
    chips_catalog: &[FocusChip],
    git_status_cache: &BTreeMap<PathBuf, GitStatus>,
    git_probe_pending: bool,
    worktrees_cache: &BTreeMap<PathBuf, Result<Vec<WorktreeInfo>, String>>,
    worktree_probe_pending: bool,
    output_tab: &mut OutputTab,
    compiled: Option<&CompiledMission>,
    state: &mut WizardState,
) -> WizardActions {
    let mut actions = WizardActions::empty();

    let Some(mission_id) = selected_mission_id else {
        ui.add_space(48.0);
        section_card(ui, tokens, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Ready to review a Pull Request?")
                        .size(18.0)
                        .family(super::theme::semibold_family())
                        .color(tokens.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Start a new PR review in 4 quick steps and copy a tailored prompt for your AI coding agent.",
                    )
                    .size(13.0)
                    .color(tokens.text_secondary),
                );
                ui.add_space(16.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("+ New PR Review")
                                .size(13.5)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(tokens.accent_primary)
                        .corner_radius(CornerRadius::same(9))
                        .min_size(egui::vec2(190.0, 38.0)),
                    )
                    .clicked()
                {
                    actions.start_next_pr = true;
                }
                ui.add_space(12.0);
            });
        });
        return actions;
    };

    let Some(m_idx) = data.missions.iter().position(|m| m.id == mission_id) else {
        return actions;
    };

    // 4-step clickable stepper bar at top
    render_stepper_bar(ui, tokens, step, &mut actions);
    ui.add_space(14.0);

    ScrollArea::vertical()
        .id_salt("wizard_center_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match step {
            WizardStep::Step1Repo => {
                render_step1_repo(ui, tokens, data, m_idx, state, &mut actions);
            }
            WizardStep::Step2PrBranch => {
                render_step2_pr_branch(
                    ui,
                    tokens,
                    data,
                    m_idx,
                    git_status_cache,
                    git_probe_pending,
                    worktrees_cache,
                    worktree_probe_pending,
                    &mut actions,
                );
            }
            WizardStep::Step3Checks => {
                render_step3_checks(ui, tokens, data, m_idx, chips_catalog, state, &mut actions);
            }
            WizardStep::Step4Copy => {
                render_step4_copy(
                    ui,
                    tokens,
                    data,
                    m_idx,
                    output_tab,
                    compiled,
                    &mut actions,
                );
            }
        });

    actions
}

fn render_stepper_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    current: WizardStep,
    actions: &mut WizardActions,
) {
    let steps = WizardStep::all();
    let current_num = current.number();

    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (idx, s) in steps.iter().enumerate() {
                    let s_num = s.number();
                    let is_current = *s == current;
                    let is_completed = s_num < current_num;

                    let (fill, border_col, text_col, dot_col) = if is_current {
                        (
                            color_with_alpha(tokens.accent_primary, 36),
                            tokens.accent_primary,
                            tokens.text_primary,
                            tokens.accent_primary,
                        )
                    } else if is_completed {
                        (
                            color_with_alpha(tokens.accent_mint, 20),
                            color_with_alpha(tokens.accent_mint, 130),
                            tokens.text_primary,
                            tokens.accent_mint,
                        )
                    } else {
                        (
                            tokens.bg_surface_elevated,
                            tokens.border_subtle,
                            tokens.text_muted,
                            tokens.text_muted,
                        )
                    };

                    let step_scope = ui.scope_builder(
                        egui::UiBuilder::new().sense(Sense::click()),
                        |ui| {
                            Frame::new()
                                .fill(fill)
                                .stroke(Stroke::new(if is_current { 1.4 } else { 1.0 }, border_col))
                                .corner_radius(CornerRadius::same(16))
                                .inner_margin(Margin::symmetric(11, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(7.0, 7.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(dot_rect.center(), 3.3, dot_col);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(s.short_title())
                                                    .size(12.0)
                                                    .strong()
                                                    .color(text_col),
                                            )
                                            .selectable(false),
                                        );
                                    });
                                });
                        },
                    );
                    let resp = step_scope.response;
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            s.short_title(),
                        )
                    });

                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        actions.next_step = Some(*s);
                    }

                    if idx + 1 < steps.len() {
                        let line_col = if is_completed {
                            color_with_alpha(tokens.accent_mint, 140)
                        } else {
                            tokens.border_subtle
                        };
                        let avail = ((ui.available_width()
                            - (steps.len() - 1 - idx) as f32 * 135.0)
                            / (steps.len() - 1 - idx) as f32)
                            .clamp(12.0, 42.0);
                        let (line_rect, _) =
                            ui.allocate_exact_size(egui::vec2(avail, 16.0), Sense::hover());
                        ui.painter().line_segment(
                            [
                                Pos2::new(line_rect.left(), line_rect.center().y),
                                Pos2::new(line_rect.right(), line_rect.center().y),
                            ],
                            Stroke::new(1.5, line_col),
                        );
                    }
                }
            });
        });
}

fn render_step1_repo(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    section_card(ui, tokens, |ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Which repo is this PR in?")
                .size(19.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("Pick the repository you're reviewing, or add a new one in 10 seconds.")
                .size(13.0)
                .color(tokens.text_secondary),
        );
        ui.add_space(16.0);

        let selected_repo_id = data.missions[m_idx].repo_id;
        let repos_snapshot = data.repos.clone();

        // 2-column grid of clickable Repo Cards
        for pair in repos_snapshot.chunks(2) {
            ui.columns(2, |cols| {
                for (col_idx, repo) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = selected_repo_id == Some(repo.id);
                    let fill = if is_selected {
                        color_with_alpha(tokens.accent_primary, 30)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let stroke = if is_selected {
                        Stroke::new(1.6, tokens.accent_primary)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };

                    let card_scope = ui.scope_builder(
                        egui::UiBuilder::new().sense(Sense::click()),
                        |ui| {
                            Frame::new()
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&repo.name)
                                                    .size(14.0)
                                                    .strong()
                                                    .color(tokens.text_primary),
                                            )
                                            .selectable(false),
                                        );
                                        if is_selected {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    badge_pill(
                                                        ui,
                                                        "SELECTED",
                                                        tokens.accent_primary,
                                                    );
                                                },
                                            );
                                        }
                                    });
                                    ui.add_space(6.0);
                                    if !repo.tech_stack.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing =
                                                egui::vec2(5.0, 4.0);
                                            for tag in repo.tech_stack.iter().take(4) {
                                                Frame::new()
                                                    .fill(tokens.bg_input)
                                                    .corner_radius(CornerRadius::same(5))
                                                    .inner_margin(Margin::symmetric(6, 2))
                                                    .show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(tag)
                                                                    .size(10.5)
                                                                    .color(tokens.text_secondary),
                                                            )
                                                            .selectable(false),
                                                        );
                                                    });
                                            }
                                        });
                                        ui.add_space(5.0);
                                    }
                                    let summary = repo_verification_summary(repo);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(summary)
                                                .size(11.5)
                                                .color(tokens.text_muted),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                });
                        },
                    );
                    let card_resp = card_scope.response;
                    card_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            format!("Select Repo: {}", repo.name),
                        )
                    });

                    if card_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if card_resp.clicked() {
                        let mission = &mut data.missions[m_idx];
                        mission.repo_id = Some(repo.id);
                        if (mission.base_branch.trim().is_empty()
                            || mission.base_branch == "main")
                            && !repo.default_base_branch.trim().is_empty()
                        {
                            mission.base_branch = repo.default_base_branch.clone();
                        }
                        if mission.template_id.is_none() {
                            mission.template_id = repo
                                .default_template_id
                                .or_else(|| data.templates.first().map(|t| t.id));
                        }
                        actions.dirty = true;
                    }
                }
            });
            ui.add_space(8.0);
        }

        ui.add_space(6.0);

        // + Add a New Repo inline expandable card
        let toggle_label = if state.add_repo_open {
            "- Hide Add Repo Form"
        } else {
            "+ Add a New Repo"
        };
        Frame::new()
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(
                1.0,
                if state.add_repo_open {
                    tokens.accent_mint
                } else {
                    tokens.border_subtle
                },
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(toggle_label)
                                .size(12.5)
                                .strong()
                                .color(tokens.accent_mint),
                        )
                        .fill(color_with_alpha(tokens.accent_mint, 20))
                        .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_mint, 100)))
                        .corner_radius(CornerRadius::same(8)),
                    )
                    .clicked()
                {
                    state.add_repo_open = !state.add_repo_open;
                }

                if state.add_repo_open {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("1. Repo Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_repo_name)
                            .hint_text("e.g. my-api")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 7)),
                    );

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("2. Local Folder (optional)")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.new_repo_path)
                                .hint_text("/path/to/repo (lets SquadDeck auto-detect worktrees & git branches)")
                                .desired_width((ui.available_width() - 96.0).max(160.0))
                                .margin(Margin::symmetric(10, 7)),
                        );
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Browse...").size(12.0))
                                    .min_size(egui::vec2(86.0, 30.0)),
                            )
                            .clicked()
                            && let Some(picked) = rfd::FileDialog::new().pick_folder()
                        {
                            state.new_repo_path = picked.display().to_string();
                            if state.new_repo_name.trim().is_empty()
                                && let Some(folder_name) =
                                    picked.file_name().and_then(|n| n.to_str())
                            {
                                state.new_repo_name = folder_name.to_string();
                            }
                        }
                    });

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("3. What should the agent know or verify? (optional, plain English)")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_repo_guidance)
                            .hint_text("e.g. Run tests, check types, watch auth/...")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 7)),
                    );

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for label in [
                            "+ Run tests",
                            "+ Lint & types",
                            "+ Build check",
                            "+ Verify migrations",
                        ] {
                            let phrase = label.strip_prefix("+ ").unwrap_or(label);
                            let has_phrase = state
                                .new_repo_guidance
                                .to_lowercase()
                                .contains(&phrase.to_lowercase());
                            if pill_chip(ui, tokens, label, has_phrase, tokens.accent_mint).clicked()
                                && !has_phrase
                            {
                                let trimmed = state
                                    .new_repo_guidance
                                    .trim()
                                    .trim_end_matches(';')
                                    .trim_end();
                                if trimmed.is_empty() {
                                    state.new_repo_guidance = phrase.to_string();
                                } else {
                                    state.new_repo_guidance = format!("{trimmed}; {phrase}");
                                }
                            }
                        }
                    });

                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_save = !state.new_repo_name.trim().is_empty();
                        if ui
                            .add_enabled(
                                can_save,
                                egui::Button::new(
                                    RichText::new("Save Repo & Continue ->")
                                        .size(12.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(tokens.accent_mint)
                                .corner_radius(CornerRadius::same(8))
                                .min_size(egui::vec2(190.0, 34.0)),
                            )
                            .clicked()
                        {
                            let id = Uuid::new_v4();
                            let name = state.new_repo_name.trim().to_string();
                            let slug = slugify_simple(&name);
                            let local_path = if state.new_repo_path.trim().is_empty() {
                                None
                            } else {
                                Some(PathBuf::from(state.new_repo_path.trim()))
                            };
                            let default_tpl = data.templates.first().map(|t| t.id);
                            data.repos.push(RepoProfile {
                                id,
                                name: name.clone(),
                                slug,
                                local_path,
                                default_base_branch: "main".to_string(),
                                verification_notes: state.new_repo_guidance.trim().to_string(),
                                default_template_id: default_tpl,
                                ..Default::default()
                            });
                            let mission = &mut data.missions[m_idx];
                            mission.repo_id = Some(id);
                            if mission.template_id.is_none() {
                                mission.template_id = default_tpl;
                            }
                            state.new_repo_name.clear();
                            state.new_repo_path.clear();
                            state.new_repo_guidance.clear();
                            state.add_repo_open = false;
                            actions.dirty = true;
                            actions.toast =
                                Some((format!("Saved repo '{name}'"), tokens.accent_mint));
                            actions.next_step = Some(WizardStep::Step2PrBranch);
                        }
                    });
                }
            });

        ui.add_space(16.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Next: PR & Branch ->")
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(tokens.accent_primary)
                        .corner_radius(CornerRadius::same(9))
                        .min_size(egui::vec2(180.0, 38.0)),
                    )
                    .clicked()
                {
                    actions.next_step = Some(WizardStep::Step2PrBranch);
                }
            });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_step2_pr_branch(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    git_status_cache: &BTreeMap<PathBuf, GitStatus>,
    git_probe_pending: bool,
    worktrees_cache: &BTreeMap<PathBuf, Result<Vec<WorktreeInfo>, String>>,
    worktree_probe_pending: bool,
    actions: &mut WizardActions,
) {
    let repos_snapshot = data.repos.clone();

    section_card(ui, tokens, |ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Link your PR and Branch")
                .size(19.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Paste a PR link or number and pick its worktree or branch so your agent inspects the exact checkout.",
            )
            .size(13.0)
            .color(tokens.text_secondary),
        );
        ui.add_space(18.0);

        // Row 1: PR Link or Number + smart URL auto-fill
        ui.label(
            RichText::new("1. PR Link or Number")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(4.0);
        let pr_resp = ui.add(
            egui::TextEdit::singleline(&mut data.missions[m_idx].pr_ref)
                .hint_text("Paste GitHub/GitLab PR URL or #418...")
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(12, 9)),
        );
        if pr_resp.changed() {
            actions.dirty = true;
        }

        let current_pr_input = data.missions[m_idx].pr_ref.trim().to_string();
        let looks_like_url = current_pr_input.starts_with("http://")
            || current_pr_input.starts_with("https://");
        let enter_on_pr = pr_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        if looks_like_url {
            let parsed = parse_quick_add(&current_pr_input, &repos_snapshot);
            if !parsed.pr_ref.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let matched_repo_name = parsed
                        .matched_repo_id
                        .and_then(|rid| repos_snapshot.iter().find(|r| r.id == rid))
                        .map(|r| r.name.as_str());
                    let preview_txt = if let Some(rname) = matched_repo_name {
                        format!("Detected {} in {}", parsed.pr_ref, rname)
                    } else {
                        format!("Detected {}", parsed.pr_ref)
                    };
                    ui.label(
                        RichText::new(preview_txt)
                            .size(11.5)
                            .color(tokens.accent_sky),
                    );
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Auto-fill from URL")
                                    .size(11.5)
                                    .strong()
                                    .color(tokens.accent_sky),
                            )
                            .fill(color_with_alpha(tokens.accent_sky, 24))
                            .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_sky, 110)))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                        || enter_on_pr
                    {
                        let m = &mut data.missions[m_idx];
                        m.pr_ref = parsed.pr_ref;
                        if m.title.trim().is_empty() || m.title == "New PR Review" {
                            m.title = parsed.title;
                        }
                        if let Some(rid) = parsed.matched_repo_id {
                            m.repo_id = Some(rid);
                            if let Some(repo) = repos_snapshot.iter().find(|r| r.id == rid) {
                                if !repo.default_base_branch.is_empty() {
                                    m.base_branch = repo.default_base_branch.clone();
                                }
                                if m.template_id.is_none() {
                                    m.template_id = repo.default_template_id;
                                }
                            }
                        }
                        actions.dirty = true;
                        actions.toast = Some(("Auto-filled PR details".to_string(), tokens.accent_sky));
                    }
                });
            }
        } else if enter_on_pr && !current_pr_input.is_empty() {
            let parsed = parse_quick_add(&current_pr_input, &repos_snapshot);
            if !parsed.pr_ref.is_empty() {
                let m = &mut data.missions[m_idx];
                m.pr_ref = parsed.pr_ref;
                if m.title.trim().is_empty() && !parsed.title.is_empty() {
                    m.title = parsed.title;
                }
                if let Some(rid) = parsed.matched_repo_id {
                    m.repo_id = Some(rid);
                }
                actions.dirty = true;
            }
        }

        ui.add_space(16.0);

        // Row 2: Worktree & Branch (worktree-first)
        let selected_repo = data.missions[m_idx]
            .repo_id
            .and_then(|rid| repos_snapshot.iter().find(|r| r.id == rid));
        let local_repo_path = selected_repo.and_then(|r| r.local_path.clone());
        let mission_id = data.missions[m_idx].id;

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("2. Worktree & Branch")
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            if let Some(repo_path) = &local_repo_path {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let scan_label = if worktree_probe_pending {
                        "Scanning worktrees..."
                    } else {
                        "Refresh Worktrees"
                    };
                    if ui
                        .add_enabled(
                            !worktree_probe_pending,
                            egui::Button::new(
                                RichText::new(scan_label)
                                    .size(11.0)
                                    .color(tokens.accent_sky),
                            )
                            .fill(color_with_alpha(tokens.accent_sky, 18))
                            .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_sky, 90)))
                            .corner_radius(CornerRadius::same(7))
                            .min_size(egui::vec2(118.0, 24.0)),
                        )
                        .clicked()
                    {
                        actions.request_worktree_scan = Some(repo_path.clone());
                    }
                });
            }
        });
        ui.add_space(6.0);

        // Auto-discovered worktree picker (linked worktrees first, main checkout last)
        if let Some(repo_path) = &local_repo_path
            && let Some(wt_result) = worktrees_cache.get(repo_path)
        {
            match wt_result {
                Ok(worktrees) if !worktrees.is_empty() => {
                    let current_wt = data.missions[m_idx].worktree_path.clone();
                    let current_branch = data.missions[m_idx].branch.clone();
                    Frame::new()
                        .fill(tokens.bg_surface_elevated)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for wt in worktrees {
                                    let is_selected = if wt.is_main {
                                        current_wt.is_none()
                                            && !current_branch.is_empty()
                                            && wt.branch.as_deref() == Some(current_branch.as_str())
                                    } else {
                                        current_wt.as_ref() == Some(&wt.path)
                                    };
                                    let branch_label = wt.branch_or_head();
                                    let suffix = if wt.is_main {
                                        "main checkout".to_string()
                                    } else {
                                        wt.folder_name()
                                    };
                                    let pill_text = if suffix == branch_label {
                                        branch_label.clone()
                                    } else {
                                        format!("{branch_label} · {suffix}")
                                    };
                                    let accent = if wt.is_main {
                                        tokens.accent_sky
                                    } else {
                                        tokens.accent_mint
                                    };
                                    let fill = if is_selected {
                                        color_with_alpha(accent, 38)
                                    } else {
                                        tokens.bg_input
                                    };
                                    let stroke = if is_selected {
                                        Stroke::new(1.4, accent)
                                    } else {
                                        Stroke::new(1.0, tokens.border_subtle)
                                    };
                                    let btn = ui.add(
                                        egui::Button::new(
                                            RichText::new(&pill_text)
                                                .size(11.5)
                                                .strong()
                                                .color(if is_selected {
                                                    tokens.text_primary
                                                } else {
                                                    tokens.text_secondary
                                                }),
                                        )
                                        .fill(fill)
                                        .stroke(stroke)
                                        .corner_radius(CornerRadius::same(14)),
                                    );
                                    let btn = btn.on_hover_text(wt.path.display().to_string());
                                    if btn.clicked() {
                                        let m = &mut data.missions[m_idx];
                                        if wt.is_main {
                                            m.worktree_path = None;
                                        } else {
                                            m.worktree_path = Some(wt.path.clone());
                                        }
                                        if let Some(b) = &wt.branch {
                                            m.branch = b.clone();
                                        }
                                        actions.dirty = true;
                                        actions.request_git_probe =
                                            Some((mission_id, wt.path.clone()));
                                    }
                                }
                            });
                        });
                    ui.add_space(8.0);
                }
                Ok(_) => {}
                Err(err) => {
                    ui.label(
                        RichText::new(format!("Worktree scan: {err}"))
                            .size(11.0)
                            .color(tokens.text_muted),
                    );
                    ui.add_space(6.0);
                }
            }
        }

        // Manual Worktree Folder path + Browse... + Clear
        ui.horizontal(|ui| {
            let has_wt = data.missions[m_idx].worktree_path.is_some();
            let mut wt_str = data.missions[m_idx]
                .worktree_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let reserved = if has_wt { 154.0 } else { 96.0 };
            let wt_hint = if local_repo_path.is_some() {
                "Worktree folder (pick above or paste/browse path)"
            } else {
                "Worktree folder path (optional — enables branch detection)"
            };
            if ui
                .add(
                    egui::TextEdit::singleline(&mut wt_str)
                        .hint_text(wt_hint)
                        .desired_width((ui.available_width() - reserved).max(160.0))
                        .margin(Margin::symmetric(10, 7)),
                )
                .changed()
            {
                let trimmed = wt_str.trim();
                data.missions[m_idx].worktree_path = if trimmed.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(trimmed))
                };
                actions.dirty = true;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("Browse...").size(11.5))
                        .min_size(egui::vec2(84.0, 30.0)),
                )
                .clicked()
                && let Some(picked) = rfd::FileDialog::new().pick_folder()
            {
                data.missions[m_idx].worktree_path = Some(picked.clone());
                actions.dirty = true;
                actions.request_git_probe = Some((mission_id, picked));
            }
            if has_wt
                && ui
                    .add(
                        egui::Button::new(
                            RichText::new("Clear")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        )
                        .min_size(egui::vec2(52.0, 30.0)),
                    )
                    .clicked()
            {
                data.missions[m_idx].worktree_path = None;
                actions.dirty = true;
            }
        });

        ui.add_space(8.0);

        // Branch Name + Detect Git Branch + into Base Branch
        let active_git_path = data.missions[m_idx]
            .worktree_path
            .clone()
            .or_else(|| local_repo_path.clone());
        let active_git_status = active_git_path
            .as_ref()
            .and_then(|p| git_status_cache.get(p));

        ui.horizontal(|ui| {
            let branch_w = if active_git_path.is_some() {
                (ui.available_width() - 310.0).max(180.0)
            } else {
                (ui.available_width() - 165.0).max(200.0)
            };
            if ui
                .add(
                    egui::TextEdit::singleline(&mut data.missions[m_idx].branch)
                        .hint_text("feat/your-branch")
                        .desired_width(branch_w)
                        .margin(Margin::symmetric(10, 8)),
                )
                .changed()
            {
                actions.dirty = true;
            }

            if let Some(path) = active_git_path {
                let btn_text = if git_probe_pending {
                    "Detecting..."
                } else {
                    "Detect Git Branch"
                };
                if ui
                    .add_enabled(
                        !git_probe_pending,
                        egui::Button::new(
                            RichText::new(btn_text)
                                .size(11.5)
                                .color(tokens.accent_sky),
                        )
                        .fill(color_with_alpha(tokens.accent_sky, 22))
                        .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_sky, 100)))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(egui::vec2(126.0, 32.0)),
                    )
                    .clicked()
                {
                    actions.request_git_probe = Some((mission_id, path));
                }
            }

            ui.label(
                RichText::new("into")
                    .size(12.0)
                    .color(tokens.text_muted),
            );
            if ui
                .add(
                    egui::TextEdit::singleline(&mut data.missions[m_idx].base_branch)
                        .hint_text("main")
                        .desired_width(100.0)
                        .margin(Margin::symmetric(10, 8)),
                )
                .changed()
            {
                actions.dirty = true;
            }
        });

        let has_worktree = data.missions[m_idx].worktree_path.is_some()
            || active_git_status.is_some_and(|gs| gs.is_worktree);
        if has_worktree || active_git_status.is_some() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if has_worktree {
                    badge_pill(ui, "WORKTREE", tokens.accent_mint);
                }
                if let Some(gs) = active_git_status {
                    if let Some(err) = &gs.error {
                        badge_pill(ui, err, tokens.accent_amber);
                    } else {
                        if let Some(b) = &gs.branch {
                            badge_pill(ui, b, tokens.accent_sky);
                        }
                        if let Some(dirty) = gs.dirty_files {
                            if dirty == 0 {
                                badge_pill(ui, "clean", tokens.accent_mint);
                            } else {
                                badge_pill(ui, &format!("{dirty} dirty"), tokens.accent_amber);
                            }
                        }
                    }
                }
            });
        }

        ui.add_space(16.0);

        // Row 3: Short Title / What is this PR about?
        ui.label(
            RichText::new("3. Short Title / What is this PR about? (optional)")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(4.0);
        if ui
            .add(
                egui::TextEdit::singleline(&mut data.missions[m_idx].title)
                    .hint_text("e.g. Fix Stripe webhook idempotency")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(12, 9)),
            )
            .changed()
        {
            actions.dirty = true;
        }

        ui.add_space(20.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("<- Back")
                            .size(12.5)
                            .color(tokens.text_secondary),
                    )
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(9))
                    .min_size(egui::vec2(100.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Next: What to Check ->")
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(tokens.accent_primary)
                        .corner_radius(CornerRadius::same(9))
                        .min_size(egui::vec2(200.0, 38.0)),
                    )
                    .clicked()
                {
                    actions.next_step = Some(WizardStep::Step3Checks);
                }
            });
        });
    });
}

fn render_step3_checks(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    chips_catalog: &[FocusChip],
    state: &mut WizardState,
    actions: &mut WizardActions,
) {
    let templates_snapshot = data.templates.clone();
    let mission = &mut data.missions[m_idx];

    section_card(ui, tokens, |ui| {
        ui.add_space(2.0);
        ui.label(
            RichText::new("What should your agent check?")
                .size(18.5)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Pick a review template, tap any extra focus areas, and jot down anything specific for this PR.",
            )
            .size(12.5)
            .color(tokens.text_secondary),
        );
        ui.add_space(10.0);

        // 1. Choose a Template (Review Squad)
        ui.label(
            RichText::new("1. Choose a Template (Review Squad)")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(6.0);

        for pair in templates_snapshot.chunks(2) {
            ui.columns(2, |cols| {
                for (col_idx, tpl) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = mission.template_id == Some(tpl.id);
                    let fill = if is_selected {
                        color_with_alpha(tokens.accent_primary, 30)
                    } else {
                        tokens.bg_surface_elevated
                    };
                    let stroke = if is_selected {
                        Stroke::new(1.5, tokens.accent_primary)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };

                    let card_scope = ui.scope_builder(
                        egui::UiBuilder::new().sense(Sense::click()),
                        |ui| {
                            Frame::new()
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(11, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&tpl.name)
                                                    .size(13.0)
                                                    .strong()
                                                    .color(tokens.text_primary),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let count_label =
                                                    format!("{} agents", tpl.steps.len());
                                                badge_pill(
                                                    ui,
                                                    &count_label,
                                                    if is_selected {
                                                        tokens.accent_primary
                                                    } else {
                                                        tokens.accent_sky
                                                    },
                                                );
                                            },
                                        );
                                    });
                                    ui.add_space(2.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&tpl.description)
                                                .size(11.0)
                                                .color(tokens.text_muted),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                });
                        },
                    );
                    let card_resp = card_scope.response;
                    card_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            format!("Select Template: {}", tpl.name),
                        )
                    });

                    if card_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if card_resp.clicked() && mission.template_id != Some(tpl.id) {
                        mission.template_id = Some(tpl.id);
                        mission.disabled_step_ids.clear();
                        actions.dirty = true;
                    }
                }
            });
            ui.add_space(4.0);
        }

        // Collapsible subagent customization toggle (collapsed by default)
        if let Some(tpl) = mission
            .template_id
            .and_then(|tid| templates_snapshot.iter().find(|t| t.id == tid))
        {
            let arrow = if state.customize_subagents_open {
                "^"
            } else {
                "v"
            };
            let muted_count = tpl
                .steps
                .iter()
                .filter(|s| mission.disabled_step_ids.contains(&s.id))
                .count();
            let toggle_text = if muted_count > 0 {
                format!("Customize subagents for this PR ({muted_count} muted) {arrow}")
            } else {
                format!("Customize subagents for this PR {arrow}")
            };

            if ui
                .add(
                    egui::Button::new(
                        RichText::new(toggle_text)
                            .size(11.5)
                            .color(tokens.text_secondary),
                    )
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE),
                )
                .clicked()
            {
                state.customize_subagents_open = !state.customize_subagents_open;
            }

            if state.customize_subagents_open {
                ui.add_space(4.0);
                Frame::new()
                    .fill(tokens.bg_input)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for step in &tpl.steps {
                            let is_muted = mission.disabled_step_ids.contains(&step.id);
                            let accent = parse_hex_color(&step.accent_hex)
                                .unwrap_or_else(|| stage_color(tokens, step.stage_kind));
                            ui.horizontal(|ui| {
                                badge_pill(
                                    ui,
                                    &step.badge_code,
                                    if is_muted { tokens.text_muted } else { accent },
                                );
                                ui.label(
                                    RichText::new(&step.name).size(12.5).strong().color(
                                        if is_muted {
                                            tokens.text_muted
                                        } else {
                                            tokens.text_primary
                                        },
                                    ),
                                );
                                ui.label(
                                    RichText::new(&step.role)
                                        .size(11.5)
                                        .color(tokens.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let label = if is_muted { "Off" } else { "On" };
                                        let col = if is_muted {
                                            tokens.text_muted
                                        } else {
                                            tokens.accent_mint
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(label)
                                                        .size(11.0)
                                                        .strong()
                                                        .color(col),
                                                )
                                                .fill(color_with_alpha(col, 24))
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    color_with_alpha(col, 110),
                                                ))
                                                .corner_radius(CornerRadius::same(12))
                                                .min_size(egui::vec2(48.0, 22.0)),
                                            )
                                            .clicked()
                                        {
                                            if is_muted {
                                                mission
                                                    .disabled_step_ids
                                                    .retain(|id| *id != step.id);
                                            } else {
                                                mission.disabled_step_ids.push(step.id);
                                            }
                                            actions.dirty = true;
                                        }
                                    },
                                );
                            });
                            ui.add_space(3.0);
                        }
                    });
            }
        }

        ui.add_space(10.0);

        // 2. Extra Focus Areas (Optional — Tap to Toggle)
        ui.label(
            RichText::new("2. Extra Focus Areas (Optional — Tap to Toggle)")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 6.0);
            for chip in chips_catalog {
                let active = mission.active_chip_ids.contains(&chip.id);
                if pill_chip(ui, tokens, &chip.label, active, tokens.accent_primary)
                    .on_hover_text(&chip.prompt_injection)
                    .clicked()
                {
                    if active {
                        mission.active_chip_ids.retain(|id| id != &chip.id);
                    } else {
                        mission.active_chip_ids.push(chip.id.clone());
                    }
                    actions.dirty = true;
                }
            }
        });

        ui.add_space(10.0);

        // 3. Anything specific for THIS PR? (Optional — Plain English)
        ui.label(
            RichText::new("3. Anything specific for THIS PR? (Optional — Plain English)")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(5.0);

        let mut remove_idx = None;
        for (idx, check) in mission.extra_checks.iter().enumerate() {
            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("•")
                                .size(13.0)
                                .strong()
                                .color(tokens.accent_amber),
                        );
                        ui.label(
                            RichText::new(check)
                                .size(12.5)
                                .color(tokens.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("×").size(12.0).color(tokens.text_muted),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE),
                                )
                                .on_hover_text("Remove check")
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    });
                });
            ui.add_space(3.0);
        }
        if let Some(idx) = remove_idx {
            mission.extra_checks.remove(idx);
            actions.dirty = true;
        }

        ui.horizontal(|ui| {
            let input_resp = ui.add(
                egui::TextEdit::singleline(&mut state.new_extra_check)
                    .hint_text("+ Type a specific check for this PR and press Enter...")
                    .desired_width((ui.available_width() - 80.0).max(200.0))
                    .margin(Margin::symmetric(10, 7)),
            );
            input_resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::TextInput,
                    ui.is_enabled(),
                    "Add Extra Check",
                )
            });

            let submitted_enter =
                input_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let clicked_add = ui
                .add(
                    egui::Button::new(RichText::new("Add").size(12.0).strong())
                        .min_size(egui::vec2(68.0, 30.0)),
                )
                .clicked();

            if submitted_enter || clicked_add {
                let text = state.new_extra_check.trim().to_string();
                if !text.is_empty() {
                    mission.extra_checks.push(text);
                    state.new_extra_check.clear();
                    actions.dirty = true;
                    if submitted_enter {
                        input_resp.request_focus();
                    }
                }
            }
        });

        ui.add_space(6.0);
        ui.label(
            RichText::new("Extra Notes (optional)")
                .size(11.5)
                .color(tokens.text_muted),
        );
        ui.add_space(2.0);
        if ui
            .add(
                egui::TextEdit::multiline(&mut mission.notes)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY)
                    .hint_text("Any extra context or background for the agent..."),
            )
            .changed()
        {
            actions.dirty = true;
        }

        ui.add_space(10.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("<- Back")
                            .size(12.5)
                            .color(tokens.text_secondary),
                    )
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(9))
                    .min_size(egui::vec2(100.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step2PrBranch);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Next: Generate Prompt ->")
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(tokens.accent_primary)
                        .corner_radius(CornerRadius::same(9))
                        .min_size(egui::vec2(210.0, 38.0)),
                    )
                    .clicked()
                {
                    actions.next_step = Some(WizardStep::Step4Copy);
                }
            });
        });
    });
}

fn render_step4_copy(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    m_idx: usize,
    output_tab: &mut OutputTab,
    compiled: Option<&CompiledMission>,
    actions: &mut WizardActions,
) {
    let repo_name = data.missions[m_idx]
        .repo_id
        .and_then(|rid| data.repos.iter().find(|r| r.id == rid))
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "No repo".to_string());
    let tpl_name = data.missions[m_idx]
        .template_id
        .and_then(|tid| data.templates.iter().find(|t| t.id == tid))
        .map(|t| t.name.clone())
        .unwrap_or_else(|| "No template".to_string());

    let mission = &mut data.missions[m_idx];

    section_card(ui, tokens, |ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new("Ready! Copy & Paste to Your Agent")
                .size(19.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.add_space(8.0);

        // Crisp summary strip of linked context pills
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            badge_pill(ui, &repo_name, tokens.accent_primary);
            if !mission.pr_ref.trim().is_empty() {
                badge_pill(ui, mission.pr_ref.trim(), tokens.accent_sky);
            }
            if !mission.branch.trim().is_empty() {
                let branch_pill = format!(
                    "{} -> {}",
                    mission.branch.trim(),
                    if mission.base_branch.trim().is_empty() {
                        "main"
                    } else {
                        mission.base_branch.trim()
                    }
                );
                badge_pill(ui, &branch_pill, tokens.accent_mint);
            }
            badge_pill(ui, &tpl_name, tokens.accent_amber);
        });

        ui.add_space(16.0);

        // How much freedom should the agent have? (Clean 3-pill selector)
        ui.label(
            RichText::new("How much freedom should the agent have?")
                .size(12.5)
                .strong()
                .color(tokens.text_secondary),
        );
        ui.add_space(6.0);

        ui.columns(3, |cols| {
            let options = [
                (
                    AutonomyLevel::Autonomous,
                    "Autonomous",
                    "Least rules — agent decides",
                    tokens.accent_mint,
                ),
                (
                    AutonomyLevel::Guided,
                    "Guided",
                    "Recommended — adaptable playbook",
                    tokens.accent_sky,
                ),
                (
                    AutonomyLevel::Strict,
                    "Strict",
                    "Follow every step closely",
                    tokens.accent_amber,
                ),
            ];
            for (idx, (level, title, sub, accent)) in options.into_iter().enumerate() {
                let ui = &mut cols[idx];
                let active = mission.autonomy == level;
                let fill = if active {
                    color_with_alpha(accent, 34)
                } else {
                    tokens.bg_surface_elevated
                };
                let stroke = if active {
                    Stroke::new(1.5, accent)
                } else {
                    Stroke::new(1.0, tokens.border_subtle)
                };
                let card_scope = ui.scope_builder(
                    egui::UiBuilder::new().sense(Sense::click()),
                    |ui| {
                        Frame::new()
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title).size(13.0).strong().color(if active {
                                            tokens.text_primary
                                        } else {
                                            tokens.text_secondary
                                        }),
                                    )
                                    .selectable(false),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(sub).size(11.0).color(tokens.text_muted),
                                    )
                                    .selectable(false),
                                );
                            });
                    },
                );
                let resp = card_scope.response;
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        ui.is_enabled(),
                        title,
                    )
                });
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && mission.autonomy != level {
                    mission.autonomy = level;
                    actions.dirty = true;
                }
            }
        });

        ui.add_space(14.0);

        // Prompt Mode toggle (segmented switch)
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        let modes = [
                            (OutputTab::OneLiner, "Short Copy-Paste (Recommended)"),
                            (OutputTab::Mcp, "Via MCP"),
                            (OutputTab::FullPrompt, "Full Prompt"),
                            (OutputTab::MissionMarkdown, "Full .md File"),
                        ];
                        for (tab, label) in modes {
                            let active = *output_tab == tab;
                            let fill = if active {
                                tokens.bg_surface_elevated
                            } else {
                                Color32::TRANSPARENT
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(label).size(11.5).color(if active {
                                            tokens.text_primary
                                        } else {
                                            tokens.text_muted
                                        }),
                                    )
                                    .fill(fill)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                *output_tab = tab;
                            }
                        }
                    });
                });

            if let Some(c) = compiled {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} words · ~{} tok full",
                            c.approx_words_one_liner, c.approx_tokens_full
                        ))
                        .size(11.0)
                        .color(tokens.text_muted),
                    );
                });
            }
        });

        ui.add_space(10.0);

        // Clean Read-Only Monospace Preview Box (~210px tall)
        if let Some(c) = compiled {
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ScrollArea::vertical()
                        .id_salt("wizard_step4_preview_scroll")
                        .max_height(205.0)
                        .min_scrolled_height(155.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut preview_str: &str = match output_tab {
                                OutputTab::OneLiner => &c.one_liner,
                                OutputTab::Mcp => &c.mcp_prompt,
                                OutputTab::FullPrompt => &c.full_prompt,
                                OutputTab::MissionMarkdown => &c.mission_md,
                            };
                            ui.add(
                                egui::TextEdit::multiline(&mut preview_str)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .frame(Frame::NONE),
                            );
                        });
                });

            ui.add_space(14.0);

            // BIG Primary Electric Violet CTA Button (42px tall!)
            let cta_label = format!("Copy Prompt for My Agent  ({})", shortcut_label("Enter"));
            let cta_resp = ui.add(
                egui::Button::new(
                    RichText::new(cta_label)
                        .size(14.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(tokens.accent_primary)
                .stroke(Stroke::new(1.0, tokens.accent_primary_hover))
                .corner_radius(CornerRadius::same(10))
                .min_size(egui::vec2(ui.available_width(), 42.0)),
            );
            if cta_resp.clicked() {
                actions.copy_prompt_and_write = Some(cta_resp.rect.center());
            }

            ui.add_space(8.0);

            // Secondary subtle row right below
            let displayed_path = mission
                .last_mission_file
                .as_deref()
                .unwrap_or(&c.mission_file_path);
            let file_name = displayed_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("mission.md");

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                let full_resp = ui.add(
                    egui::Button::new(
                        RichText::new("Copy Full Self-Contained Prompt")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    )
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(7)),
                );
                if full_resp.clicked() {
                    actions.copy_full_prompt = Some(full_resp.rect.center());
                }

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Copy .md File Path")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        )
                        .fill(tokens.bg_surface_elevated)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    actions.copy_file_path = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(file_name)
                                .size(11.0)
                                .monospace()
                                .color(tokens.text_muted),
                        )
                        .truncate(),
                    )
                    .on_hover_text(displayed_path.display().to_string());
                });
            });
        }
    });

    // Agent Reports card (shown when an agent has submitted reports via MCP)
    if !data.missions[m_idx].reports.is_empty() {
        ui.add_space(12.0);
        render_agent_reports_card(ui, tokens, &data.missions[m_idx].reports);
    }

    ui.add_space(12.0);

    // Bottom Completion Card
    let is_done = data.missions[m_idx].status == MissionStatus::Done;
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("<- Back to Edit")
                            .size(12.5)
                            .color(tokens.text_secondary),
                    )
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(9))
                    .min_size(egui::vec2(130.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step3Checks);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if is_done
                    && ui
                        .add(
                            egui::Button::new(
                                RichText::new("+ Start Next PR")
                                    .size(12.5)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(tokens.accent_primary)
                            .corner_radius(CornerRadius::same(9))
                            .min_size(egui::vec2(140.0, 36.0)),
                        )
                        .clicked()
                {
                    actions.start_next_pr = true;
                }

                let done_label = if is_done {
                    "Reopen PR".to_string()
                } else {
                    format!("Mark PR Done  ({})", shortcut_label("D"))
                };
                let done_fill = if is_done {
                    tokens.bg_surface_elevated
                } else {
                    color_with_alpha(tokens.accent_mint, 38)
                };
                let done_stroke = if is_done {
                    Stroke::new(1.0, tokens.border_subtle)
                } else {
                    Stroke::new(1.3, tokens.accent_mint)
                };
                let done_text_col = if is_done {
                    tokens.text_primary
                } else {
                    tokens.accent_mint
                };
                let done_resp = ui.add(
                    egui::Button::new(
                        RichText::new(done_label)
                            .size(13.0)
                            .strong()
                            .color(done_text_col),
                    )
                    .fill(done_fill)
                    .stroke(done_stroke)
                    .corner_radius(CornerRadius::same(9))
                    .min_size(egui::vec2(180.0, 36.0)),
                );
                if done_resp.clicked() {
                    actions.toggle_done = Some(done_resp.rect.center());
                }
            });
        });
    });
}

fn render_agent_reports_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    reports: &[crate::model::AgentReport],
) {
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Agent Reports")
                    .size(15.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            badge_pill(
                ui,
                &format!("{} REPORT(S)", reports.len()),
                tokens.accent_sky,
            );
        });
        ui.add_space(10.0);

        for (idx, report) in reports.iter().rev().enumerate() {
            if idx > 0 {
                ui.add_space(8.0);
            }
            let verdict_color = match report.verdict {
                ReportVerdict::Approve => tokens.accent_mint,
                ReportVerdict::RequestChanges => tokens.accent_amber,
                ReportVerdict::Blocked => tokens.accent_coral,
                ReportVerdict::Comment => tokens.accent_sky,
            };
            let agent_name = if report.agent.trim().is_empty() {
                "Agent"
            } else {
                report.agent.trim()
            };
            let ts = report
                .created_at
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string();

            Frame::new()
                .fill(tokens.bg_surface_elevated)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        badge_pill(ui, report.verdict.label(), verdict_color);
                        ui.label(
                            RichText::new(agent_name)
                                .size(12.5)
                                .strong()
                                .color(tokens.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(&ts)
                                    .size(11.0)
                                    .monospace()
                                    .color(tokens.text_muted),
                            );
                        });
                    });

                    if !report.summary.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(report.summary.trim())
                                    .size(12.5)
                                    .color(tokens.text_primary),
                            )
                            .wrap(),
                        );
                    }

                    if !report.findings.is_empty() {
                        ui.add_space(8.0);
                        for finding in &report.findings {
                            let sev_color = match finding.severity {
                                FindingSeverity::Blocker => tokens.accent_coral,
                                FindingSeverity::Major => tokens.accent_amber,
                                FindingSeverity::Minor => tokens.accent_sky,
                                FindingSeverity::Nit | FindingSeverity::Info => tokens.text_muted,
                            };
                            Frame::new()
                                .fill(tokens.bg_input)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        badge_pill(ui, finding.severity.label(), sev_color);
                                        ui.label(
                                            RichText::new(&finding.title)
                                                .size(12.0)
                                                .strong()
                                                .color(tokens.text_primary),
                                        );
                                        if let Some(file) = &finding.file
                                            && !file.trim().is_empty()
                                        {
                                            let loc = match finding.line {
                                                Some(line) => format!("{}:{line}", file.trim()),
                                                None => file.trim().to_string(),
                                            };
                                            ui.label(
                                                RichText::new(loc)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(tokens.text_muted),
                                            );
                                        }
                                    });
                                    if !finding.details.trim().is_empty() {
                                        ui.add_space(3.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(finding.details.trim())
                                                    .size(11.5)
                                                    .color(tokens.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                            ui.add_space(4.0);
                        }
                    }
                });
        }
    });
}

fn repo_verification_summary(repo: &RepoProfile) -> String {
    let notes = repo.verification_notes.trim();
    if !notes.is_empty() {
        return notes.to_string();
    }
    let mut legacy = Vec::new();
    if !repo.commands.test.trim().is_empty() {
        legacy.push(repo.commands.test.trim());
    }
    if !repo.commands.lint.trim().is_empty() {
        legacy.push(repo.commands.lint.trim());
    }
    if !legacy.is_empty() {
        return legacy.join(" · ");
    }
    "Agent auto-detects tests & checks from repo".to_string()
}

fn slugify_simple(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "repo".to_string()
    } else {
        out
    }
}
