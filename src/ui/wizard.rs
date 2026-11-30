use egui::{
    Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use uuid::Uuid;

use crate::compiler::CompiledMission;
use crate::model::{
    AutonomyLevel, FindingSeverity, FocusChip, MissionStatus, OutputTab, RepoProfile,
    ReportVerdict, format_model_effort_summary,
};
use crate::storage::AppData;

use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, anim_bool, anim_color, anim_rect, animated_disclosure,
    entrance_progress, paint_pulsing_status_dot, transition_progress, with_slide_fade,
};
use super::rich_editor::{
    RichEditorConfig, is_multiline_or_block_markdown, render_rich_markdown, rich_text_editor,
    starts_with_structured_block,
};
use super::theme::{ThemeTokens, blend_color, color_with_alpha, parse_hex_color};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, calm_status_label,
    claim_focus_slot, claim_form_entry_focus, consume_escape_in_workspace, enhance_standard_focus,
    handle_horizontal_group_arrows, interactive_card, interactive_card_labelled_by, pill_chip,
    request_focus_slot, restore_focus_id, right_aligned_horizontal, section_card, shortcut_label,
    stage_color, status_color,
};

const FOCUS_SLOT_ADD_REPO_TOGGLE: &str = "wizard_add_repo_toggle";
const FOCUS_SLOT_ADD_REPO_NAME: &str = "wizard_add_repo_name";
const FOCUS_SLOT_SUBAGENTS_TOGGLE: &str = "wizard_subagents_toggle";
const FOCUS_SLOT_SUBAGENTS_FIRST: &str = "wizard_subagents_first";

fn step_note_btn_id(step_id: Uuid) -> egui::Id {
    egui::Id::unique(("wizard_step_note_btn", step_id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WizardStep {
    #[default]
    Step1Repo,
    Step2Checks,
    Step3Copy,
}

impl WizardStep {
    pub fn all() -> &'static [Self] {
        &[Self::Step1Repo, Self::Step2Checks, Self::Step3Copy]
    }

    pub fn number(self) -> usize {
        match self {
            Self::Step1Repo => 1,
            Self::Step2Checks => 2,
            Self::Step3Copy => 3,
        }
    }

    pub fn short_title(self) -> &'static str {
        match self {
            Self::Step1Repo => "1. Repo",
            Self::Step2Checks => "2. What to Check",
            Self::Step3Copy => "3. Copy & Send",
        }
    }
}

#[derive(Default)]
pub struct WizardState {
    pub add_repo_open: bool,
    pub new_repo_name: String,
    pub new_repo_guidance: String,
    pub new_extra_check: String,
    pub customize_subagents_open: bool,
    pub expanded_step_note: Option<(Uuid, Uuid)>,
    last_rendered_step: Option<WizardStep>,
    last_rendered_mission: Option<Uuid>,
    step_slide_dir: f32,
    extra_check_add_gen: u64,
    last_added_check_idx: Option<usize>,
}

pub struct WizardActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub next_step: Option<WizardStep>,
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
                        "Start a new PR review in 3 quick steps and copy a tailored prompt for your AI coding agent.",
                    )
                    .size(13.0)
                    .color(tokens.text_secondary),
                );
                ui.add_space(16.0);
                let start_resp = ui.add(
                    StyledButton::new(tokens, "+ New PR Review", ButtonTone::Primary)
                        .font_size(13.5)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(190.0, 38.0)),
                );
                claim_form_entry_focus(ui, &start_resp);
                if start_resp.clicked() {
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

    let active_pr_title = data.missions[m_idx].display_label(&data.templates, "New PR Review");
    let active_pr_repo = data.missions[m_idx]
        .repo_id
        .and_then(|rid| data.repos.iter().find(|r| r.id == rid))
        .map(|r| r.name.clone());
    let active_pr_status = data.missions[m_idx].status;

    // 3-step clickable stepper bar + active PR indicator on the right
    render_stepper_bar(
        ui,
        tokens,
        step,
        &active_pr_title,
        active_pr_repo.as_deref(),
        active_pr_status,
        &mut actions,
    );
    ui.add_space(14.0);

    let prev_step = state.last_rendered_step;
    let prev_mission = state.last_rendered_mission;
    let step_changed = prev_step != Some(step);
    let mission_changed = prev_mission.is_some() && prev_mission != Some(mission_id);
    if mission_changed {
        state.step_slide_dir = 0.0;
        state.expanded_step_note = None;
    } else if let Some(prev) = prev_step
        && prev != step
    {
        state.step_slide_dir = if step.number() >= prev.number() {
            1.0
        } else {
            -1.0
        };
    }
    state.last_rendered_step = Some(step);
    state.last_rendered_mission = Some(mission_id);

    let step_key = (mission_id.as_u128() as u64)
        .rotate_left(7)
        ^ (step.number() as u64);
    let step_t = transition_progress(
        ui.ctx(),
        egui::Id::unique("wizard_step_content_transition"),
        step_key,
        DURATION_MEDIUM,
    );
    let slide_offset = if state.step_slide_dir.abs() < 0.01 {
        egui::vec2(0.0, 10.0)
    } else {
        egui::vec2(26.0 * state.step_slide_dir, 0.0)
    };

    let mut scroll = ScrollArea::vertical()
        .id_salt("wizard_center_scroll")
        .auto_shrink([false, false]);
    if step_changed {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll.show(ui, |ui| {
        with_slide_fade(ui, step_t, slide_offset, |ui| match step {
            WizardStep::Step1Repo => {
                render_step1_repo(ui, tokens, data, m_idx, state, &mut actions);
            }
            WizardStep::Step2Checks => {
                render_step2_checks(ui, tokens, data, m_idx, chips_catalog, state, &mut actions);
            }
            WizardStep::Step3Copy => {
                render_step3_copy(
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
    });

    actions
}

fn render_stepper_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    current: WizardStep,
    pr_title: &str,
    repo_name: Option<&str>,
    status: MissionStatus,
    actions: &mut WizardActions,
) {
    let steps = WizardStep::all();
    let current_num = current.number();
    let s_color = status_color(tokens, status);
    let is_live = matches!(status, MissionStatus::Dispatched | MissionStatus::Reviewing);

    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let mut stepper_items = Vec::with_capacity(steps.len());
                for (idx, s) in steps.iter().enumerate() {
                    let s_num = s.number();
                    let is_current = *s == current;
                    let is_completed = s_num < current_num;

                    let (step_accent, idle_fill, idle_border, text_col, dot_col) = if is_current {
                        (
                            tokens.accent_primary,
                            color_with_alpha(tokens.accent_primary, 36),
                            tokens.accent_primary,
                            tokens.text_primary,
                            tokens.accent_primary,
                        )
                    } else if is_completed {
                        (
                            tokens.accent_mint,
                            color_with_alpha(tokens.accent_mint, 20),
                            color_with_alpha(tokens.accent_mint, 130),
                            tokens.text_primary,
                            tokens.accent_mint,
                        )
                    } else {
                        (
                            tokens.accent_primary,
                            tokens.bg_surface_elevated,
                            tokens.border_subtle,
                            tokens.text_muted,
                            tokens.text_muted,
                        )
                    };

                    let dot_col_anim = anim_color(
                        ui.ctx(),
                        egui::Id::unique(("stepper_dot_col", idx)),
                        dot_col,
                        DURATION_FAST,
                    );
                    let resp = interactive_card_labelled_by(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(step_accent)
                            .selected(is_current)
                            .corner_radius(16)
                            .inner_margin(Margin::symmetric(11, 6))
                            .fill_width(false)
                            .idle_fill(idle_fill)
                            .idle_border(idle_border)
                            .selected_stroke_width(1.4),
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (dot_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(7.0, 7.0),
                                    Sense::hover(),
                                );
                                paint_pulsing_status_dot(
                                    ui,
                                    dot_rect.center(),
                                    3.3,
                                    dot_col_anim,
                                    is_current,
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(s.short_title())
                                            .size(12.0)
                                            .strong()
                                            .color(text_col),
                                    )
                                    .selectable(false),
                                )
                                .id
                            })
                            .inner
                        },
                    )
                    .on_hover_text(format!(
                        "Step {}: {} ({})",
                        s.number(),
                        s.short_title(),
                        shortcut_label(&s.number().to_string())
                    ));

                    stepper_items.push((resp.id, resp.enabled()));

                    if resp.clicked() {
                        actions.next_step = Some(*s);
                    }

                    if idx + 1 < steps.len() {
                        let fill_t = anim_bool(
                            ui.ctx(),
                            egui::Id::unique(("stepper_connector_fill", idx)),
                            is_completed,
                            DURATION_MEDIUM,
                        );
                        let avail = ((ui.available_width()
                            - (steps.len() - 1 - idx) as f32 * 135.0)
                            / (steps.len() - 1 - idx) as f32)
                            .clamp(10.0, 24.0);
                        let (line_rect, _) =
                            ui.allocate_exact_size(egui::vec2(avail, 16.0), Sense::hover());
                        let y = line_rect.center().y;
                        let painter = ui.painter();
                        painter.line_segment(
                            [Pos2::new(line_rect.left(), y), Pos2::new(line_rect.right(), y)],
                            Stroke::new(1.5, tokens.border_subtle),
                        );
                        if fill_t > 0.01 {
                            let fill_end_x = line_rect.left() + line_rect.width() * fill_t;
                            painter.line_segment(
                                [Pos2::new(line_rect.left(), y), Pos2::new(fill_end_x, y)],
                                Stroke::new(2.0, color_with_alpha(tokens.accent_mint, 175)),
                            );
                            if fill_t < 0.99 {
                                painter.circle_filled(
                                    Pos2::new(fill_end_x, y),
                                    2.5,
                                    tokens.accent_mint,
                                );
                            }
                        }
                    }
                }
                handle_horizontal_group_arrows(ui, &stepper_items);

                // Compact right-aligned active PR pill on the same row (adds zero vertical height)
                let rem_w = ui.available_width();
                if rem_w >= 88.0 {
                    let tooltip = format!(
                        "Active PR: {pr_title} · {} · {}",
                        repo_name.unwrap_or("No repo"),
                        calm_status_label(status)
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let pill_resp = Frame::new()
                            .fill(blend_color(
                                tokens.bg_surface_elevated,
                                tokens.accent_primary,
                                if tokens.is_dark { 0.16 } else { 0.10 },
                            ))
                            .stroke(Stroke::new(
                                1.0,
                                color_with_alpha(
                                    tokens.accent_primary,
                                    if tokens.is_dark { 130 } else { 110 },
                                ),
                            ))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(9, 4))
                            .show(ui, |ui| {
                                let max_text_w = (rem_w - 38.0).clamp(48.0, 230.0);
                                ui.set_max_width(max_text_w + 18.0);
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(7.0, 12.0),
                                            Sense::hover(),
                                        );
                                        paint_pulsing_status_dot(
                                            ui,
                                            dot_rect.center(),
                                            3.2,
                                            s_color,
                                            is_live,
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(pr_title)
                                                    .size(11.5)
                                                    .family(super::theme::semibold_family())
                                                    .color(tokens.text_primary),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                            });
                        pill_resp.response.on_hover_text(tooltip);
                    });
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
            RichText::new(
                "Click a repo to jump straight to checks, or add a new one in seconds.",
            )
            .size(13.0)
            .color(tokens.text_secondary),
        );
        ui.add_space(16.0);

        let selected_repo_id = data.missions[m_idx].repo_id;
        let repos_snapshot = data.repos.clone();

        // 2-column grid of clickable Repo Cards
        for (pair_idx, pair) in repos_snapshot.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (col_idx, repo) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = selected_repo_id == Some(repo.id);
                    let card_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .selected(is_selected)
                            .corner_radius(10)
                            .inner_margin(Margin::same(12))
                            .selected_stroke_width(1.6),
                        &format!("Select Repo: {}", repo.name),
                        |ui| {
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
                                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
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
                        },
                    );
                    if pair_idx == 0 && col_idx == 0 {
                        claim_form_entry_focus(ui, &card_resp);
                    }
                    if card_resp.clicked() {
                        let mission = &mut data.missions[m_idx];
                        let repo_changed = mission.repo_id != Some(repo.id);
                        mission.repo_id = Some(repo.id);
                        if mission.template_id.is_none()
                            || (repo_changed && repo.default_template_id.is_some())
                        {
                            mission.template_id = repo
                                .default_template_id
                                .or_else(|| data.templates.first().map(|t| t.id));
                            state.expanded_step_note = None;
                        }
                        actions.dirty = true;
                        actions.next_step = Some(WizardStep::Step2Checks);
                    }
                }
            });
            ui.add_space(8.0);
        }

        ui.add_space(6.0);

        if state.add_repo_open && consume_escape_in_workspace(ui) {
            state.add_repo_open = false;
            request_focus_slot(ui.ctx(), FOCUS_SLOT_ADD_REPO_TOGGLE);
        }

        // + Add a New Repo inline expandable card
        let toggle_label = if state.add_repo_open {
            "- Hide Add Repo Form"
        } else {
            "+ Add a New Repo"
        };
        let add_repo_t = anim_bool(
            ui.ctx(),
            egui::Id::unique("wizard_add_repo_border"),
            state.add_repo_open,
            DURATION_MEDIUM,
        );
        Frame::new()
            .fill(tokens.bg_surface_elevated)
            .stroke(Stroke::new(
                1.0 + 0.35 * add_repo_t,
                blend_color(tokens.border_subtle, tokens.accent_mint, add_repo_t),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let toggle_resp = ui.add(
                    StyledButton::new(
                        tokens,
                        toggle_label,
                        ButtonTone::SoftAccent(tokens.accent_mint),
                    )
                    .font_size(12.5)
                    .strong()
                    .selected(state.add_repo_open)
                    .corner_radius(8),
                );
                if repos_snapshot.is_empty() {
                    claim_form_entry_focus(ui, &toggle_resp);
                }
                claim_focus_slot(ui, &toggle_resp, FOCUS_SLOT_ADD_REPO_TOGGLE);
                if toggle_resp.clicked() {
                    state.add_repo_open = !state.add_repo_open;
                    if state.add_repo_open {
                        request_focus_slot(ui.ctx(), FOCUS_SLOT_ADD_REPO_NAME);
                    }
                }

                animated_disclosure(ui, "wizard_add_repo_disclosure", state.add_repo_open, |ui| {
                    ui.add_space(10.0);
                    let name_lbl = ui.label(
                        RichText::new("1. Repo Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    let name_resp = ui
                        .add(
                            egui::TextEdit::singleline(&mut state.new_repo_name)
                                .hint_text("e.g. my-api")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .labelled_by(name_lbl.id);
                    enhance_standard_focus(ui, &name_resp, 6, tokens);
                    claim_focus_slot(ui, &name_resp, FOCUS_SLOT_ADD_REPO_NAME);

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "2. What should the agent know or verify? (optional, plain English)",
                        )
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                    );
                    ui.add_space(4.0);
                    rich_text_editor(
                        ui,
                        tokens,
                        "wizard_new_repo_guidance",
                        &mut state.new_repo_guidance,
                        RichEditorConfig::new(
                            "e.g. Run tests, check types, watch auth/ migrations...",
                            4,
                        )
                        .with_accessible_label("New Repo Verification Guidance"),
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
                                } else if is_multiline_or_block_markdown(trimmed) {
                                    state.new_repo_guidance = format!("{trimmed}\n- {phrase}");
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
                                StyledButton::new(
                                    tokens,
                                    "Save Repo & Continue ->",
                                    ButtonTone::SolidAccent(tokens.accent_mint),
                                )
                                .font_size(12.5)
                                .strong()
                                .corner_radius(8)
                                .min_size(egui::vec2(190.0, 34.0)),
                            )
                            .on_disabled_hover_text("Enter a repo name to save and continue")
                            .clicked()
                        {
                            let id = Uuid::new_v4();
                            let name = state.new_repo_name.trim().to_string();
                            let slug = slugify_simple(&name);
                            let default_tpl = data.templates.first().map(|t| t.id);
                            data.repos.push(RepoProfile {
                                id,
                                name: name.clone(),
                                slug,
                                local_path: None,
                                default_base_branch: String::new(),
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
                            state.new_repo_guidance.clear();
                            state.add_repo_open = false;
                            actions.dirty = true;
                            actions.toast =
                                Some((format!("Saved repo '{name}'"), tokens.accent_mint));
                            actions.next_step = Some(WizardStep::Step2Checks);
                        }
                    });
                });
            });

        ui.add_space(16.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: What to Check ->", ButtonTone::Primary)
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(200.0, 38.0)),
                    )
                    .clicked()
                {
                    let mission = &mut data.missions[m_idx];
                    if mission.template_id.is_none() {
                        mission.template_id = data.templates.first().map(|t| t.id);
                        actions.dirty = true;
                    }
                    actions.next_step = Some(WizardStep::Step2Checks);
                }
            });
        });
    });
}

fn render_step2_checks(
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
                "Pick a review template, tap any extra focus areas, and add specific checks. Your agent auto-detects the branch, diff, and PR from your workspace.",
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

        for (pair_idx, pair) in templates_snapshot.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (col_idx, tpl) in pair.iter().enumerate() {
                    let ui = &mut cols[col_idx];
                    let is_selected = mission.template_id == Some(tpl.id);
                    let has_custom = mission.has_template_customization_for(tpl);
                    let card_resp = interactive_card(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .selected(is_selected)
                            .corner_radius(10)
                            .inner_margin(Margin::symmetric(11, 8)),
                        &format!("Select Template: {}", tpl.name),
                        |ui| {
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
                                        let count_label = format!("{} agents", tpl.steps.len());
                                        badge_pill(
                                            ui,
                                            &count_label,
                                            if is_selected {
                                                tokens.accent_primary
                                            } else {
                                                tokens.accent_sky
                                            },
                                        );
                                        if has_custom {
                                            badge_pill(ui, "Custom", tokens.accent_mint);
                                        }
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
                        },
                    );
                    if pair_idx == 0 && col_idx == 0 {
                        claim_form_entry_focus(ui, &card_resp);
                    }
                    if card_resp.clicked() && mission.template_id != Some(tpl.id) {
                        mission.template_id = Some(tpl.id);
                        state.expanded_step_note = None;
                        actions.dirty = true;
                    }
                }
            });
            ui.add_space(4.0);
        }

        // Collapsible per-PR subagent customization for the selected squad
        if let Some(tpl) = mission
            .template_id
            .and_then(|tid| templates_snapshot.iter().find(|t| t.id == tid))
        {
            if state.customize_subagents_open && consume_escape_in_workspace(ui) {
                if let Some((_, exp_step_id)) = state.expanded_step_note.take() {
                    restore_focus_id(ui.ctx(), step_note_btn_id(exp_step_id));
                } else {
                    state.customize_subagents_open = false;
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_SUBAGENTS_TOGGLE);
                }
            }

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
            let step_custom_count = mission.customized_step_count(tpl);
            let toggle_text = match (muted_count, step_custom_count) {
                (0, 0) => format!("Customize subagents for this PR {arrow}"),
                (m, 0) => format!("Customize subagents for this PR ({m} muted) {arrow}"),
                (0, c) => format!("Customize subagents for this PR ({c} customized) {arrow}"),
                (m, c) => {
                    format!("Customize subagents for this PR ({m} muted, {c} customized) {arrow}")
                }
            };

            let sub_toggle_resp = ui.add(
                StyledButton::new(tokens, toggle_text, ButtonTone::Ghost)
                    .font_size(11.5)
                    .selected(state.customize_subagents_open)
                    .corner_radius(6)
                    .padding(egui::vec2(8.0, 4.0)),
            );
            claim_focus_slot(ui, &sub_toggle_resp, FOCUS_SLOT_SUBAGENTS_TOGGLE);
            if sub_toggle_resp.clicked() {
                state.customize_subagents_open = !state.customize_subagents_open;
                if state.customize_subagents_open {
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_SUBAGENTS_FIRST);
                } else {
                    state.expanded_step_note = None;
                }
            }

            animated_disclosure(
                ui,
                "wizard_subagents_disclosure",
                state.customize_subagents_open,
                |ui| {
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(tokens.bg_input)
                        .stroke(Stroke::new(1.0, tokens.border_subtle))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(
                                RichText::new(
                                    "Customize individual agents for this PR only — shared squad templates stay untouched.",
                                )
                                .size(11.0)
                                .color(tokens.text_muted),
                            );
                            ui.add_space(6.0);
                            for (step_idx, step) in tpl.steps.iter().enumerate() {
                                let is_muted = mission.disabled_step_ids.contains(&step.id);
                                let has_step_custom =
                                    mission.has_step_customization(tpl.id, step);
                                let is_note_open =
                                    state.expanded_step_note == Some((tpl.id, step.id));
                                let eff_summary = format_model_effort_summary(
                                    mission.effective_step_model_name(tpl.id, step),
                                    mission.effective_step_effort(tpl.id, step),
                                );
                                let muted_t = anim_bool(
                                    ui.ctx(),
                                    egui::Id::unique(("subagent_muted_t", step.id)),
                                    is_muted,
                                    DURATION_FAST,
                                );
                                let accent = parse_hex_color(&step.accent_hex)
                                    .unwrap_or_else(|| stage_color(tokens, step.stage_kind));
                                let badge_col = blend_color(accent, tokens.text_muted, muted_t);
                                let name_col =
                                    blend_color(tokens.text_primary, tokens.text_muted, muted_t);
                                ui.horizontal(|ui| {
                                    badge_pill(ui, &step.badge_code, badge_col);
                                    ui.label(
                                        RichText::new(&step.name)
                                            .size(12.5)
                                            .strong()
                                            .color(name_col),
                                    );
                                    ui.label(
                                        RichText::new(&step.role)
                                            .size(11.5)
                                            .color(tokens.text_muted),
                                    );
                                    if let Some(summary) = &eff_summary {
                                        ui.label(
                                            RichText::new(format!("· {summary}"))
                                                .size(11.0)
                                                .color(tokens.accent_sky),
                                        );
                                    }
                                    if has_step_custom {
                                        badge_pill(ui, "Custom", tokens.accent_mint);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let label = if is_muted { "Off" } else { "On" };
                                            let col = blend_color(
                                                tokens.accent_mint,
                                                tokens.text_muted,
                                                muted_t,
                                            );
                                            let toggle_btn = ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        label,
                                                        ButtonTone::SoftAccent(col),
                                                    )
                                                    .font_size(11.0)
                                                    .strong()
                                                    .selected(!is_muted)
                                                    .corner_radius(12)
                                                    .min_size(egui::vec2(48.0, 22.0))
                                                    .padding(egui::vec2(8.0, 3.0)),
                                                )
                                                .on_hover_text(format!(
                                                    "{} {} for this PR",
                                                    if is_muted { "Enable" } else { "Mute" },
                                                    step.name
                                                ));
                                            if step_idx == 0 {
                                                claim_focus_slot(
                                                    ui,
                                                    &toggle_btn,
                                                    FOCUS_SLOT_SUBAGENTS_FIRST,
                                                );
                                            }
                                            if toggle_btn.clicked() {
                                                if is_muted {
                                                    mission
                                                        .disabled_step_ids
                                                        .retain(|id| *id != step.id);
                                                } else {
                                                    mission.disabled_step_ids.push(step.id);
                                                }
                                                actions.dirty = true;
                                            }

                                            let note_btn_text = if is_note_open {
                                                "Done"
                                            } else if has_step_custom {
                                                "Edit"
                                            } else {
                                                "Customize"
                                            };
                                            let note_tone = if has_step_custom || is_note_open {
                                                ButtonTone::SoftAccent(tokens.accent_mint)
                                            } else {
                                                ButtonTone::Ghost
                                            };
                                            if ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        note_btn_text,
                                                        note_tone,
                                                    )
                                                    .id(step_note_btn_id(step.id))
                                                    .font_size(11.0)
                                                    .selected(is_note_open)
                                                    .corner_radius(10)
                                                    .padding(egui::vec2(8.0, 3.0))
                                                    .accessible_label(format!(
                                                        "Customize {} for this PR",
                                                        step.name
                                                    )),
                                                )
                                                .on_hover_text(format!(
                                                    "Customize {}'s model, effort, and PR-specific instructions for this PR only",
                                                    step.name
                                                ))
                                                .clicked()
                                            {
                                                if is_note_open {
                                                    state.expanded_step_note = None;
                                                } else {
                                                    state.expanded_step_note =
                                                        Some((tpl.id, step.id));
                                                }
                                            }
                                        },
                                    );
                                });

                                animated_disclosure(
                                    ui,
                                    (
                                        "wizard_step_note_disclosure",
                                        mission.id,
                                        tpl.id,
                                        step.id,
                                    ),
                                    is_note_open,
                                    |ui| {
                                        ui.add_space(4.0);
                                        Frame::new()
                                            .fill(tokens.bg_surface_elevated)
                                            .stroke(Stroke::new(1.0, tokens.border_subtle))
                                            .corner_radius(CornerRadius::same(7))
                                            .inner_margin(Margin::symmetric(9, 7))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                if !step.objective.trim().is_empty() {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "Generic description: {}",
                                                                step.objective.trim()
                                                            ))
                                                            .size(11.0)
                                                            .color(tokens.text_muted),
                                                        )
                                                        .wrap(),
                                                    );
                                                    ui.add_space(4.0);
                                                }

                                                // Compact PR-specific Model & Effort copy for this subagent
                                                let mut model_buf = mission
                                                    .template_customizations
                                                    .get(&tpl.id)
                                                    .and_then(|c| {
                                                        c.step_model_names.get(&step.id).cloned()
                                                    })
                                                    .unwrap_or_else(|| step.model_name.clone());
                                                let mut effort_buf = mission
                                                    .template_customizations
                                                    .get(&tpl.id)
                                                    .and_then(|c| {
                                                        c.step_efforts.get(&step.id).cloned()
                                                    })
                                                    .unwrap_or_else(|| step.effort.clone());

                                                ui.columns(2, |cols| {
                                                    cols[0].horizontal(|ui| {
                                                        let model_lbl = ui.label(
                                                            RichText::new("Model:")
                                                                .size(11.0)
                                                                .strong()
                                                                .color(tokens.text_secondary),
                                                        );
                                                        let model_resp = ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    &mut model_buf,
                                                                )
                                                                .hint_text(
                                                                    "Plain English (blank = default)",
                                                                )
                                                                .desired_width(
                                                                    ui.available_width().max(80.0),
                                                                )
                                                                .margin(Margin::symmetric(6, 3)),
                                                            )
                                                            .labelled_by(model_lbl.id);
                                                        enhance_standard_focus(
                                                            ui,
                                                            &model_resp,
                                                            6,
                                                            tokens,
                                                        );
                                                        if model_resp.changed() {
                                                            mission.set_step_custom_model_name(
                                                                tpl.id, step, model_buf,
                                                            );
                                                            actions.dirty = true;
                                                        }
                                                    });

                                                    cols[1].horizontal(|ui| {
                                                        let effort_lbl = ui.label(
                                                            RichText::new("Effort:")
                                                                .size(11.0)
                                                                .strong()
                                                                .color(tokens.text_secondary),
                                                        );
                                                        let effort_resp = ui
                                                            .add(
                                                                egui::TextEdit::singleline(
                                                                    &mut effort_buf,
                                                                )
                                                                .hint_text(
                                                                    "e.g. high, medium, low",
                                                                )
                                                                .desired_width(
                                                                    ui.available_width().max(80.0),
                                                                )
                                                                .margin(Margin::symmetric(6, 3)),
                                                            )
                                                            .labelled_by(effort_lbl.id);
                                                        enhance_standard_focus(
                                                            ui,
                                                            &effort_resp,
                                                            6,
                                                            tokens,
                                                        );
                                                        if effort_resp.changed() {
                                                            mission.set_step_custom_effort(
                                                                tpl.id, step, effort_buf,
                                                            );
                                                            actions.dirty = true;
                                                        }
                                                    });
                                                });
                                                ui.add_space(3.0);

                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(
                                                            "PR-specific instructions (added right after the generic description):",
                                                        )
                                                        .size(11.0)
                                                        .strong()
                                                        .color(tokens.text_secondary),
                                                    );
                                                    if has_step_custom {
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if ui
                                                                    .add(
                                                                        StyledButton::new(
                                                                            tokens,
                                                                            "Reset to generic",
                                                                            ButtonTone::Ghost,
                                                                        )
                                                                        .font_size(10.5)
                                                                        .text_color(
                                                                            tokens.text_muted,
                                                                        )
                                                                        .selected_accent(
                                                                            tokens.accent_coral,
                                                                        )
                                                                        .corner_radius(6)
                                                                        .padding(egui::vec2(
                                                                            6.0, 2.0,
                                                                        ))
                                                                        .accessible_label(format!(
                                                                            "Clear PR customization for {}",
                                                                            step.name
                                                                        )),
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    mission
                                                                        .clear_step_customization(
                                                                            tpl.id, step.id,
                                                                        );
                                                                    actions.dirty = true;
                                                                }
                                                            },
                                                        );
                                                    }
                                                });
                                                ui.add_space(3.0);
                                                let mut step_buf = mission
                                                    .template_customizations
                                                    .get(&tpl.id)
                                                    .and_then(|c| {
                                                        c.step_instructions
                                                            .get(&step.id)
                                                            .cloned()
                                                    })
                                                    .unwrap_or_default();
                                                let step_hint = format!(
                                                    "Add PR-specific instructions for {}...",
                                                    step.name
                                                );
                                                let step_acc_label = format!(
                                                    "PR-Specific Instructions for {}",
                                                    step.name
                                                );
                                                if rich_text_editor(
                                                    ui,
                                                    tokens,
                                                    (
                                                        "wizard_step_custom_note",
                                                        mission.id,
                                                        tpl.id,
                                                        step.id,
                                                    ),
                                                    &mut step_buf,
                                                    RichEditorConfig::new(&step_hint, 2)
                                                        .with_accessible_label(&step_acc_label),
                                                )
                                                .changed
                                                {
                                                    mission.set_step_custom_instructions(
                                                        tpl.id, step.id, step_buf,
                                                    );
                                                    actions.dirty = true;
                                                }
                                            });
                                    },
                                );
                                ui.add_space(3.0);
                            }
                        });
                },
            );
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
            for (chip_idx, chip) in chips_catalog.iter().enumerate() {
                let active = mission.active_chip_ids.contains(&chip.id);
                let chip_resp = pill_chip(ui, tokens, &chip.label, active, tokens.accent_primary)
                    .on_hover_text(&chip.prompt_injection);
                if templates_snapshot.is_empty() && chip_idx == 0 {
                    claim_form_entry_focus(ui, &chip_resp);
                }
                if chip_resp.clicked() {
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
            let enter_t = if state.last_added_check_idx == Some(idx) {
                entrance_progress(
                    ui.ctx(),
                    egui::Id::unique(("wizard_extra_check_enter", state.extra_check_add_gen)),
                    DURATION_MEDIUM,
                )
            } else {
                1.0
            };
            with_slide_fade(ui, enter_t, egui::vec2(0.0, 8.0), |ui| {
                Frame::new()
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            if !starts_with_structured_block(check) {
                                ui.label(
                                    RichText::new("•")
                                        .size(13.0)
                                        .strong()
                                        .color(tokens.accent_amber),
                                );
                            }
                            let content_w = (ui.available_width() - 34.0).max(160.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(content_w, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    render_rich_markdown(ui, tokens, check);
                                },
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                if ui
                                    .add(
                                        StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                            .font_size(12.0)
                                            .text_color(tokens.text_muted)
                                            .selected_accent(tokens.accent_coral)
                                            .corner_radius(6)
                                            .min_size(egui::vec2(22.0, 22.0))
                                            .padding(egui::vec2(4.0, 2.0))
                                            .accessible_label(format!("Remove check {}", idx + 1)),
                                    )
                                    .on_hover_text("Remove check")
                                    .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        });
                    });
            });
            ui.add_space(3.0);
        }
        if let Some(idx) = remove_idx {
            mission.extra_checks.remove(idx);
            state.last_added_check_idx = None;
            actions.dirty = true;
        }

        let extra_resp = rich_text_editor(
            ui,
            tokens,
            ("wizard_extra_check", mission.id),
            &mut state.new_extra_check,
            RichEditorConfig::new(
                "+ Type a specific check or rich notes for this PR (Enter to add, Shift+Enter for new line)...",
                3,
            )
            .with_accessible_label("Add Extra Check")
            .with_submit_on_singleline_enter(true),
        );

        ui.add_space(5.0);
        let mut clicked_add = false;
        ui.horizontal(|ui| {
            let hint_msg = if is_multiline_or_block_markdown(&state.new_extra_check) {
                "Multi-line rich note · Click Add when ready"
            } else {
                "Enter to add · Shift+Enter for new line"
            };
            ui.label(RichText::new(hint_msg).size(11.0).color(tokens.text_muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_add = !state.new_extra_check.trim().is_empty();
                clicked_add = ui
                    .add_enabled(
                        can_add,
                        StyledButton::new(tokens, "Add", ButtonTone::Secondary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(7)
                            .min_size(egui::vec2(72.0, 28.0)),
                    )
                    .on_disabled_hover_text("Type a check above before adding")
                    .clicked();
            });
        });

        if extra_resp.submitted || clicked_add {
            let text = state.new_extra_check.trim().to_string();
            if !text.is_empty() {
                mission.extra_checks.push(text);
                state.extra_check_add_gen = state.extra_check_add_gen.wrapping_add(1);
                state.last_added_check_idx = Some(mission.extra_checks.len() - 1);
                state.new_extra_check.clear();
                actions.dirty = true;
            }
        }

        ui.add_space(12.0);

        // Bottom navigation bar
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "<- Back", ButtonTone::Secondary)
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(100.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step1Repo);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        StyledButton::new(tokens, "Next: Generate Prompt ->", ButtonTone::Primary)
                            .font_size(13.0)
                            .strong()
                            .corner_radius(9)
                            .min_size(egui::vec2(210.0, 38.0)),
                    )
                    .clicked()
                {
                    actions.next_step = Some(WizardStep::Step3Copy);
                }
            });
        });
    });
}

fn render_step3_copy(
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
    let tpl_opt = data.missions[m_idx]
        .template_id
        .and_then(|tid| data.templates.iter().find(|t| t.id == tid));
    let tpl_name = tpl_opt
        .map(|t| t.name.clone())
        .unwrap_or_else(|| "No template".to_string());
    let tpl_custom_badge = tpl_opt.and_then(|tpl| {
        match data.missions[m_idx].customized_step_count(tpl) {
            0 => None,
            1 => Some("1 custom agent".to_string()),
            n => Some(format!("{n} custom agents")),
        }
    });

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
            badge_pill(ui, &tpl_name, tokens.accent_amber);
            if let Some(custom_lbl) = &tpl_custom_badge {
                badge_pill(ui, custom_lbl, tokens.accent_mint);
            }
            if !mission.active_chip_ids.is_empty() {
                badge_pill(
                    ui,
                    &format!("{} focus", mission.active_chip_ids.len()),
                    tokens.accent_sky,
                );
            }
            if !mission.extra_checks.is_empty() {
                let n = mission.extra_checks.len();
                let label = if n == 1 {
                    "1 check".to_string()
                } else {
                    format!("{n} checks")
                };
                badge_pill(ui, &label, tokens.accent_mint);
            }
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

        let mut autonomy_items = Vec::with_capacity(3);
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
                let resp = interactive_card_labelled_by(
                    ui,
                    tokens,
                    InteractiveCardStyle::new(accent)
                        .selected(active)
                        .corner_radius(9)
                        .inner_margin(Margin::symmetric(10, 8)),
                    |ui| {
                        let title_id = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(title).size(13.0).strong().color(if active {
                                        tokens.text_primary
                                    } else {
                                        tokens.text_secondary
                                    }),
                                )
                                .selectable(false),
                            )
                            .id;
                        ui.add(
                            egui::Label::new(
                                RichText::new(sub).size(11.0).color(tokens.text_muted),
                            )
                            .selectable(false),
                        );
                        title_id
                    },
                );
                if idx == 0 {
                    claim_form_entry_focus(ui, &resp);
                }
                autonomy_items.push((resp.id, resp.enabled()));
                if resp.clicked() && mission.autonomy != level {
                    mission.autonomy = level;
                    actions.dirty = true;
                }
            }
        });
        handle_horizontal_group_arrows(ui, &autonomy_items);

        ui.add_space(14.0);

        // Prompt Mode toggle (gliding segmented switch)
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
                        let pill_fill_slot = ui.painter().add(Shape::Noop);
                        let pill_stroke_slot = ui.painter().add(Shape::Noop);
                        let mut active_tab_rect = None;
                        let modes = [
                            (OutputTab::OneLiner, "Short Copy-Paste (Recommended)"),
                            (OutputTab::Mcp, "Via MCP"),
                            (OutputTab::FullPrompt, "Full Prompt"),
                            (OutputTab::MissionMarkdown, "Full .md File"),
                        ];
                        let mut mode_items = Vec::with_capacity(modes.len());
                        for (tab, label) in modes {
                            let active = *output_tab == tab;
                            let tab_resp = ui.add(
                                StyledButton::new(tokens, label, ButtonTone::Ghost)
                                    .font_size(11.5)
                                    .selected(active)
                                    .managed_selected_bg(true)
                                    .corner_radius(6)
                                    .padding(egui::vec2(10.0, 5.0)),
                            );
                            if active {
                                active_tab_rect = Some(tab_resp.rect);
                            }
                            mode_items.push((tab_resp.id, tab_resp.enabled()));
                            if tab_resp.clicked() {
                                *output_tab = tab;
                            }
                        }
                        if let Some(target_rect) = active_tab_rect {
                            let gliding = anim_rect(
                                ui.ctx(),
                                egui::Id::unique("wizard_output_tab_pill"),
                                target_rect,
                                DURATION_FAST,
                            );
                            let radius = CornerRadius::same(6);
                            ui.painter().set(
                                pill_fill_slot,
                                Shape::rect_filled(gliding, radius, tokens.bg_surface_elevated),
                            );
                            ui.painter().set(
                                pill_stroke_slot,
                                Shape::rect_stroke(
                                    gliding,
                                    radius,
                                    Stroke::new(1.0, color_with_alpha(tokens.accent_primary, 150)),
                                    StrokeKind::Inside,
                                ),
                            );
                        }
                        handle_horizontal_group_arrows(ui, &mode_items);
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

        // Clean Read-Only Monospace Preview Box (~210px tall) with subtle tab switch crossfade
        let tab_key = match output_tab {
            OutputTab::OneLiner => 0u64,
            OutputTab::Mcp => 1u64,
            OutputTab::FullPrompt => 2u64,
            OutputTab::MissionMarkdown => 3u64,
        };
        let preview_t = transition_progress(
            ui.ctx(),
            egui::Id::unique("wizard_preview_tab_fade"),
            tab_key,
            DURATION_FAST,
        );
        if let Some(c) = compiled {
            Frame::new()
                .fill(tokens.bg_input)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    with_slide_fade(ui, preview_t, egui::vec2(0.0, 5.0), |ui| {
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
                                let preview_resp = ui.add(
                                    egui::TextEdit::multiline(&mut preview_str)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .frame(Frame::NONE),
                                );
                                enhance_standard_focus(ui, &preview_resp, 6, tokens);
                            });
                    });
                });

            ui.add_space(14.0);

            // BIG Primary Electric Violet CTA Button (42px tall!)
            let cta_label = format!("Copy Prompt for My Agent  ({})", shortcut_label("Enter"));
            let cta_resp = ui.add(
                StyledButton::new(tokens, cta_label, ButtonTone::Primary)
                    .font_size(14.0)
                    .strong()
                    .corner_radius(10)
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
                let full_resp = ui
                    .add(
                        StyledButton::new(
                            tokens,
                            "Copy Full Self-Contained Prompt",
                            ButtonTone::Secondary,
                        )
                        .font_size(11.5)
                        .corner_radius(7),
                    )
                    .on_hover_text(format!(
                        "Copy the full prompt directly to clipboard (Shift+{})",
                        shortcut_label("Enter")
                    ));
                if full_resp.clicked() {
                    actions.copy_full_prompt = Some(full_resp.rect.center());
                }

                if ui
                    .add(
                        StyledButton::new(tokens, "Copy .md File Path", ButtonTone::Secondary)
                            .font_size(11.5)
                            .corner_radius(7),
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
        let reports_t = transition_progress(
            ui.ctx(),
            egui::Id::unique(("wizard_agent_reports_enter", data.missions[m_idx].id)),
            data.missions[m_idx].reports.len() as u64,
            DURATION_MEDIUM,
        );
        with_slide_fade(ui, reports_t, egui::vec2(0.0, 10.0), |ui| {
            render_agent_reports_card(ui, tokens, &data.missions[m_idx].reports);
        });
    }

    ui.add_space(12.0);

    // Bottom Completion Card
    let is_done = data.missions[m_idx].status == MissionStatus::Done;
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add(
                    StyledButton::new(tokens, "<- Back to Edit", ButtonTone::Secondary)
                        .font_size(12.5)
                        .corner_radius(9)
                        .min_size(egui::vec2(130.0, 36.0)),
                )
                .clicked()
            {
                actions.next_step = Some(WizardStep::Step2Checks);
            }

            right_aligned_horizontal(ui, "wizard_step3_completion_actions", |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                let done_label = if is_done {
                    "Reopen PR".to_string()
                } else {
                    format!("Mark PR Done  ({})", shortcut_label("D"))
                };
                let done_btn = if is_done {
                    StyledButton::new(tokens, done_label, ButtonTone::Secondary)
                        .font_size(13.0)
                        .strong()
                        .text_color(tokens.text_primary)
                        .corner_radius(9)
                        .min_size(egui::vec2(180.0, 36.0))
                } else {
                    StyledButton::new(
                        tokens,
                        done_label,
                        ButtonTone::SoftAccent(tokens.accent_mint),
                    )
                    .font_size(13.0)
                    .strong()
                    .selected(true)
                    .corner_radius(9)
                    .min_size(egui::vec2(180.0, 36.0))
                };
                let done_resp = ui.add(done_btn);
                if done_resp.clicked() {
                    actions.toggle_done = Some(done_resp.rect.center());
                }

                if is_done
                    && ui
                        .add(
                            StyledButton::new(tokens, "+ Start Next PR", ButtonTone::Primary)
                                .font_size(12.5)
                                .strong()
                                .corner_radius(9)
                                .min_size(egui::vec2(140.0, 36.0)),
                        )
                        .clicked()
                {
                    actions.start_next_pr = true;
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
