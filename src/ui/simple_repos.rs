use std::path::PathBuf;

use egui::{Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Stroke, Ui};
use uuid::Uuid;

use crate::compiler::{AgentsMdOptions, render_agents_md_with_options, render_cursor_rule};
use crate::model::{RepoProfile, RepoVar};
use crate::repo_inspect::inspect_local_repo;
use crate::storage::AppData;

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, animated_disclosure, transition_progress, with_slide_fade,
};
use super::rich_editor::{RichEditorConfig, is_multiline_or_block_markdown, rich_text_editor};
use super::theme::ThemeTokens;
use super::widgets::{
    ButtonTone, StyledButton, claim_focus_slot, claim_form_entry_focus,
    consume_escape_in_workspace, enhance_checkbox_focus, enhance_standard_focus,
    optional_field_label, optional_tag, pill_chip, request_focus_slot, right_aligned_horizontal,
    section_card,
};

pub const FOCUS_SLOT_REPO_NAME: &str = "repos_name_input";
const FOCUS_SLOT_DELETE_REPO: &str = "repos_delete_btn";

/// Builds a blank starter `RepoProfile` with zero sample boilerplate.
pub fn make_blank_repo() -> RepoProfile {
    let id = Uuid::new_v4();
    RepoProfile {
        id,
        name: String::new(),
        slug: format!("new-repo-{}", &id.to_string()[..5]),
        default_base_branch: String::new(),
        default_template_id: None,
        ..Default::default()
    }
}

#[derive(Default)]
pub struct SimpleReposState {
    pub selected_repo_id: Option<Uuid>,
    pub advanced_open: bool,
    pub include_squad_in_agents_md: bool,
    pub new_stack_tag: String,
    pub new_sensitive_path: String,
    pub new_var_key: String,
    pub new_var_value: String,
    pub editing_tag_idx: Option<usize>,
    pub editing_tag_buf: String,
    pub editing_path_idx: Option<usize>,
    pub editing_path_buf: String,
    pub editing_var_idx: Option<usize>,
    pub editing_var_key: String,
    pub editing_var_value: String,
}

impl SimpleReposState {
    pub fn with_selected(selected_repo_id: Option<Uuid>) -> Self {
        Self {
            selected_repo_id,
            ..Default::default()
        }
    }

    pub fn clear_inline_editors(&mut self) {
        self.editing_tag_idx = None;
        self.editing_tag_buf.clear();
        self.editing_path_idx = None;
        self.editing_path_buf.clear();
        self.editing_var_idx = None;
        self.editing_var_key.clear();
        self.editing_var_value.clear();
    }
}

pub struct SimpleReposActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub burst: Option<(Pos2, Vec<Color32>)>,
    pub copy_text: Option<String>,
    pub back_to_pr: bool,
    pub open_templates: bool,
    pub create_template_for_repo: Option<Uuid>,
    pub request_delete: Option<DeleteRequest>,
}

impl SimpleReposActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            burst: None,
            copy_text: None,
            back_to_pr: false,
            open_templates: false,
            create_template_for_repo: None,
            request_delete: None,
        }
    }
}

pub fn render_simple_repos(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    state: &mut SimpleReposState,
) -> SimpleReposActions {
    let mut actions = SimpleReposActions::empty();

    if state
        .selected_repo_id
        .and_then(|id| data.repos.iter().find(|r| r.id == id))
        .is_none()
    {
        state.selected_repo_id = data.repos.first().map(|r| r.id);
        state.clear_inline_editors();
    }

    if (state.editing_tag_idx.is_some()
        || state.editing_path_idx.is_some()
        || state.editing_var_idx.is_some())
        && consume_escape_in_workspace(ui)
    {
        state.clear_inline_editors();
    }

    // Header: Repos + (+ Add Repo when non-empty) + <- Back
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Repos")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        right_aligned_horizontal(ui, "repos_header_actions", |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if !data.repos.is_empty()
                && ui
                    .add(
                        StyledButton::new(tokens, "+ Add Repo", ButtonTone::Primary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(8)
                            .min_size(egui::vec2(100.0, 32.0)),
                    )
                    .clicked()
            {
                let repo = make_blank_repo();
                let id = repo.id;
                data.repos.push(repo);
                state.selected_repo_id = Some(id);
                state.clear_inline_editors();
                request_focus_slot(ui.ctx(), FOCUS_SLOT_REPO_NAME);
                actions.dirty = true;
                actions.toast = Some(("Repo added".to_string(), tokens.accent_mint));
            }

            if ui
                .add(
                    StyledButton::new(tokens, "Back", ButtonTone::Secondary)
                        .leading_icon(UiIcon::arrow_left())
                        .font_size(12.0)
                        .corner_radius(8)
                        .min_size(egui::vec2(84.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
            }
        });
    });

    ui.add_space(10.0);

    if data.repos.is_empty() {
        section_card(ui, tokens, |ui| {
            ui.add_space(18.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("No saved repos yet")
                        .size(16.0)
                        .strong()
                        .color(tokens.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Save repository defaults (paths, verification commands, guidelines) to reuse across missions.\nYou can also run a Fast Mode mission without saving any repo first.",
                    )
                    .size(12.5)
                    .color(tokens.text_secondary),
                );
                ui.add_space(14.0);
                let add_resp = ui.add(
                    StyledButton::new(tokens, "+ Add Repo", ButtonTone::Primary)
                        .font_size(13.0)
                        .strong()
                        .corner_radius(9)
                        .min_size(egui::vec2(132.0, 36.0)),
                );
                claim_form_entry_focus(ui, &add_resp);
                if add_resp.clicked() {
                    let repo = make_blank_repo();
                    let id = repo.id;
                    data.repos.push(repo);
                    state.selected_repo_id = Some(id);
                    state.clear_inline_editors();
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_REPO_NAME);
                    actions.dirty = true;
                    actions.toast = Some(("Repo added".to_string(), tokens.accent_mint));
                }
            });
            ui.add_space(18.0);
        });
        return actions;
    }

    // Clean pill strip of your repos
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
            for repo in &data.repos {
                let active = state.selected_repo_id == Some(repo.id);
                let pill_name = if repo.name.trim().is_empty() {
                    "Untitled Repo"
                } else {
                    repo.name.trim()
                };
                if ui
                    .add(
                        StyledButton::new(tokens, pill_name, ButtonTone::Secondary)
                            .font_size(12.5)
                            .strong()
                            .selected(active)
                            .corner_radius(16),
                    )
                    .clicked()
                {
                    state.selected_repo_id = Some(repo.id);
                    state.clear_inline_editors();
                }
            }
        });
    });

    ui.add_space(10.0);

    let Some(sel_id) = state.selected_repo_id else {
        return actions;
    };
    let templates_snapshot = data.templates.clone();
    let Some(repo_idx) = data.repos.iter().position(|r| r.id == sel_id) else {
        return actions;
    };
    let repo = &mut data.repos[repo_idx];

    let repo_switch_t = transition_progress(
        ui.ctx(),
        egui::Id::unique("simple_repos_selection_switch"),
        sel_id.as_u128() as u64,
        DURATION_FAST,
    );

    ScrollArea::vertical()
        .id_salt("simple_repos_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            with_slide_fade(ui, repo_switch_t, egui::vec2(0.0, 8.0), |ui| {
            // ONE simple form for the selected repo
            section_card(ui, tokens, |ui| {
                ui.label(
                    RichText::new("Settings")
                        .size(15.0)
                        .strong()
                        .color(tokens.text_primary),
                );

                ui.add_space(10.0);

                // Row 1: Name + Default Template
                ui.columns(2, |cols| {
                    let name_lbl = cols[0].label(
                        RichText::new("Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[0].add_space(3.0);
                    let name_resp = cols[0]
                        .add(
                            egui::TextEdit::singleline(&mut repo.name)
                                .hint_text("e.g. my-service")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .labelled_by(name_lbl.id);
                    enhance_standard_focus(&cols[0], &name_resp, 6, tokens);
                    claim_form_entry_focus(&cols[0], &name_resp);
                    claim_focus_slot(&cols[0], &name_resp, FOCUS_SLOT_REPO_NAME);
                    if name_resp.changed() {
                        actions.dirty = true;
                    }

                    let mut tpl_lbl_id = None;
                    cols[1].horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let lbl = ui.label(
                            RichText::new("Template")
                                .size(12.0)
                                .strong()
                                .color(tokens.text_secondary),
                        );
                        optional_tag(ui, tokens);
                        tpl_lbl_id = Some(lbl.id);
                        right_aligned_horizontal(ui, "repos_tpl_shortcut", |ui| {
                            if templates_snapshot.is_empty() {
                                if ui
                                    .add(
                                        StyledButton::new(
                                            tokens,
                                            "+ New Template",
                                            ButtonTone::Ghost,
                                        )
                                        .font_size(11.0)
                                        .padding(egui::vec2(6.0, 2.0)),
                                    )
                                    .clicked()
                                {
                                    actions.create_template_for_repo = Some(sel_id);
                                }
                            } else if ui
                                .add(
                                    StyledButton::new(
                                        tokens,
                                        "Manage Templates",
                                        ButtonTone::Ghost,
                                    )
                                    .font_size(11.0)
                                    .padding(egui::vec2(6.0, 2.0)),
                                )
                                .clicked()
                            {
                                actions.open_templates = true;
                            }
                        });
                    });
                    cols[1].add_space(3.0);
                    let tpl_name = repo
                        .default_template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id))
                        .map(|t| {
                            if t.name.trim().is_empty() {
                                "Untitled Template"
                            } else {
                                t.name.trim()
                            }
                        })
                        .unwrap_or("None");
                    let combo_resp = egui::ComboBox::from_id_salt("simple_repo_default_tpl")
                        .selected_text(tpl_name)
                        .width(cols[1].available_width().max(180.0))
                        .show_ui(&mut cols[1], |ui| {
                            if ui
                                .selectable_value(&mut repo.default_template_id, None, "None")
                                .changed()
                            {
                                actions.dirty = true;
                            }
                            for t in &templates_snapshot {
                                let label = if t.name.trim().is_empty() {
                                    "Untitled Template"
                                } else {
                                    t.name.trim()
                                };
                                if ui
                                    .selectable_value(
                                        &mut repo.default_template_id,
                                        Some(t.id),
                                        label,
                                    )
                                    .changed()
                                {
                                    actions.dirty = true;
                                }
                            }
                        })
                        .response;
                    let combo_resp = if let Some(lbl_id) = tpl_lbl_id {
                        combo_resp.labelled_by(lbl_id)
                    } else {
                        combo_resp
                    };
                    enhance_standard_focus(&cols[1], &combo_resp, 6, tokens);
                });

                ui.add_space(12.0);

                // Row 2: Verification + 1-click chips
                optional_field_label(ui, tokens, "Verification", 12.0, true);
                ui.add_space(4.0);
                if rich_text_editor(
                    ui,
                    tokens,
                    ("repo_verification_notes", repo.id),
                    &mut repo.verification_notes,
                    RichEditorConfig::new("Tests, lint, types, migrations...", 4)
                        .with_accessible_label("Verification Guidance"),
                )
                .changed
                {
                    actions.dirty = true;
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for label in [
                        "+ Run tests",
                        "+ Lint & types",
                        "+ Build check",
                        "+ Verify migrations",
                        "+ UI/E2E smoke",
                    ] {
                        let phrase = label.strip_prefix("+ ").unwrap_or(label);
                        let already_has = repo
                            .verification_notes
                            .to_lowercase()
                            .contains(&phrase.to_lowercase());
                        if pill_chip(ui, tokens, label, already_has, tokens.accent_mint).clicked()
                            && !already_has
                        {
                            let trimmed = repo
                                .verification_notes
                                .trim()
                                .trim_end_matches(';')
                                .trim_end();
                            if trimmed.is_empty() {
                                repo.verification_notes = phrase.to_string();
                            } else if is_multiline_or_block_markdown(trimmed) {
                                repo.verification_notes = format!("{trimmed}\n- {phrase}");
                            } else {
                                repo.verification_notes = format!("{trimmed}; {phrase}");
                            }
                            actions.dirty = true;
                        }
                    }
                });

                ui.add_space(12.0);

                // Row 3: Guidelines
                optional_field_label(ui, tokens, "Guidelines", 12.0, true);
                ui.add_space(4.0);
                if rich_text_editor(
                    ui,
                    tokens,
                    ("repo_conventions", repo.id),
                    &mut repo.conventions,
                    RichEditorConfig::new("Conventions, rules, gotchas...", 4)
                        .with_accessible_label("Project Guidelines"),
                )
                .changed
                {
                    actions.dirty = true;
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                // Collapsible Advanced & AGENTS.md (collapsed by default)
                if ui
                    .add(
                        StyledButton::new(tokens, "Advanced & AGENTS.md", ButtonTone::Ghost)
                            .disclosure_chevron(state.advanced_open)
                            .font_size(12.0)
                        .strong()
                        .selected(state.advanced_open)
                        .corner_radius(6)
                        .padding(egui::vec2(8.0, 4.0)),
                    )
                    .clicked()
                {
                    state.advanced_open = !state.advanced_open;
                }

                animated_disclosure(
                    ui,
                    ("repos_advanced_disclosure", sel_id),
                    state.advanced_open,
                    |ui| {
                    ui.add_space(10.0);

                    // Local Folder
                    let folder_lbl =
                        optional_field_label(ui, tokens, "Local Folder", 11.5, false);
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        let mut path_str = repo
                            .local_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        let path_edit = ui
                            .add(
                                egui::TextEdit::singleline(&mut path_str)
                                    .hint_text("/path/to/local/checkout")
                                    .desired_width((ui.available_width() - 180.0).max(160.0))
                                    .margin(Margin::symmetric(10, 6)),
                            )
                            .labelled_by(folder_lbl.id);
                        enhance_standard_focus(ui, &path_edit, 6, tokens);
                        if path_edit.changed() {
                            let t = path_str.trim();
                            repo.local_path = if t.is_empty() {
                                None
                            } else {
                                Some(PathBuf::from(t))
                            };
                            actions.dirty = true;
                        }
                        if ui
                            .add(
                                StyledButton::new(tokens, "Browse...", ButtonTone::Secondary)
                                    .font_size(12.0)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(82.0, 28.0)),
                            )
                            .clicked()
                            && let Some(picked) = rfd::FileDialog::new().pick_folder()
                        {
                            repo.local_path = Some(picked);
                            actions.dirty = true;
                        }
                        let has_folder = repo
                            .local_path
                            .as_ref()
                            .is_some_and(|p| p.is_dir());
                        if ui
                            .add_enabled(
                                has_folder,
                                StyledButton::new(
                                    tokens,
                                    "Detect",
                                    ButtonTone::SoftAccent(tokens.accent_sky),
                                )
                                .font_size(12.0)
                                .corner_radius(6)
                                .min_size(egui::vec2(72.0, 28.0)),
                            )
                            .on_hover_text(
                                "Read-only scan for stack, default branch, AGENTS.md, CI workflows, and commands",
                            )
                            .on_disabled_hover_text("Set an existing Local Folder first")
                            .clicked()
                            && let Some(local) = repo.local_path.clone()
                        {
                            match inspect_local_repo(&local) {
                                Ok(info) => {
                                    let applied = info.apply_to_repo(repo);
                                    if applied.is_empty() {
                                        actions.toast = Some((
                                            "Repo already up to date with folder".to_string(),
                                            tokens.accent_sky,
                                        ));
                                    } else {
                                        actions.dirty = true;
                                        actions.toast = Some((
                                            format!("Detected: {}", applied.join(", ")),
                                            tokens.accent_mint,
                                        ));
                                    }
                                }
                                Err(err) => {
                                    actions.toast = Some((err, tokens.accent_coral));
                                }
                            }
                        }
                    });

                    ui.add_space(8.0);
                    let agents_cb = ui
                        .checkbox(
                            &mut repo.has_agents_md,
                            "Repo already has AGENTS.md / CLAUDE.md (keep mission briefs concise)",
                        )
                        .on_hover_text(
                            "When enabled, compiled mission briefs reference the repo's AGENTS.md instead of repeating full conventions.",
                        );
                    enhance_checkbox_focus(ui, &agents_cb, tokens);
                    if agents_cb.changed() {
                        actions.dirty = true;
                    }

                    ui.add_space(8.0);
                    optional_field_label(ui, tokens, "Environment Constraints", 11.5, false);
                    ui.add_space(3.0);
                    if rich_text_editor(
                        ui,
                        tokens,
                        ("repo_env_constraints", repo.id),
                        &mut repo.environment_constraints,
                        RichEditorConfig::new(
                            "e.g. Do not run local builds/tests — push and verify via GitHub Actions CI...",
                            2,
                        )
                        .with_accessible_label("Environment Constraints"),
                    )
                    .changed
                    {
                        actions.dirty = true;
                    }

                    ui.add_space(10.0);

                    // Remote URL & Slug
                    ui.columns(2, |cols| {
                        let url_lbl =
                            optional_field_label(&mut cols[0], tokens, "Remote URL", 11.5, false);
                        let url_resp = cols[0]
                            .add(
                                egui::TextEdit::singleline(&mut repo.remote_url)
                                    .desired_width(f32::INFINITY),
                            )
                            .labelled_by(url_lbl.id);
                        enhance_standard_focus(&cols[0], &url_resp, 6, tokens);
                        if url_resp.changed() {
                            actions.dirty = true;
                        }

                        let slug_lbl =
                            optional_field_label(&mut cols[1], tokens, "Slug", 11.5, false);
                        let slug_resp = cols[1]
                            .add(
                                egui::TextEdit::singleline(&mut repo.slug)
                                    .desired_width(f32::INFINITY),
                            )
                            .labelled_by(slug_lbl.id);
                        enhance_standard_focus(&cols[1], &slug_resp, 6, tokens);
                        if slug_resp.changed() {
                            actions.dirty = true;
                        }
                    });

                    ui.add_space(10.0);

                    // Tech Stack Tags
                    if state
                        .editing_tag_idx
                        .is_some_and(|i| i >= repo.tech_stack.len())
                    {
                        state.editing_tag_idx = None;
                        state.editing_tag_buf.clear();
                    }
                    let tags_lbl =
                        optional_field_label(ui, tokens, "Tech Stack Tags", 11.5, false);
                    ui.add_space(4.0);
                    let tag_count = repo.tech_stack.len();
                    let mut move_tag_left = None;
                    let mut move_tag_right = None;
                    let mut start_edit_tag = None;
                    let mut save_edit_tag: Option<(usize, String)> = None;
                    let mut cancel_edit_tag = false;
                    ui.horizontal_wrapped(|ui| {
                        for (idx, tag) in repo.tech_stack.iter().enumerate() {
                            let is_editing = state.editing_tag_idx == Some(idx);
                            Frame::new()
                                .fill(tokens.bg_surface_elevated)
                                .stroke(Stroke::new(
                                    if is_editing { 1.3 } else { 1.0 },
                                    if is_editing {
                                        tokens.accent_primary
                                    } else {
                                        tokens.border_subtle
                                    },
                                ))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(7, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        if is_editing {
                                            let edit_resp = ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut state.editing_tag_buf,
                                                )
                                                .id_salt(("repo_edit_tag", sel_id, idx))
                                                .hint_text("Tag...")
                                                .desired_width(92.0)
                                                .margin(Margin::symmetric(5, 2)),
                                            );
                                            edit_resp.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::TextInput,
                                                    ui.is_enabled(),
                                                    "Edit tag",
                                                )
                                            });
                                            enhance_standard_focus(ui, &edit_resp, 5, tokens);
                                            let enter = edit_resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                            let save_clicked = ui
                                                .add_enabled(
                                                    !state.editing_tag_buf.trim().is_empty(),
                                                    StyledButton::new(
                                                        tokens,
                                                        "Save",
                                                        ButtonTone::SoftAccent(
                                                            tokens.accent_primary,
                                                        ),
                                                    )
                                                    .font_size(10.5)
                                                    .corner_radius(6)
                                                    .padding(egui::vec2(6.0, 1.0))
                                                    .accessible_label("Save tag"),
                                                )
                                                .clicked();
                                            if ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        "Cancel",
                                                        ButtonTone::Ghost,
                                                    )
                                                    .font_size(10.5)
                                                    .corner_radius(6)
                                                    .padding(egui::vec2(5.0, 1.0))
                                                    .accessible_label("Cancel tag edit"),
                                                )
                                                .clicked()
                                            {
                                                cancel_edit_tag = true;
                                            } else if enter || save_clicked {
                                                let trimmed =
                                                    state.editing_tag_buf.trim().to_string();
                                                if !trimmed.is_empty() {
                                                    save_edit_tag = Some((idx, trimmed));
                                                }
                                            }
                                        } else {
                                            if tag_count > 1
                                                && ui
                                                    .add_enabled(
                                                        idx > 0,
                                                        StyledButton::icon(
                                                            tokens,
                                                            UiIcon::arrow_left(),
                                                            ButtonTone::Ghost,
                                                        )
                                                        .icon_size(11.0)
                                                        .text_color(tokens.text_muted)
                                                        .corner_radius(6)
                                                        .min_size(egui::vec2(16.0, 18.0))
                                                        .padding(egui::vec2(2.0, 0.0))
                                                        .accessible_label(format!(
                                                            "Move tag {tag} left"
                                                        )),
                                                    )
                                                    .on_hover_text("Move tag left")
                                                    .clicked()
                                            {
                                                move_tag_left = Some(idx);
                                            }
                                            if ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        tag,
                                                        ButtonTone::Ghost,
                                                    )
                                                    .font_size(11.5)
                                                    .text_color(tokens.text_primary)
                                                    .corner_radius(6)
                                                    .padding(egui::vec2(4.0, 1.0))
                                                    .accessible_label(format!("Edit tag {tag}")),
                                                )
                                                .on_hover_text("Click to edit tag")
                                                .clicked()
                                            {
                                                start_edit_tag = Some(idx);
                                            }
                                            if tag_count > 1
                                                && ui
                                                    .add_enabled(
                                                        idx + 1 < tag_count,
                                                        StyledButton::icon(
                                                            tokens,
                                                            UiIcon::arrow_right(),
                                                            ButtonTone::Ghost,
                                                        )
                                                        .icon_size(11.0)
                                                        .text_color(tokens.text_muted)
                                                        .corner_radius(6)
                                                        .min_size(egui::vec2(16.0, 18.0))
                                                        .padding(egui::vec2(2.0, 0.0))
                                                        .accessible_label(format!(
                                                            "Move tag {tag} right"
                                                        )),
                                                    )
                                                    .on_hover_text("Move tag right")
                                                    .clicked()
                                            {
                                                move_tag_right = Some(idx);
                                            }
                                            let del_resp = ui
                                                .add(
                                                    StyledButton::new(
                                                        tokens,
                                                        "×",
                                                        ButtonTone::Ghost,
                                                    )
                                                    .font_size(11.0)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_coral)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(18.0, 18.0))
                                                    .padding(egui::vec2(3.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Remove tag {tag}"
                                                    )),
                                                )
                                                .on_hover_text(format!("Delete tag {tag}"));
                                            if del_resp.clicked() {
                                                actions.request_delete = Some(
                                                    DeleteRequest::new(
                                                        DeleteTarget::RepoTechTag {
                                                            repo_id: sel_id,
                                                            index: idx,
                                                        },
                                                        "Delete tech stack tag?",
                                                        tag,
                                                        "Remove this tech stack tag from the repository profile?",
                                                    )
                                                    .with_restore_focus(del_resp.id),
                                                );
                                            }
                                        }
                                    });
                                });
                        }
                        if cancel_edit_tag {
                            state.editing_tag_idx = None;
                            state.editing_tag_buf.clear();
                        } else if let Some((idx, updated)) = save_edit_tag
                            && idx < repo.tech_stack.len()
                        {
                            repo.tech_stack[idx] = updated;
                            state.editing_tag_idx = None;
                            state.editing_tag_buf.clear();
                            actions.dirty = true;
                        }
                        if let Some(idx) = start_edit_tag
                            && idx < repo.tech_stack.len()
                        {
                            state.clear_inline_editors();
                            state.editing_tag_idx = Some(idx);
                            state.editing_tag_buf = repo.tech_stack[idx].clone();
                        }
                        if let Some(idx) = move_tag_left
                            && idx > 0
                            && idx < repo.tech_stack.len()
                        {
                            repo.tech_stack.swap(idx, idx - 1);
                            if let Some(e) = state.editing_tag_idx {
                                if e == idx {
                                    state.editing_tag_idx = Some(idx - 1);
                                } else if e == idx - 1 {
                                    state.editing_tag_idx = Some(idx);
                                }
                            }
                            actions.dirty = true;
                        } else if let Some(idx) = move_tag_right
                            && idx + 1 < repo.tech_stack.len()
                        {
                            repo.tech_stack.swap(idx, idx + 1);
                            if let Some(e) = state.editing_tag_idx {
                                if e == idx {
                                    state.editing_tag_idx = Some(idx + 1);
                                } else if e == idx + 1 {
                                    state.editing_tag_idx = Some(idx);
                                }
                            }
                            actions.dirty = true;
                        }
                        let tag_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.new_stack_tag)
                                    .hint_text("+ Add tag")
                                    .desired_width(130.0),
                            )
                            .labelled_by(tags_lbl.id);
                        enhance_standard_focus(ui, &tag_resp, 6, tokens);
                        if tag_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let t = state.new_stack_tag.trim().to_string();
                            if !t.is_empty() {
                                repo.tech_stack.push(t);
                                state.new_stack_tag.clear();
                                actions.dirty = true;
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // Architecture Notes
                    optional_field_label(ui, tokens, "Architecture Notes", 11.5, false);
                    ui.add_space(3.0);
                    if rich_text_editor(
                        ui,
                        tokens,
                        ("repo_architecture_notes", repo.id),
                        &mut repo.architecture_notes,
                        RichEditorConfig::new(
                            "Key modules, service boundaries, invariants, data flow...",
                            3,
                        )
                        .with_accessible_label("Architecture Notes"),
                    )
                    .changed
                    {
                        actions.dirty = true;
                    }

                    ui.add_space(10.0);

                    // Sensitive Paths
                    if state
                        .editing_path_idx
                        .is_some_and(|i| i >= repo.sensitive_paths.len())
                    {
                        state.editing_path_idx = None;
                        state.editing_path_buf.clear();
                    }
                    let paths_lbl =
                        optional_field_label(ui, tokens, "Sensitive Paths", 11.5, false);
                    let path_count = repo.sensitive_paths.len();
                    let mut move_path_up = None;
                    let mut move_path_down = None;
                    let mut start_edit_path = None;
                    let mut save_edit_path: Option<(usize, String)> = None;
                    let mut cancel_edit_path = false;
                    for (idx, p) in repo.sensitive_paths.iter().enumerate() {
                        let is_editing = state.editing_path_idx == Some(idx);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if is_editing {
                                let edit_resp = ui.add(
                                    egui::TextEdit::singleline(&mut state.editing_path_buf)
                                        .id_salt(("repo_edit_path", sel_id, idx))
                                        .hint_text("e.g. crates/api/src/auth/")
                                        .desired_width(260.0),
                                );
                                edit_resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TextInput,
                                        ui.is_enabled(),
                                        "Edit sensitive path",
                                    )
                                });
                                enhance_standard_focus(ui, &edit_resp, 6, tokens);
                                let enter = edit_resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let save_clicked = ui
                                    .add_enabled(
                                        !state.editing_path_buf.trim().is_empty(),
                                        StyledButton::new(
                                            tokens,
                                            "Save",
                                            ButtonTone::SoftAccent(tokens.accent_primary),
                                        )
                                        .font_size(11.0)
                                        .corner_radius(6)
                                        .padding(egui::vec2(7.0, 2.0))
                                        .accessible_label("Save sensitive path"),
                                    )
                                    .clicked();
                                if ui
                                    .add(
                                        StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                            .font_size(11.0)
                                            .corner_radius(6)
                                            .padding(egui::vec2(7.0, 2.0))
                                            .accessible_label("Cancel sensitive path edit"),
                                    )
                                    .clicked()
                                {
                                    cancel_edit_path = true;
                                } else if enter || save_clicked {
                                    let trimmed = state.editing_path_buf.trim().to_string();
                                    if !trimmed.is_empty() {
                                        save_edit_path = Some((idx, trimmed));
                                    }
                                }
                            } else {
                                ui.label(RichText::new(p).monospace().size(12.0));
                                right_aligned_horizontal(
                                    ui,
                                    ("repo_path_actions", sel_id, idx),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        if ui
                                            .add_enabled(
                                                idx > 0,
                                                StyledButton::icon(
                                                    tokens,
                                                    UiIcon::arrow_up(),
                                                    ButtonTone::Ghost,
                                                )
                                                .icon_size(12.0)
                                                .text_color(tokens.text_muted)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(20.0, 20.0))
                                                .padding(egui::vec2(4.0, 1.0))
                                                .accessible_label(format!(
                                                    "Move sensitive path {} up",
                                                    idx + 1
                                                )),
                                            )
                                            .on_hover_text("Move path up")
                                            .clicked()
                                        {
                                            move_path_up = Some(idx);
                                        }
                                        if ui
                                            .add_enabled(
                                                idx + 1 < path_count,
                                                StyledButton::icon(
                                                    tokens,
                                                    UiIcon::arrow_down(),
                                                    ButtonTone::Ghost,
                                                )
                                                .icon_size(12.0)
                                                .text_color(tokens.text_muted)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(20.0, 20.0))
                                                    .padding(egui::vec2(4.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Move sensitive path {} down",
                                                        idx + 1
                                                    )),
                                            )
                                            .on_hover_text("Move path down")
                                            .clicked()
                                        {
                                            move_path_down = Some(idx);
                                        }
                                        if ui
                                            .add(
                                                StyledButton::new(tokens, "Edit", ButtonTone::Ghost)
                                                    .font_size(10.5)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_primary)
                                                    .corner_radius(6)
                                                    .padding(egui::vec2(6.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Edit sensitive path {p}"
                                                    )),
                                            )
                                            .on_hover_text("Edit sensitive path")
                                            .clicked()
                                        {
                                            start_edit_path = Some(idx);
                                        }
                                        let del_resp = ui
                                            .add(
                                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                    .font_size(11.0)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_coral)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(20.0, 20.0))
                                                    .padding(egui::vec2(4.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Remove sensitive path {p}"
                                                    )),
                                            )
                                            .on_hover_text(format!("Delete sensitive path {p}"));
                                        if del_resp.clicked() {
                                            actions.request_delete = Some(
                                                DeleteRequest::new(
                                                    DeleteTarget::RepoSensitivePath {
                                                        repo_id: sel_id,
                                                        index: idx,
                                                    },
                                                    "Delete sensitive path?",
                                                    p,
                                                    "Remove this sensitive path from the repository profile?",
                                                )
                                                .with_restore_focus(del_resp.id),
                                            );
                                        }
                                    },
                                );
                            }
                        });
                    }
                    if cancel_edit_path {
                        state.editing_path_idx = None;
                        state.editing_path_buf.clear();
                    } else if let Some((idx, updated)) = save_edit_path
                        && idx < repo.sensitive_paths.len()
                    {
                        repo.sensitive_paths[idx] = updated;
                        state.editing_path_idx = None;
                        state.editing_path_buf.clear();
                        actions.dirty = true;
                    }
                    if let Some(idx) = start_edit_path
                        && idx < repo.sensitive_paths.len()
                    {
                        state.clear_inline_editors();
                        state.editing_path_idx = Some(idx);
                        state.editing_path_buf = repo.sensitive_paths[idx].clone();
                    }
                    if let Some(idx) = move_path_up
                        && idx > 0
                        && idx < repo.sensitive_paths.len()
                    {
                        repo.sensitive_paths.swap(idx, idx - 1);
                        if let Some(e) = state.editing_path_idx {
                            if e == idx {
                                state.editing_path_idx = Some(idx - 1);
                            } else if e == idx - 1 {
                                state.editing_path_idx = Some(idx);
                            }
                        }
                        actions.dirty = true;
                    } else if let Some(idx) = move_path_down
                        && idx + 1 < repo.sensitive_paths.len()
                    {
                        repo.sensitive_paths.swap(idx, idx + 1);
                        if let Some(e) = state.editing_path_idx {
                            if e == idx {
                                state.editing_path_idx = Some(idx + 1);
                            } else if e == idx + 1 {
                                state.editing_path_idx = Some(idx);
                            }
                        }
                        actions.dirty = true;
                    }
                    ui.horizontal(|ui| {
                        let path_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.new_sensitive_path)
                                    .hint_text("e.g. crates/api/src/auth/")
                                    .desired_width(240.0),
                            )
                            .labelled_by(paths_lbl.id);
                        enhance_standard_focus(ui, &path_resp, 6, tokens);
                        let enter_path = path_resp.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui
                            .add(
                                StyledButton::new(tokens, "+ Add path", ButtonTone::Secondary)
                                    .font_size(11.5)
                                    .corner_radius(6),
                            )
                            .clicked()
                            || enter_path
                        {
                            let p = state.new_sensitive_path.trim().to_string();
                            if !p.is_empty() {
                                repo.sensitive_paths.push(p);
                                state.new_sensitive_path.clear();
                                actions.dirty = true;
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // Custom {{VARS}}
                    if state
                        .editing_var_idx
                        .is_some_and(|i| i >= repo.custom_vars.len())
                    {
                        state.editing_var_idx = None;
                        state.editing_var_key.clear();
                        state.editing_var_value.clear();
                    }
                    optional_field_label(ui, tokens, "Custom {{VARS}}", 11.5, false);
                    let var_count = repo.custom_vars.len();
                    let mut move_var_up = None;
                    let mut move_var_down = None;
                    let mut start_edit_var = None;
                    let mut save_edit_var: Option<(usize, String, String)> = None;
                    let mut cancel_edit_var = false;
                    for (idx, v) in repo.custom_vars.iter().enumerate() {
                        let is_editing = state.editing_var_idx == Some(idx);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if is_editing {
                                let k_resp = ui.add(
                                    egui::TextEdit::singleline(&mut state.editing_var_key)
                                        .id_salt(("repo_edit_var_k", sel_id, idx))
                                        .hint_text("KEY")
                                        .desired_width(110.0),
                                );
                                k_resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TextInput,
                                        ui.is_enabled(),
                                        "Edit variable key",
                                    )
                                });
                                enhance_standard_focus(ui, &k_resp, 6, tokens);
                                ui.label("=");
                                let v_resp = ui.add(
                                    egui::TextEdit::singleline(&mut state.editing_var_value)
                                        .id_salt(("repo_edit_var_v", sel_id, idx))
                                        .hint_text("VALUE")
                                        .desired_width(160.0),
                                );
                                v_resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TextInput,
                                        ui.is_enabled(),
                                        "Edit variable value",
                                    )
                                });
                                enhance_standard_focus(ui, &v_resp, 6, tokens);
                                let enter = (k_resp.lost_focus() || v_resp.lost_focus())
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let save_clicked = ui
                                    .add_enabled(
                                        !state.editing_var_key.trim().is_empty(),
                                        StyledButton::new(
                                            tokens,
                                            "Save",
                                            ButtonTone::SoftAccent(tokens.accent_primary),
                                        )
                                        .font_size(11.0)
                                        .corner_radius(6)
                                        .padding(egui::vec2(7.0, 2.0))
                                        .accessible_label("Save variable"),
                                    )
                                    .clicked();
                                if ui
                                    .add(
                                        StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                            .font_size(11.0)
                                            .corner_radius(6)
                                            .padding(egui::vec2(7.0, 2.0))
                                            .accessible_label("Cancel variable edit"),
                                    )
                                    .clicked()
                                {
                                    cancel_edit_var = true;
                                } else if enter || save_clicked {
                                    let k = state.editing_var_key.trim().to_string();
                                    let val = state.editing_var_value.trim().to_string();
                                    if !k.is_empty() {
                                        save_edit_var = Some((idx, k, val));
                                    }
                                }
                            } else {
                                ui.label(
                                    RichText::new(format!("{{{{{}}}}} = {}", v.key, v.value))
                                        .monospace()
                                        .size(12.0),
                                );
                                right_aligned_horizontal(
                                    ui,
                                    ("repo_var_actions", sel_id, idx),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        if ui
                                            .add_enabled(
                                                idx > 0,
                                                StyledButton::icon(
                                                    tokens,
                                                    UiIcon::arrow_up(),
                                                    ButtonTone::Ghost,
                                                )
                                                .icon_size(12.0)
                                                .text_color(tokens.text_muted)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(20.0, 20.0))
                                                .padding(egui::vec2(4.0, 1.0))
                                                .accessible_label(format!(
                                                    "Move variable {} up",
                                                    v.key
                                                )),
                                            )
                                            .on_hover_text("Move variable up")
                                            .clicked()
                                        {
                                            move_var_up = Some(idx);
                                        }
                                        if ui
                                            .add_enabled(
                                                idx + 1 < var_count,
                                                StyledButton::icon(
                                                    tokens,
                                                    UiIcon::arrow_down(),
                                                    ButtonTone::Ghost,
                                                )
                                                .icon_size(12.0)
                                                .text_color(tokens.text_muted)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(20.0, 20.0))
                                                    .padding(egui::vec2(4.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Move variable {} down",
                                                        v.key
                                                    )),
                                            )
                                            .on_hover_text("Move variable down")
                                            .clicked()
                                        {
                                            move_var_down = Some(idx);
                                        }
                                        if ui
                                            .add(
                                                StyledButton::new(tokens, "Edit", ButtonTone::Ghost)
                                                    .font_size(10.5)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_primary)
                                                    .corner_radius(6)
                                                    .padding(egui::vec2(6.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Edit variable {}",
                                                        v.key
                                                    )),
                                            )
                                            .on_hover_text("Edit variable")
                                            .clicked()
                                        {
                                            start_edit_var = Some(idx);
                                        }
                                        let del_resp = ui
                                            .add(
                                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                    .font_size(11.0)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_coral)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(20.0, 20.0))
                                                    .padding(egui::vec2(4.0, 1.0))
                                                    .accessible_label(format!(
                                                        "Remove variable {}",
                                                        v.key
                                                    )),
                                            )
                                            .on_hover_text(format!("Delete variable {}", v.key));
                                        if del_resp.clicked() {
                                            actions.request_delete = Some(
                                                DeleteRequest::new(
                                                    DeleteTarget::RepoCustomVar {
                                                        repo_id: sel_id,
                                                        index: idx,
                                                    },
                                                    "Delete custom variable?",
                                                    format!("{{{{{}}}}} = {}", v.key, v.value),
                                                    "Remove this custom variable from the repository profile?",
                                                )
                                                .with_restore_focus(del_resp.id),
                                            );
                                        }
                                    },
                                );
                            }
                        });
                    }
                    if cancel_edit_var {
                        state.editing_var_idx = None;
                        state.editing_var_key.clear();
                        state.editing_var_value.clear();
                    } else if let Some((idx, k, val)) = save_edit_var
                        && idx < repo.custom_vars.len()
                    {
                        repo.custom_vars[idx] = RepoVar { key: k, value: val };
                        state.editing_var_idx = None;
                        state.editing_var_key.clear();
                        state.editing_var_value.clear();
                        actions.dirty = true;
                    }
                    if let Some(idx) = start_edit_var
                        && idx < repo.custom_vars.len()
                    {
                        state.clear_inline_editors();
                        state.editing_var_idx = Some(idx);
                        state.editing_var_key = repo.custom_vars[idx].key.clone();
                        state.editing_var_value = repo.custom_vars[idx].value.clone();
                    }
                    if let Some(idx) = move_var_up
                        && idx > 0
                        && idx < repo.custom_vars.len()
                    {
                        repo.custom_vars.swap(idx, idx - 1);
                        if let Some(e) = state.editing_var_idx {
                            if e == idx {
                                state.editing_var_idx = Some(idx - 1);
                            } else if e == idx - 1 {
                                state.editing_var_idx = Some(idx);
                            }
                        }
                        actions.dirty = true;
                    } else if let Some(idx) = move_var_down
                        && idx + 1 < repo.custom_vars.len()
                    {
                        repo.custom_vars.swap(idx, idx + 1);
                        if let Some(e) = state.editing_var_idx {
                            if e == idx {
                                state.editing_var_idx = Some(idx + 1);
                            } else if e == idx + 1 {
                                state.editing_var_idx = Some(idx);
                            }
                        }
                        actions.dirty = true;
                    }
                    ui.horizontal(|ui| {
                        let key_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.new_var_key)
                                .hint_text("KEY")
                                .desired_width(120.0),
                        );
                        enhance_standard_focus(ui, &key_resp, 6, tokens);
                        ui.label("=");
                        let val_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.new_var_value)
                                .hint_text("VALUE")
                                .desired_width(180.0),
                        );
                        enhance_standard_focus(ui, &val_resp, 6, tokens);
                        let enter_var =
                            val_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui
                            .add(
                                StyledButton::new(tokens, "+ Add var", ButtonTone::Secondary)
                                    .font_size(11.5)
                                    .corner_radius(6),
                            )
                            .clicked()
                            || enter_var
                        {
                            let k = state.new_var_key.trim().to_string();
                            let v = state.new_var_value.trim().to_string();
                            if !k.is_empty() {
                                repo.custom_vars.push(RepoVar { key: k, value: v });
                                state.new_var_key.clear();
                                state.new_var_value.clear();
                                actions.dirty = true;
                            }
                        }
                    });

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);

                    // Copy AGENTS.md, Save AGENTS.md..., Delete Repo
                    let tpl = repo
                        .default_template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id));
                    let display_name = if repo.name.trim().is_empty() {
                        "Untitled Repo"
                    } else {
                        repo.name.trim()
                    };

                    let export_opts = AgentsMdOptions {
                        include_default_squad: state.include_squad_in_agents_md,
                    };
                    if tpl.is_some() {
                        let squad_cb = ui
                            .checkbox(
                                &mut state.include_squad_in_agents_md,
                                "Include default squad in exported AGENTS.md (off = lean evergreen root file)",
                            );
                        enhance_checkbox_focus(ui, &squad_cb, tokens);
                        ui.add_space(6.0);
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        let copy_btn = ui.add(
                            StyledButton::new(tokens, "Copy AGENTS.md", ButtonTone::Primary)
                                .font_size(12.0)
                                .strong()
                                .corner_radius(7),
                        );
                        if copy_btn.clicked() {
                            let md = render_agents_md_with_options(repo, tpl, export_opts);
                            actions.copy_text = Some(md);
                            actions.toast = Some((
                                format!("Copied AGENTS.md for {display_name}"),
                                tokens.accent_mint,
                            ));
                            actions.burst = Some((
                                copy_btn.rect.center(),
                                vec![tokens.accent_primary, tokens.accent_sky, tokens.accent_mint],
                            ));
                        }

                        if ui
                            .add(
                                StyledButton::new(
                                    tokens,
                                    "Save AGENTS.md...",
                                    ButtonTone::Secondary,
                                )
                                .font_size(12.0)
                                .corner_radius(7),
                            )
                            .clicked()
                        {
                            let md = render_agents_md_with_options(repo, tpl, export_opts);
                            let target = if let Some(local) = &repo.local_path
                                && local.is_dir()
                            {
                                Some(local.join("AGENTS.md"))
                            } else {
                                rfd::FileDialog::new()
                                    .set_file_name("AGENTS.md")
                                    .save_file()
                            };
                            if let Some(path) = target {
                                match std::fs::write(&path, md.as_bytes()) {
                                    Ok(()) => {
                                        actions.toast = Some((
                                            format!("Saved {}", path.display()),
                                            tokens.accent_mint,
                                        ));
                                    }
                                    Err(err) => {
                                        actions.toast = Some((
                                            format!("Failed to save AGENTS.md: {err}"),
                                            tokens.accent_coral,
                                        ));
                                    }
                                }
                            }
                        }

                        if ui
                            .add(
                                StyledButton::new(
                                    tokens,
                                    "Copy Cursor Rule (.mdc)",
                                    ButtonTone::Secondary,
                                )
                                .font_size(12.0)
                                .corner_radius(7),
                            )
                            .clicked()
                        {
                            let (rel_path, mdc) = render_cursor_rule(
                                repo,
                                tpl,
                                state.include_squad_in_agents_md,
                            );
                            actions.copy_text = Some(mdc);
                            actions.toast = Some((
                                format!("Copied {rel_path}"),
                                tokens.accent_sky,
                            ));
                        }

                        right_aligned_horizontal(ui, "repos_delete_actions", |ui| {
                            let del_resp = ui.add(
                                StyledButton::new(
                                    tokens,
                                    "Delete Repo",
                                    ButtonTone::SoftAccent(tokens.accent_coral),
                                )
                                .font_size(11.5)
                                .corner_radius(7),
                            );
                            claim_focus_slot(ui, &del_resp, FOCUS_SLOT_DELETE_REPO);
                            if del_resp.clicked() {
                                actions.request_delete = Some(
                                    DeleteRequest::new(
                                        DeleteTarget::Repo { repo_id: sel_id },
                                        "Delete repo?",
                                        display_name,
                                        "Linked missions keep their requirements.",
                                    )
                                    .with_restore_focus(del_resp.id)
                                    .with_restore_focus_slot(FOCUS_SLOT_DELETE_REPO),
                                );
                            }
                        });
                    });
                    },
                );
            });
            });
        });

    actions
}
