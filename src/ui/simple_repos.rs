use std::path::PathBuf;

use egui::{Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Stroke, Ui};
use uuid::Uuid;

use crate::compiler::render_agents_md;
use crate::model::{RepoProfile, RepoVar};
use crate::presets;
use crate::storage::AppData;

use super::rich_editor::{RichEditorConfig, is_multiline_or_block_markdown, rich_text_editor};
use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{badge_pill, pill_chip, section_card};

#[derive(Default)]
pub struct SimpleReposState {
    pub selected_repo_id: Option<Uuid>,
    pub advanced_open: bool,
    pub new_stack_tag: String,
    pub new_sensitive_path: String,
    pub new_var_key: String,
    pub new_var_value: String,
    pub confirm_delete: bool,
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

    // Header: My Repos + + Add Repo + <- Back to PR
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("My Repos")
                .size(20.0)
                .family(super::theme::semibold_family())
                .color(tokens.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("<- Back to PR")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    )
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(egui::vec2(110.0, 32.0)),
                )
                .clicked()
            {
                actions.back_to_pr = true;
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("+ Add Repo")
                            .size(12.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(tokens.accent_primary)
                    .corner_radius(CornerRadius::same(8))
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
                actions.dirty = true;
                actions.toast = Some(("Added new repo".to_string(), tokens.accent_mint));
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
                let fill = if active {
                    color_with_alpha(tokens.accent_primary, 38)
                } else {
                    tokens.bg_surface_elevated
                };
                let stroke = if active {
                    Stroke::new(1.3, tokens.accent_primary)
                } else {
                    Stroke::new(1.0, tokens.border_subtle)
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(&repo.name)
                                .size(12.5)
                                .strong()
                                .color(if active {
                                    tokens.text_primary
                                } else {
                                    tokens.text_secondary
                                }),
                        )
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(16)),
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

    ScrollArea::vertical()
        .id_salt("simple_repos_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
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
                    cols[0].label(
                        RichText::new("Repo Name")
                            .size(12.0)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    cols[0].add_space(3.0);
                    if cols[0]
                        .add(
                            egui::TextEdit::singleline(&mut repo.name)
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 7)),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }

                    cols[1].label(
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
                    egui::ComboBox::from_id_salt("simple_repo_default_tpl")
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
                        });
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
                        egui::Button::new(
                            RichText::new(format!("Advanced Options & Export AGENTS.md {arrow}"))
                                .size(12.0)
                                .strong()
                                .color(tokens.text_secondary),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE),
                    )
                    .clicked()
                {
                    state.advanced_open = !state.advanced_open;
                }

                if state.advanced_open {
                    ui.add_space(10.0);

                    // Local Folder (optional — for Save AGENTS.md...)
                    ui.label(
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
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut path_str)
                                    .hint_text("/path/to/local/checkout")
                                    .desired_width((ui.available_width() - 96.0).max(180.0))
                                    .margin(Margin::symmetric(10, 6)),
                            )
                            .changed()
                        {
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
                                egui::Button::new(RichText::new("Browse...").size(12.0))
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
                        cols[0].label(
                            RichText::new("Remote URL")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        );
                        if cols[0]
                            .add(
                                egui::TextEdit::singleline(&mut repo.remote_url)
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            actions.dirty = true;
                        }

                        cols[1].label(
                            RichText::new("Slug")
                                .size(11.5)
                                .color(tokens.text_secondary),
                        );
                        if cols[1]
                            .add(
                                egui::TextEdit::singleline(&mut repo.slug)
                                    .desired_width(f32::INFINITY),
                            )
                            .changed()
                        {
                            actions.dirty = true;
                        }
                    });

                    ui.add_space(10.0);

                    // Tech Stack Tags
                    ui.label(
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
                                        if ui.small_button("×").clicked() {
                                            remove_tag = Some(idx);
                                        }
                                    });
                                });
                        }
                        if let Some(idx) = remove_tag {
                            repo.tech_stack.remove(idx);
                            actions.dirty = true;
                        }
                        let tag_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.new_stack_tag)
                                .hint_text("+ Add tag [Enter]")
                                .desired_width(130.0),
                        );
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
                    ui.label(
                        RichText::new("Sensitive Paths")
                            .size(11.5)
                            .color(tokens.text_secondary),
                    );
                    let mut rem_path = None;
                    for (idx, p) in repo.sensitive_paths.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("×").clicked() {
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
                        let path_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.new_sensitive_path)
                                .hint_text("e.g. crates/api/src/auth/ [Enter]")
                                .desired_width(240.0),
                        );
                        let enter_path = path_resp.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("+ Add path").clicked() || enter_path {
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
                            if ui.small_button("×").clicked() {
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
                        ui.add(
                            egui::TextEdit::singleline(&mut state.new_var_key)
                                .hint_text("KEY")
                                .desired_width(120.0),
                        );
                        ui.label("=");
                        let val_resp = ui.add(
                            egui::TextEdit::singleline(&mut state.new_var_value)
                                .hint_text("VALUE [Enter]")
                                .desired_width(180.0),
                        );
                        let enter_var =
                            val_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("+ Add var").clicked() || enter_var {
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
                            egui::Button::new(
                                RichText::new("Copy AGENTS.md")
                                    .size(12.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(tokens.accent_primary)
                            .corner_radius(CornerRadius::same(7)),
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
                                egui::Button::new(RichText::new("Save AGENTS.md...").size(12.0))
                                    .fill(tokens.bg_surface_elevated)
                                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                                    .corner_radius(CornerRadius::same(7)),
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
                                egui::Button::new(RichText::new("Restore Samples").size(12.0))
                                    .fill(tokens.bg_surface_elevated)
                                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                                    .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            restore_samples_now = true;
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if state.confirm_delete {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Confirm Delete")
                                                .size(11.5)
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(tokens.accent_coral)
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .clicked()
                                {
                                    delete_now = true;
                                }
                                if ui.small_button("Cancel").clicked() {
                                    state.confirm_delete = false;
                                }
                            } else if ui
                                .add_enabled(
                                    can_delete_repo,
                                    egui::Button::new(
                                        RichText::new("Delete Repo")
                                            .size(11.5)
                                            .color(tokens.accent_coral),
                                    )
                                    .fill(color_with_alpha(tokens.accent_coral, 20))
                                    .stroke(Stroke::new(
                                        1.0,
                                        color_with_alpha(tokens.accent_coral, 95),
                                    ))
                                    .corner_radius(CornerRadius::same(7)),
                                )
                                .on_disabled_hover_text("At least one repo is required.")
                                .clicked()
                            {
                                state.confirm_delete = true;
                            }
                        });
                    });
                }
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
        actions.dirty = true;
        actions.toast = Some(("Deleted repo".to_string(), tokens.accent_coral));
    }

    actions
}
