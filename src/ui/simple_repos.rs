use std::path::PathBuf;

use egui::{Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Stroke, Ui};
use uuid::Uuid;

use crate::compiler::render_agents_md;
use crate::model::{RepoProfile, RepoVar};
use crate::presets;
use crate::storage::AppData;

use super::motion::{
    DURATION_FAST, animated_disclosure, entrance_progress, transition_progress, with_slide_fade,
};
use super::rich_editor::{RichEditorConfig, is_multiline_or_block_markdown, rich_text_editor};
use super::theme::ThemeTokens;
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, claim_focus_slot, claim_form_entry_focus,
    consume_escape_in_workspace, enhance_standard_focus, pill_chip, request_focus_slot,
    request_form_entry_focus, right_aligned_horizontal, section_card,
};

const FOCUS_SLOT_REPO_NAME: &str = "repos_name_input";
const FOCUS_SLOT_DELETE_REPO: &str = "repos_delete_btn";
const FOCUS_SLOT_DELETE_REPO_CANCEL: &str = "repos_delete_cancel_btn";

#[derive(Default)]
pub struct SimpleReposState {
    pub selected_repo_id: Option<Uuid>,
    pub advanced_open: bool,
    pub new_stack_tag: String,
    pub new_sensitive_path: String,
    pub new_var_key: String,
    pub new_var_value: String,
    pub confirm_delete: bool,
    confirm_delete_gen: u64,
}

impl SimpleReposState {
    pub fn with_selected(selected_repo_id: Option<Uuid>) -> Self {
        Self {
            selected_repo_id,
            ..Default::default()
        }
    }
}

pub struct SimpleReposActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub burst: Option<(Pos2, Vec<Color32>)>,
    pub copy_text: Option<String>,
    pub back_to_pr: bool,
}

impl SimpleReposActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            burst: None,
            copy_text: None,
            back_to_pr: false,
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
        state.confirm_delete = false;
    }

    if state.confirm_delete && consume_escape_in_workspace(ui) {
        state.confirm_delete = false;
        request_focus_slot(ui.ctx(), FOCUS_SLOT_DELETE_REPO);
    }

    // Header: My Repos + + Add Repo + <- Back to PR
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("My Repos")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        right_aligned_horizontal(ui, "repos_header_actions", |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if ui
                .add(
                    StyledButton::new(tokens, "+ Add Repo", ButtonTone::Primary)
                        .font_size(12.0)
                        .strong()
                        .corner_radius(8)
                        .min_size(egui::vec2(105.0, 32.0)),
                )
                .clicked()
            {
                let id = Uuid::new_v4();
                data.repos.push(RepoProfile {
                    id,
                    name: "new-repo".to_string(),
                    slug: format!("new-repo-{}", &id.to_string()[..5]),
                    default_base_branch: String::new(),
                    default_template_id: data.templates.first().map(|t| t.id),
                    ..Default::default()
                });
                state.selected_repo_id = Some(id);
                state.confirm_delete = false;
                request_focus_slot(ui.ctx(), FOCUS_SLOT_REPO_NAME);
                actions.dirty = true;
                actions.toast = Some(("Added new repo".to_string(), tokens.accent_mint));
            }

            if ui
                .add(
                    StyledButton::new(tokens, "<- Back to PR", ButtonTone::Secondary)
                        .font_size(12.0)
                        .corner_radius(8)
                        .min_size(egui::vec2(110.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
            }
        });
    });

    ui.add_space(10.0);

    // Clean pill strip of your repos
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(7.0, 7.0);
            for repo in &data.repos {
                let active = state.selected_repo_id == Some(repo.id);
                if ui
                    .add(
                        StyledButton::new(tokens, &repo.name, ButtonTone::Secondary)
                            .font_size(12.5)
                            .strong()
                            .selected(active)
                            .corner_radius(16),
                    )
                    .clicked()
                {
                    state.selected_repo_id = Some(repo.id);
                    state.confirm_delete = false;
                }
            }
        });
    });

    ui.add_space(10.0);

    let Some(sel_id) = state.selected_repo_id else {
        return actions;
    };
    let can_delete_repo = data.repos.len() > 1;
    let mut delete_now = false;
    let mut restore_samples_now = false;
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
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Repository Settings")
                            .size(15.0)
                            .strong()
                            .color(tokens.text_primary),
                    );
                    if repo.is_sample {
                        badge_pill(ui, "SAMPLE", tokens.accent_amber);
                    }
                });

                ui.add_space(12.0);

                // Row 1: Repo Name + Default Template
                ui.columns(2, |cols| {
                    let name_lbl = cols[0].label(
                        RichText::new("Repo Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[0].add_space(3.0);
                    let name_resp = cols[0]
                        .add(
                            egui::TextEdit::singleline(&mut repo.name)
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

                    let tpl_lbl = cols[1].label(
                        RichText::new("Default Template")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[1].add_space(3.0);
                    let tpl_name = repo
                        .default_template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id))
                        .map(|t| t.name.as_str())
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
                                if ui
                                    .selectable_value(
                                        &mut repo.default_template_id,
                                        Some(t.id),
                                        &t.name,
                                    )
                                    .changed()
                                {
                                    actions.dirty = true;
                                }
                            }
                        })
                        .response
                        .labelled_by(tpl_lbl.id);
                    enhance_standard_focus(&cols[1], &combo_resp, 6, tokens);
                });

                ui.add_space(14.0);

                // Row 2: Verification Guidance (Optional · Plain English) + 1-click chips
                ui.label(
                    RichText::new("Verification Guidance (Optional · Plain English)")
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Tell the agent what to verify in plain English, or leave blank and let it auto-detect from the repo.",
                    )
                    .size(11.5)
                    .color(tokens.text_muted),
                );
                ui.add_space(5.0);
                if rich_text_editor(
                    ui,
                    tokens,
                    ("repo_verification_notes", repo.id),
                    &mut repo.verification_notes,
                    RichEditorConfig::new(
                        "e.g. Run unit tests, check lint & types, verify migrations...",
                        4,
                    )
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

                ui.add_space(14.0);

                // Row 3: Project Guidelines (Optional · Plain English)
                ui.label(
                    RichText::new("Project Guidelines (Optional · Plain English)")
                        .size(12.0)
                        .strong()
                        .color(tokens.text_secondary),
                );
                ui.add_space(4.0);
                if rich_text_editor(
                    ui,
                    tokens,
                    ("repo_conventions", repo.id),
                    &mut repo.conventions,
                    RichEditorConfig::new(
                        "Coding conventions, error-handling rules, things to always double-check...",
                        4,
                    )
                    .with_accessible_label("Project Guidelines"),
                )
                .changed
                {
                    actions.dirty = true;
                }

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(8.0);

                // Collapsible Advanced Options & Export AGENTS.md (collapsed by default)
                let arrow = if state.advanced_open { "^" } else { "v" };
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("Advanced Options & Export AGENTS.md {arrow}"),
                            ButtonTone::Ghost,
                        )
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

                    // Local Folder (optional — for Save AGENTS.md...)
                    let folder_lbl = ui.label(
                        RichText::new(
                            "Local Folder (optional — lets \"Save AGENTS.md...\" write straight into the repo)",
                        )
                        .size(11.5)
                        .color(tokens.text_secondary),
                    );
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
                                    .desired_width((ui.available_width() - 96.0).max(180.0))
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
                                    .min_size(egui::vec2(86.0, 28.0)),
                            )
                            .clicked()
                            && let Some(picked) = rfd::FileDialog::new().pick_folder()
                        {
                            repo.local_path = Some(picked);
                            actions.dirty = true;
                        }
                    });

                    ui.add_space(10.0);

                    // Remote URL & Slug
                    ui.columns(2, |cols| {
                        let url_lbl = cols[0].label(
                            RichText::new("Remote URL")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        );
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

                        let slug_lbl = cols[1].label(
                            RichText::new("Slug")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        );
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
                    let tags_lbl = ui.label(
                        RichText::new("Tech Stack Tags")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let mut remove_tag = None;
                        for (idx, tag) in repo.tech_stack.iter().enumerate() {
                            Frame::new()
                                .fill(tokens.bg_surface_elevated)
                                .stroke(Stroke::new(1.0, tokens.border_subtle))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(tag).size(11.5));
                                        if ui
                                            .add(
                                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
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
                                            .on_hover_text(format!("Remove tag {tag}"))
                                            .clicked()
                                        {
                                            remove_tag = Some(idx);
                                        }
                                    });
                                });
                        }
                        if let Some(idx) = remove_tag {
                            repo.tech_stack.remove(idx);
                            actions.dirty = true;
                        }
                        let tag_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.new_stack_tag)
                                    .hint_text("+ Add tag [Enter]")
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
                    ui.label(
                        RichText::new("Architecture Notes")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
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
                    let paths_lbl = ui.label(
                        RichText::new("Sensitive Paths")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    let mut rem_path = None;
                    for (idx, p) in repo.sensitive_paths.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                        .font_size(11.0)
                                        .text_color(tokens.text_muted)
                                        .selected_accent(tokens.accent_coral)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(20.0, 20.0))
                                        .padding(egui::vec2(4.0, 1.0))
                                        .accessible_label(format!("Remove sensitive path {p}")),
                                )
                                .on_hover_text(format!("Remove sensitive path {p}"))
                                .clicked()
                            {
                                rem_path = Some(idx);
                            }
                            ui.label(RichText::new(p).monospace().size(12.0));
                        });
                    }
                    if let Some(idx) = rem_path {
                        repo.sensitive_paths.remove(idx);
                        actions.dirty = true;
                    }
                    ui.horizontal(|ui| {
                        let path_resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut state.new_sensitive_path)
                                    .hint_text("e.g. crates/api/src/auth/ [Enter]")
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
                    ui.label(
                        RichText::new("Custom {{VARS}}")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    let mut rem_var = None;
                    for (idx, v) in repo.custom_vars.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                        .font_size(11.0)
                                        .text_color(tokens.text_muted)
                                        .selected_accent(tokens.accent_coral)
                                        .corner_radius(6)
                                        .min_size(egui::vec2(20.0, 20.0))
                                        .padding(egui::vec2(4.0, 1.0))
                                        .accessible_label(format!("Remove variable {}", v.key)),
                                )
                                .on_hover_text(format!("Remove variable {}", v.key))
                                .clicked()
                            {
                                rem_var = Some(idx);
                            }
                            ui.label(
                                RichText::new(format!("{{{{{}}}}} = {}", v.key, v.value))
                                    .monospace()
                                    .size(12.0),
                            );
                        });
                    }
                    if let Some(idx) = rem_var {
                        repo.custom_vars.remove(idx);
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
                                .hint_text("VALUE [Enter]")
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

                    // Copy AGENTS.md, Save AGENTS.md..., Restore Samples, Guarded Delete Repo
                    let tpl = repo
                        .default_template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id));

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        let copy_btn = ui.add(
                            StyledButton::new(tokens, "Copy AGENTS.md", ButtonTone::Primary)
                                .font_size(12.0)
                                .strong()
                                .corner_radius(7),
                        );
                        if copy_btn.clicked() {
                            let md = render_agents_md(repo, tpl);
                            actions.copy_text = Some(md);
                            actions.toast = Some((
                                format!("Copied AGENTS.md for {}", repo.name),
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
                            let md = render_agents_md(repo, tpl);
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
                                StyledButton::new(tokens, "Restore Samples", ButtonTone::Secondary)
                                    .font_size(12.0)
                                    .corner_radius(7),
                            )
                            .clicked()
                        {
                            restore_samples_now = true;
                        }

                        right_aligned_horizontal(ui, "repos_delete_actions", |ui| {
                            if state.confirm_delete {
                                let confirm_t = entrance_progress(
                                    ui.ctx(),
                                    egui::Id::unique((
                                        "repos_confirm_delete_enter",
                                        state.confirm_delete_gen,
                                    )),
                                    DURATION_FAST,
                                );
                                with_slide_fade(ui, confirm_t, egui::vec2(10.0, 0.0), |ui| {
                                    ui.horizontal(|ui| {
                                        let cancel_resp = ui.add(
                                            StyledButton::new(
                                                tokens,
                                                "Cancel",
                                                ButtonTone::Secondary,
                                            )
                                            .font_size(11.5)
                                            .corner_radius(7),
                                        );
                                        claim_focus_slot(
                                            ui,
                                            &cancel_resp,
                                            FOCUS_SLOT_DELETE_REPO_CANCEL,
                                        );
                                        if cancel_resp.clicked() {
                                            state.confirm_delete = false;
                                            request_focus_slot(ui.ctx(), FOCUS_SLOT_DELETE_REPO);
                                        }
                                        if ui
                                            .add(
                                                StyledButton::new(
                                                    tokens,
                                                    "Confirm Delete",
                                                    ButtonTone::SolidAccent(tokens.accent_coral),
                                                )
                                                .font_size(11.5)
                                                .strong()
                                                .corner_radius(7),
                                            )
                                            .clicked()
                                        {
                                            delete_now = true;
                                        }
                                    });
                                });
                            } else {
                                let del_resp = ui
                                    .add_enabled(
                                        can_delete_repo,
                                        StyledButton::new(
                                            tokens,
                                            "Delete Repo",
                                            ButtonTone::SoftAccent(tokens.accent_coral),
                                        )
                                        .font_size(11.5)
                                        .corner_radius(7),
                                    )
                                    .on_disabled_hover_text("At least one repo is required.");
                                claim_focus_slot(ui, &del_resp, FOCUS_SLOT_DELETE_REPO);
                                if del_resp.clicked() {
                                    state.confirm_delete = true;
                                    state.confirm_delete_gen =
                                        state.confirm_delete_gen.wrapping_add(1);
                                    request_focus_slot(ui.ctx(), FOCUS_SLOT_DELETE_REPO_CANCEL);
                                }
                            }
                        });
                    });
                    },
                );
            });
            });
        });

    if restore_samples_now {
        presets::merge_sample_presets(data);
        actions.dirty = true;
        actions.toast = Some((
            "Restored sample repos & templates".to_string(),
            tokens.accent_sky,
        ));
    }

    if delete_now && data.repos.len() > 1 {
        data.repos.retain(|r| r.id != sel_id);
        for m in &mut data.missions {
            if m.repo_id == Some(sel_id) {
                m.repo_id = None;
            }
        }
        state.selected_repo_id = data.repos.first().map(|r| r.id);
        state.confirm_delete = false;
        request_form_entry_focus(ui.ctx());
        actions.dirty = true;
        actions.toast = Some(("Deleted repo".to_string(), tokens.accent_coral));
    }

    actions
}
