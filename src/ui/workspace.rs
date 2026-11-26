use std::collections::BTreeMap;
use std::path::PathBuf;

use egui::{Color32, CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Stroke, Ui};
use uuid::Uuid;

use crate::compiler::render_agents_md;
use crate::fuzzy::fuzzy_match;
use crate::git_probe::GitStatus;
use crate::model::{
    ActiveTab, FocusChip, ModelHint, OrchestrationTemplate, RepoProfile, RepoVar, StageKind,
    SubagentBlueprint, SubagentStep,
};
use crate::presets;
use crate::storage::AppData;

use super::squad_editor::{SquadEditorState, render_squad_editor};
use super::theme::{ThemeTokens, color_with_alpha, parse_hex_color};
use super::widgets::{accent_card, badge_pill, pill_chip, section_card, stage_color, stage_pill};

const BP_SWATCHES: &[(&str, &str)] = &[
    ("Violet", "#7C5CFF"),
    ("Sky", "#38BDF8"),
    ("Mint", "#22D399"),
    ("Amber", "#F59E0B"),
    ("Coral", "#FB7185"),
    ("Slate", "#9CA3B5"),
];

#[derive(Default)]
pub struct WorkspaceState {
    pub new_extra_check: String,
    pub new_stack_tag: String,
    pub new_sensitive_path: String,
    pub new_var_key: String,
    pub new_var_value: String,
    pub selected_repo_id: Option<Uuid>,
    pub selected_template_id: Option<Uuid>,
    pub selected_blueprint_id: Option<Uuid>,
    pub blueprint_search: String,
    pub squad_editor: SquadEditorState,
}

pub struct WorkspaceActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub burst: Option<(Pos2, Vec<Color32>)>,
    pub copy_text: Option<String>,
    pub request_git_probe: Option<(Uuid, PathBuf)>,
    pub create_first_mission: bool,
    pub switch_tab: Option<ActiveTab>,
}

impl WorkspaceActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            burst: None,
            copy_text: None,
            request_git_probe: None,
            create_first_mission: false,
            switch_tab: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_workspace(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    active_tab: ActiveTab,
    data: &mut AppData,
    selected_mission_id: &mut Option<Uuid>,
    chips_catalog: &[FocusChip],
    git_status_cache: &BTreeMap<Uuid, GitStatus>,
    git_probe_pending: bool,
    state: &mut WorkspaceState,
) -> WorkspaceActions {
    match active_tab {
        ActiveTab::Missions => render_missions_view(
            ui,
            tokens,
            data,
            *selected_mission_id,
            chips_catalog,
            git_status_cache,
            git_probe_pending,
            state,
        ),
        ActiveTab::Repos => render_repos_view(ui, tokens, data, state),
        ActiveTab::Squads => {
            let sq_actions = render_squad_editor(
                ui,
                tokens,
                &mut data.templates,
                &mut state.selected_template_id,
                &data.blueprints,
                &mut state.squad_editor,
            );
            let mut out = WorkspaceActions::empty();
            out.dirty = sq_actions.dirty;
            out.toast = sq_actions.toast;
            out
        }
        ActiveTab::Blueprints => render_blueprints_view(ui, tokens, data, state),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_missions_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    selected_mission_id: Option<Uuid>,
    chips_catalog: &[FocusChip],
    git_status_cache: &BTreeMap<Uuid, GitStatus>,
    git_probe_pending: bool,
    state: &mut WorkspaceState,
) -> WorkspaceActions {
    let mut actions = WorkspaceActions::empty();

    let Some(mission_id) = selected_mission_id else {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(420.0, 0.0),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    section_card(ui, tokens, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No PR Mission Selected")
                                    .size(16.0)
                                    .strong()
                                    .color(tokens.text_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Capture a PR URL, #number, or branch on the left rail — or spin up your first mission below.")
                                    .size(12.5)
                                    .color(tokens.text_secondary),
                            );
                            ui.add_space(12.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("+ Create First PR Mission")
                                            .size(13.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(tokens.accent_primary)
                                    .corner_radius(CornerRadius::same(8)),
                                )
                                .clicked()
                            {
                                actions.create_first_mission = true;
                            }
                        });
                    });
                },
            );
        });
        return actions;
    };

    let Some(m_idx) = data.missions.iter().position(|m| m.id == mission_id) else {
        return actions;
    };

    let repos_snapshot = data.repos.clone();
    let templates_snapshot = data.templates.clone();

    let mut save_custom_squad: Option<(Uuid, Vec<Uuid>)> = None;

    ScrollArea::vertical()
        .id_salt("missions_workspace_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mission = &mut data.missions[m_idx];

            // 1. Mission Header Card
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("MISSION TARGET")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Remix Squad ->")
                                        .size(11.5)
                                        .color(tokens.accent_primary),
                                )
                                .fill(color_with_alpha(tokens.accent_primary, 24))
                                .stroke(Stroke::new(
                                    1.0,
                                    color_with_alpha(tokens.accent_primary, 95),
                                ))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            state.selected_template_id = mission.template_id;
                            actions.switch_tab = Some(ActiveTab::Squads);
                        }

                        if let Some(tpl_id) = mission.template_id
                            && ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Save as New Squad")
                                            .size(11.5)
                                            .color(tokens.accent_mint),
                                    )
                                    .fill(color_with_alpha(tokens.accent_mint, 22))
                                    .stroke(Stroke::new(
                                        1.0,
                                        color_with_alpha(tokens.accent_mint, 95),
                                    ))
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .on_hover_text(
                                    "Clone active squad (excluding muted steps) into a reusable template",
                                )
                                .clicked()
                        {
                            save_custom_squad =
                                Some((tpl_id, mission.disabled_step_ids.clone()));
                        }
                    });
                });

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Title:").size(12.0).color(tokens.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut mission.title)
                                .hint_text("PR title or mission summary...")
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });

                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("PR:").size(12.0).color(tokens.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut mission.pr_ref)
                                .hint_text("#418")
                                .desired_width(72.0),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }

                    ui.label(
                        RichText::new("Branch:")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut mission.branch)
                                .hint_text("feat/my-branch")
                                .desired_width(235.0),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }

                    ui.label(RichText::new("Base:").size(12.0).color(tokens.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut mission.base_branch)
                                .hint_text("main")
                                .desired_width(82.0),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });

                ui.add_space(4.0);

                // Repo selector, Squad template selector, and Git probe
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Repo:").size(12.0).color(tokens.text_secondary));
                    let current_repo = mission
                        .repo_id
                        .and_then(|id| repos_snapshot.iter().find(|r| r.id == id));
                    let repo_label = current_repo
                        .map(|r| r.name.as_str())
                        .unwrap_or("Select Repo...");

                    egui::ComboBox::from_id_salt("mission_repo_combo")
                        .selected_text(repo_label)
                        .width(165.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(&mut mission.repo_id, None, "None (Generic)")
                                .changed()
                            {
                                actions.dirty = true;
                            }
                            for r in &repos_snapshot {
                                if ui
                                    .selectable_value(&mut mission.repo_id, Some(r.id), &r.name)
                                    .changed()
                                {
                                    if mission.base_branch.trim().is_empty() {
                                        mission.base_branch = r.default_base_branch.clone();
                                    }
                                    if mission.template_id.is_none() {
                                        mission.template_id = r.default_template_id;
                                    }
                                    actions.dirty = true;
                                }
                            }
                        });

                    ui.label(RichText::new("Squad:").size(12.0).color(tokens.text_secondary));
                    let tpl_label = mission
                        .template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id))
                        .map(|t| t.name.as_str())
                        .unwrap_or("Select Squad...");

                    egui::ComboBox::from_id_salt("mission_tpl_combo")
                        .selected_text(tpl_label)
                        .width(195.0)
                        .show_ui(ui, |ui| {
                            for t in &templates_snapshot {
                                if ui
                                    .selectable_value(&mut mission.template_id, Some(t.id), &t.name)
                                    .changed()
                                {
                                    mission.disabled_step_ids.clear();
                                    actions.dirty = true;
                                }
                            }
                        });

                    // Git probe button when repo has local_path
                    if let Some(r) = current_repo
                        && let Some(local_path) = &r.local_path
                    {
                        let btn_label = if git_probe_pending {
                            "Probing..."
                        } else {
                            "Refresh Git"
                        };
                        if ui
                            .add_enabled(
                                !git_probe_pending,
                                egui::Button::new(
                                    RichText::new(btn_label).size(11.5).color(tokens.accent_sky),
                                )
                                .fill(color_with_alpha(tokens.accent_sky, 22))
                                .stroke(Stroke::new(
                                    1.0,
                                    color_with_alpha(tokens.accent_sky, 95),
                                ))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .on_hover_text(format!("Probe {}", local_path.display()))
                            .clicked()
                        {
                            actions.request_git_probe = Some((mission.id, local_path.clone()));
                        }

                        if let Some(status) = git_status_cache.get(&r.id) {
                            if let Some(dirty) = status.dirty_files {
                                let dirty_text = if dirty == 0 {
                                    "clean".to_string()
                                } else {
                                    format!("{dirty} dirty")
                                };
                                let dirty_color = if dirty == 0 {
                                    tokens.accent_mint
                                } else {
                                    tokens.accent_amber
                                };
                                badge_pill(ui, &dirty_text, dirty_color);
                            }
                            if let Some((ahead, behind)) = status.ahead_behind {
                                badge_pill(
                                    ui,
                                    &format!("+{ahead}/-{behind}"),
                                    tokens.text_secondary,
                                );
                            }
                        }
                    }
                });
            });

            ui.add_space(8.0);

            // 2. ADHD Focus Chips Card
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ADHD FOCUS CHIPS")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge_pill(
                            ui,
                            &format!("{} active", mission.active_chip_ids.len()),
                            tokens.accent_primary,
                        );
                    });
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for chip in chips_catalog {
                        let is_active = mission.active_chip_ids.contains(&chip.id);
                        if pill_chip(ui, tokens, &chip.label, is_active, tokens.accent_primary)
                            .clicked()
                        {
                            if is_active {
                                mission.active_chip_ids.retain(|id| id != &chip.id);
                            } else {
                                mission.active_chip_ids.push(chip.id.clone());
                            }
                            actions.dirty = true;
                        }
                    }
                });
            });

            ui.add_space(8.0);

            // 3. PR-Specific Extra Checks & Notes Card
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("PR-SPECIFIC CHECKS & NOTES")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge_pill(
                            ui,
                            &format!("{} check(s)", mission.extra_checks.len()),
                            tokens.accent_mint,
                        );
                    });
                });

                ui.add_space(6.0);

                let check_edit = egui::TextEdit::singleline(&mut state.new_extra_check)
                    .hint_text("+ Add PR-specific check to verify/test/write... [Enter]")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(9, 6));
                let resp = ui.add(check_edit);
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        ui.is_enabled(),
                        "Add Extra Check",
                    )
                });
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let trimmed = state.new_extra_check.trim().to_string();
                    if !trimmed.is_empty() {
                        mission.extra_checks.push(trimmed);
                        state.new_extra_check.clear();
                        actions.dirty = true;
                        resp.request_focus();
                    }
                }

                if !mission.extra_checks.is_empty() {
                    ui.add_space(4.0);
                    let mut remove_idx = None;
                    for (idx, check) in mission.extra_checks.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("x")
                                            .size(10.5)
                                            .color(tokens.accent_coral),
                                    )
                                    .fill(tokens.bg_input)
                                    .stroke(Stroke::new(0.8, tokens.border_subtle))
                                    .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                            ui.label(
                                RichText::new(check)
                                    .size(12.0)
                                    .color(tokens.text_primary),
                            );
                        });
                    }
                    if let Some(idx) = remove_idx {
                        mission.extra_checks.remove(idx);
                        actions.dirty = true;
                    }
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Context Notes")
                        .size(11.5)
                        .color(tokens.text_secondary),
                );
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut mission.notes)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .hint_text("PR background, tricky constraints, or areas to focus..."),
                    )
                    .changed()
                {
                    actions.dirty = true;
                }
            });

            ui.add_space(8.0);

            // 4. Interactive Squad Pipeline Preview
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SQUAD PIPELINE (1-CLICK MUTE/ACTIVE PER PR)")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                });
                ui.add_space(6.0);

                let Some(tpl) = mission
                    .template_id
                    .and_then(|id| templates_snapshot.iter().find(|t| t.id == id))
                else {
                    ui.label(
                        RichText::new("Select a Squad Template above to inspect and customize waves.")
                            .size(12.0)
                            .color(tokens.text_muted),
                    );
                    return;
                };

                let mut waves: BTreeMap<u8, Vec<&SubagentStep>> = BTreeMap::new();
                for step in &tpl.steps {
                    waves.entry(step.wave).or_default().push(step);
                }

                for (wave_num, steps) in waves {
                    let stage = steps[0].stage_kind;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Wave {wave_num}"))
                                .size(12.0)
                                .strong()
                                .color(tokens.text_primary),
                        );
                        stage_pill(ui, tokens, stage);
                    });
                    ui.add_space(4.0);

                    for step in steps {
                        let is_muted = mission.disabled_step_ids.contains(&step.id);
                        let accent = parse_hex_color(&step.accent_hex)
                            .unwrap_or_else(|| stage_color(tokens, step.stage_kind));
                        let badge = if step.badge_code.trim().is_empty() {
                            "STEP"
                        } else {
                            step.badge_code.trim()
                        };

                        accent_card(ui, tokens, accent, is_muted, |ui| {
                            ui.horizontal(|ui| {
                                badge_pill(
                                    ui,
                                    badge,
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
                                    RichText::new(format!(
                                        "{} | {} | {}",
                                        step.role,
                                        step.model_hint.label(),
                                        if step.can_edit_files { "Edit" } else { "Read-Only" }
                                    ))
                                    .size(11.0)
                                    .color(tokens.text_muted),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let toggle_label = if is_muted { "Muted" } else { "Active" };
                                        let toggle_col = if is_muted {
                                            tokens.text_muted
                                        } else {
                                            tokens.accent_mint
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(toggle_label)
                                                        .size(11.0)
                                                        .strong()
                                                        .color(toggle_col),
                                                )
                                                .fill(color_with_alpha(toggle_col, 24))
                                                .stroke(Stroke::new(
                                                    1.0,
                                                    color_with_alpha(toggle_col, 110),
                                                ))
                                                .corner_radius(CornerRadius::same(12)),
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
                        });
                        ui.add_space(4.0);
                    }
                }
            });
        });

    if let Some((tpl_id, muted_ids)) = save_custom_squad
        && let Some(orig) = data.templates.iter().find(|t| t.id == tpl_id).cloned()
    {
        let new_id = Uuid::new_v4();
        let active_steps: Vec<SubagentStep> = orig
            .steps
            .into_iter()
            .filter(|s| !muted_ids.contains(&s.id))
            .map(|mut s| {
                s.id = Uuid::new_v4();
                s
            })
            .collect();
        let new_name = format!("{} (Custom)", orig.name);
        let new_tpl = OrchestrationTemplate {
            id: new_id,
            name: new_name.clone(),
            slug: format!("{}-custom-{}", orig.slug, &new_id.to_string()[..4]),
            description: orig.description,
            category: orig.category,
            orchestrator_system_directive: orig.orchestrator_system_directive,
            steps: active_steps,
            final_output_contract: orig.final_output_contract,
            is_sample: false,
        };
        data.templates.push(new_tpl);
        data.missions[m_idx].template_id = Some(new_id);
        data.missions[m_idx].disabled_step_ids.clear();
        state.selected_template_id = Some(new_id);
        actions.dirty = true;
        actions.toast = Some((format!("Saved squad '{new_name}'"), tokens.accent_mint));
    }

    actions
}

fn render_repos_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    state: &mut WorkspaceState,
) -> WorkspaceActions {
    let mut actions = WorkspaceActions::empty();

    if state
        .selected_repo_id
        .and_then(|id| data.repos.iter().find(|r| r.id == id))
        .is_none()
    {
        state.selected_repo_id = data.repos.first().map(|r| r.id);
    }

    // Repo selector bar
    section_card(ui, tokens, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for repo in &data.repos {
                let active = state.selected_repo_id == Some(repo.id);
                let fill = if active {
                    color_with_alpha(tokens.accent_primary, 42)
                } else {
                    tokens.bg_surface_elevated
                };
                let stroke = if active {
                    Stroke::new(1.2, tokens.accent_primary)
                } else {
                    Stroke::new(1.0, tokens.border_subtle)
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(&repo.name).size(12.0).color(if active {
                            tokens.text_primary
                        } else {
                            tokens.text_secondary
                        }))
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(14)),
                    )
                    .clicked()
                {
                    state.selected_repo_id = Some(repo.id);
                }
            }

            ui.separator();

            if ui
                .add(
                    egui::Button::new(
                        RichText::new("+ New Repo")
                            .size(12.0)
                            .strong()
                            .color(tokens.accent_mint),
                    )
                    .fill(color_with_alpha(tokens.accent_mint, 28))
                    .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_mint, 110)))
                    .corner_radius(CornerRadius::same(14)),
                )
                .clicked()
            {
                let id = Uuid::new_v4();
                data.repos.push(RepoProfile {
                    id,
                    name: "new-service-repo".to_string(),
                    slug: format!("new-repo-{}", &id.to_string()[..5]),
                    default_base_branch: "main".to_string(),
                    default_template_id: data.templates.first().map(|t| t.id),
                    ..Default::default()
                });
                state.selected_repo_id = Some(id);
                actions.dirty = true;
                actions.toast = Some(("Created new repository profile".to_string(), tokens.accent_mint));
            }

            if ui
                .button(RichText::new("Restore Samples").size(12.0))
                .clicked()
            {
                presets::merge_sample_presets(data);
                actions.dirty = true;
                actions.toast = Some(("Restored sample presets".to_string(), tokens.accent_sky));
            }
        });
    });

    ui.add_space(8.0);

    let Some(sel_id) = state.selected_repo_id else {
        return actions;
    };
    let can_delete_repo = data.repos.len() > 1;
    let mut delete_current_repo = false;
    let templates_snapshot = data.templates.clone();
    let Some(repo_idx) = data.repos.iter().position(|r| r.id == sel_id) else {
        return actions;
    };
    let repo = &mut data.repos[repo_idx];

    ScrollArea::vertical()
        .id_salt("repos_workspace_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Basics card
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("REPOSITORY PROFILE")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                    if repo.is_sample {
                        badge_pill(ui, "SAMPLE", tokens.accent_amber);
                        if ui
                            .small_button("Dismiss badge")
                            .clicked()
                        {
                            repo.is_sample = false;
                            actions.dirty = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                can_delete_repo,
                                egui::Button::new(
                                    RichText::new("Delete Repo")
                                        .size(11.5)
                                        .color(tokens.accent_coral),
                                )
                                .fill(color_with_alpha(tokens.accent_coral, 22))
                                .stroke(Stroke::new(
                                    1.0,
                                    color_with_alpha(tokens.accent_coral, 95),
                                )),
                            )
                            .on_disabled_hover_text("At least one repository profile is required.")
                            .clicked()
                        {
                            delete_current_repo = true;
                        }
                    });
                });

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Name:").size(12.0).color(tokens.text_secondary));
                    if ui
                        .add(egui::TextEdit::singleline(&mut repo.name).desired_width(180.0))
                        .changed()
                    {
                        actions.dirty = true;
                    }
                    ui.label(RichText::new("Slug:").size(12.0).color(tokens.text_secondary));
                    if ui
                        .add(egui::TextEdit::singleline(&mut repo.slug).desired_width(160.0))
                        .changed()
                    {
                        actions.dirty = true;
                    }
                    ui.label(
                        RichText::new("Default Base:")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut repo.default_base_branch)
                                .desired_width(90.0),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Remote URL:")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut repo.remote_url)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Default Squad:")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    );
                    let tpl_name = repo
                        .default_template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id))
                        .map(|t| t.name.as_str())
                        .unwrap_or("None");
                    egui::ComboBox::from_id_salt("repo_default_tpl")
                        .selected_text(tpl_name)
                        .width(220.0)
                        .show_ui(ui, |ui| {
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

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Local Path:")
                            .size(12.0)
                            .color(tokens.text_secondary),
                    );
                    let mut path_str = repo
                        .local_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut path_str)
                                .hint_text("/path/to/local/checkout")
                                .desired_width(300.0),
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
                    if ui.button("Browse...").clicked()
                        && let Some(picked) = rfd::FileDialog::new().pick_folder()
                    {
                        repo.local_path = Some(picked);
                        actions.dirty = true;
                    }
                });
            });

            ui.add_space(8.0);

            // Stack Tags
            section_card(ui, tokens, |ui| {
                ui.label(
                    RichText::new("TECH STACK TAGS")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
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
                                    if ui.small_button("x").clicked() {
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
            });

            ui.add_space(8.0);

            // Verification Guidance (Optional · Plain English)
            section_card(ui, tokens, |ui| {
                ui.label(
                    RichText::new("VERIFICATION GUIDANCE (OPTIONAL · PLAIN ENGLISH)")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
                );
                ui.add_space(3.0);
                ui.label(
                    RichText::new("Write what to check in plain English — or leave blank and let the agent figure out the commands from the repo.")
                        .size(11.5)
                        .color(tokens.text_muted),
                );
                ui.add_space(6.0);
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut repo.verification_notes)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .hint_text("e.g. Run unit tests, check lint & types, verify migrations... (optional)"),
                    )
                    .changed()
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
                            } else {
                                repo.verification_notes = format!("{trimmed}; {phrase}");
                            }
                            actions.dirty = true;
                        }
                    }
                });
            });

            ui.add_space(8.0);

            // Conventions & Architecture Notes
            section_card(ui, tokens, |ui| {
                ui.label(
                    RichText::new("CONVENTIONS & ARCHITECTURE")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Conventions")
                        .size(11.5)
                        .color(tokens.text_secondary),
                );
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut repo.conventions)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    actions.dirty = true;
                }
                ui.label(
                    RichText::new("Architecture Notes")
                        .size(11.5)
                        .color(tokens.text_secondary),
                );
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut repo.architecture_notes)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    actions.dirty = true;
                }
            });

            ui.add_space(8.0);

            // Sensitive Paths & Custom Variables
            section_card(ui, tokens, |ui| {
                ui.label(
                    RichText::new("SENSITIVE PATHS & CUSTOM {{VARS}}")
                        .size(11.0)
                        .strong()
                        .color(tokens.text_muted),
                );
                ui.add_space(6.0);

                let mut rem_path = None;
                for (idx, p) in repo.sensitive_paths.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("x").clicked() {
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
                            .desired_width(250.0),
                    );
                    let enter_path =
                        path_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("+ Add path").clicked() || enter_path {
                        let p = state.new_sensitive_path.trim().to_string();
                        if !p.is_empty() {
                            repo.sensitive_paths.push(p);
                            state.new_sensitive_path.clear();
                            actions.dirty = true;
                            if enter_path {
                                path_resp.request_focus();
                            }
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                let mut rem_var = None;
                for (idx, v) in repo.custom_vars.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("x").clicked() {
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
                            .desired_width(130.0),
                    );
                    ui.label("=");
                    let val_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.new_var_value)
                            .hint_text("VALUE [Enter]")
                            .desired_width(200.0),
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
            });

            ui.add_space(8.0);

            // Repo Kit Actions (AGENTS.md)
            section_card(ui, tokens, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("REPO KIT EXPORT")
                            .size(11.0)
                            .strong()
                            .color(tokens.text_muted),
                    );
                    ui.add_space(8.0);

                    let tpl = repo
                        .default_template_id
                        .and_then(|id| templates_snapshot.iter().find(|t| t.id == id));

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
                });
            });
        });

    if delete_current_repo && data.repos.len() > 1 {
        data.repos.retain(|r| r.id != sel_id);
        for m in &mut data.missions {
            if m.repo_id == Some(sel_id) {
                m.repo_id = None;
            }
        }
        state.selected_repo_id = data.repos.first().map(|r| r.id);
        actions.dirty = true;
        actions.toast = Some(("Deleted repository profile".to_string(), tokens.accent_coral));
    }

    actions
}

fn render_blueprints_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    state: &mut WorkspaceState,
) -> WorkspaceActions {
    let mut actions = WorkspaceActions::empty();

    if state
        .selected_blueprint_id
        .and_then(|id| data.blueprints.iter().find(|b| b.id == id))
        .is_none()
    {
        state.selected_blueprint_id = data.blueprints.first().map(|b| b.id);
    }

    if state
        .selected_template_id
        .and_then(|id| data.templates.iter().find(|t| t.id == id))
        .is_none()
    {
        state.selected_template_id = data.templates.first().map(|t| t.id);
    }

    // Header / Search bar
    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("SUBAGENT BLUEPRINTS")
                    .size(11.0)
                    .strong()
                    .color(tokens.text_muted),
            );
            ui.add(
                egui::TextEdit::singleline(&mut state.blueprint_search)
                    .hint_text("Fuzzy search blueprints...")
                    .desired_width(240.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("+ New Blueprint")
                                .size(12.0)
                                .strong()
                                .color(tokens.accent_mint),
                        )
                        .fill(color_with_alpha(tokens.accent_mint, 28))
                        .stroke(Stroke::new(1.0, color_with_alpha(tokens.accent_mint, 110)))
                        .corner_radius(CornerRadius::same(14)),
                    )
                    .clicked()
                {
                    let id = Uuid::new_v4();
                    data.blueprints.push(SubagentBlueprint {
                        id,
                        name: "Custom Blueprint".to_string(),
                        slug: format!("custom-bp-{}", &id.to_string()[..5]),
                        role: "Domain Specialist".to_string(),
                        badge_code: "AGNT".to_string(),
                        accent_hex: "#7C5CFF".to_string(),
                        default_stage_kind: StageKind::Parallel,
                        default_model_hint: ModelHint::Balanced,
                        objective: "Audit {{BRANCH}} in {{REPO_NAME}}.".to_string(),
                        output_contract: "Concise checklist with file:line.".to_string(),
                        guardrails: "Verify directly in source.".to_string(),
                        can_edit_files: false,
                        tags: vec!["custom".into()],
                        is_sample: false,
                    });
                    state.selected_blueprint_id = Some(id);
                    actions.dirty = true;
                    actions.toast = Some(("Created new blueprint".to_string(), tokens.accent_mint));
                }
            });
        });
    });

    ui.add_space(8.0);

    let active_squad_id = state.selected_template_id;
    let active_squad_name = active_squad_id
        .and_then(|id| data.templates.iter().find(|t| t.id == id))
        .map(|t| t.name.clone())
        .unwrap_or_else(|| "Active Squad".to_string());

    let query = state.blueprint_search.trim().to_string();
    let mut matched_ids: Vec<(Uuid, i32)> = data
        .blueprints
        .iter()
        .filter_map(|bp| {
            if query.is_empty() {
                Some((bp.id, 0))
            } else {
                let hay = format!("{} {} {}", bp.name, bp.role, bp.tags.join(" "));
                fuzzy_match(&query, &hay).map(|m| (bp.id, m.score))
            }
        })
        .collect();
    if !query.is_empty() {
        matched_ids.sort_by_key(|a| std::cmp::Reverse(a.1));
    }

    ScrollArea::vertical()
        .id_salt("blueprints_workspace_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 2-column grid of blueprint cards
            for pair in matched_ids.chunks(2) {
                ui.columns(2, |cols| {
                    for (col_idx, (bp_id, _)) in pair.iter().enumerate() {
                        let Some(bp) = data.blueprints.iter().find(|b| b.id == *bp_id).cloned()
                        else {
                            continue;
                        };
                        let ui = &mut cols[col_idx];
                        let is_selected = state.selected_blueprint_id == Some(bp.id);
                        let accent = parse_hex_color(&bp.accent_hex)
                            .unwrap_or_else(|| stage_color(tokens, bp.default_stage_kind));
                        let card_scope = ui.scope_builder(
                            egui::UiBuilder::new().sense(egui::Sense::click()),
                            |ui| {
                                Frame::new()
                                    .fill(if is_selected {
                                        color_with_alpha(accent, 30)
                                    } else {
                                        tokens.bg_surface
                                    })
                                    .stroke(Stroke::new(
                                        if is_selected { 1.4 } else { 1.0 },
                                        if is_selected {
                                            accent
                                        } else {
                                            tokens.border_subtle
                                        },
                                    ))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            badge_pill(ui, &bp.badge_code, accent);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&bp.name)
                                                        .size(13.0)
                                                        .strong()
                                                        .color(tokens.text_primary),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        ui.label(
                                            RichText::new(&bp.role)
                                                .size(11.5)
                                                .color(tokens.text_secondary),
                                        );
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&bp.objective)
                                                    .size(11.5)
                                                    .color(tokens.text_muted),
                                            )
                                            .truncate(),
                                        );
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            stage_pill(ui, tokens, bp.default_stage_kind);
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new(
                                                                    "+ Add to Active Squad",
                                                                )
                                                                .size(11.0)
                                                                .color(tokens.accent_primary),
                                                            )
                                                            .fill(color_with_alpha(
                                                                tokens.accent_primary,
                                                                24,
                                                            ))
                                                            .stroke(Stroke::new(
                                                                1.0,
                                                                color_with_alpha(
                                                                    tokens.accent_primary,
                                                                    100,
                                                                ),
                                                            ))
                                                            .corner_radius(CornerRadius::same(6)),
                                                        )
                                                        .clicked()
                                                        && let Some(tpl_id) = active_squad_id
                                                        && let Some(tpl) = data
                                                            .templates
                                                            .iter_mut()
                                                            .find(|t| t.id == tpl_id)
                                                    {
                                                        let next_wave = tpl
                                                            .steps
                                                            .iter()
                                                            .map(|s| s.wave)
                                                            .max()
                                                            .unwrap_or(0)
                                                            + 1;
                                                        tpl.steps.push(SubagentStep {
                                                            id: Uuid::new_v4(),
                                                            blueprint_id: Some(bp.id),
                                                            name: bp.name.clone(),
                                                            role: bp.role.clone(),
                                                            badge_code: bp.badge_code.clone(),
                                                            accent_hex: bp.accent_hex.clone(),
                                                            wave: next_wave.clamp(1, 9),
                                                            stage_kind: bp.default_stage_kind,
                                                            model_hint: bp.default_model_hint,
                                                            objective: bp.objective.clone(),
                                                            output_contract: bp
                                                                .output_contract
                                                                .clone(),
                                                            guardrails: bp.guardrails.clone(),
                                                            can_edit_files: bp.can_edit_files,
                                                            max_iterations: if bp.default_stage_kind
                                                                == StageKind::VerifierLoop
                                                            {
                                                                2
                                                            } else {
                                                                1
                                                            },
                                                        });
                                                        actions.dirty = true;
                                                        actions.toast = Some((
                                                            format!(
                                                                "Added {} to {}",
                                                                bp.name, active_squad_name
                                                            ),
                                                            tokens.accent_sky,
                                                        ));
                                                    }
                                                },
                                            );
                                        });
                                    });
                            },
                        );
                        if card_scope.response.clicked() {
                            state.selected_blueprint_id = Some(bp.id);
                        }
                    }
                });
                ui.add_space(8.0);
            }

            // Inline Blueprint Editor Panel
            if let Some(bp_id) = state.selected_blueprint_id
                && let Some(pos) = data.blueprints.iter().position(|b| b.id == bp_id)
            {
                let mut delete_bp = false;
                section_card(ui, tokens, |ui| {
                    let bp = &mut data.blueprints[pos];
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("BLUEPRINT INSPECTOR")
                                .size(11.0)
                                .strong()
                                .color(tokens.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Delete")
                                            .size(11.5)
                                            .color(tokens.accent_coral),
                                    )
                                    .fill(color_with_alpha(tokens.accent_coral, 24))
                                    .stroke(Stroke::new(
                                        1.0,
                                        color_with_alpha(tokens.accent_coral, 110),
                                    )),
                                )
                                .clicked()
                            {
                                delete_bp = true;
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Name:");
                        if ui
                            .add(egui::TextEdit::singleline(&mut bp.name).desired_width(180.0))
                            .changed()
                        {
                            actions.dirty = true;
                        }
                        ui.label("Badge:");
                        if ui
                            .add(egui::TextEdit::singleline(&mut bp.badge_code).desired_width(55.0))
                            .changed()
                        {
                            bp.badge_code = bp.badge_code.chars().take(4).collect();
                            actions.dirty = true;
                        }
                        ui.label("Role:");
                        if ui
                            .add(egui::TextEdit::singleline(&mut bp.role).desired_width(180.0))
                            .changed()
                        {
                            actions.dirty = true;
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Default Stage:")
                                .size(12.0)
                                .color(tokens.text_secondary),
                        );
                        egui::ComboBox::from_id_salt("bp_stage_combo")
                            .selected_text(bp.default_stage_kind.label())
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for kind in StageKind::all() {
                                    if ui
                                        .selectable_value(
                                            &mut bp.default_stage_kind,
                                            *kind,
                                            kind.label(),
                                        )
                                        .changed()
                                    {
                                        actions.dirty = true;
                                    }
                                }
                            });

                        ui.label(
                            RichText::new("Model Hint:")
                                .size(12.0)
                                .color(tokens.text_secondary),
                        );
                        egui::ComboBox::from_id_salt("bp_model_combo")
                            .selected_text(bp.default_model_hint.label())
                            .width(115.0)
                            .show_ui(ui, |ui| {
                                for hint in ModelHint::all() {
                                    if ui
                                        .selectable_value(
                                            &mut bp.default_model_hint,
                                            *hint,
                                            hint.label(),
                                        )
                                        .changed()
                                    {
                                        actions.dirty = true;
                                    }
                                }
                            });

                        if ui.checkbox(&mut bp.can_edit_files, "Can Edit Files").changed() {
                            actions.dirty = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Accent:")
                                .size(12.0)
                                .color(tokens.text_secondary),
                        );
                        for (label, hex) in BP_SWATCHES {
                            let col = parse_hex_color(hex).unwrap_or(tokens.accent_primary);
                            let selected = bp.accent_hex.eq_ignore_ascii_case(hex);
                            let btn = egui::Button::new(RichText::new(" ").size(11.0))
                                .fill(col)
                                .stroke(if selected {
                                    Stroke::new(2.0, tokens.text_primary)
                                } else {
                                    Stroke::new(1.0, tokens.border_subtle)
                                })
                                .corner_radius(CornerRadius::same(10))
                                .min_size(egui::vec2(20.0, 20.0));
                            if ui.add(btn).on_hover_text(*label).clicked() {
                                bp.accent_hex = (*hex).to_string();
                                actions.dirty = true;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.label("Objective:");
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut bp.objective)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                    ui.label("Output Contract:");
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut bp.output_contract)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                    ui.label("Guardrails:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut bp.guardrails)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        actions.dirty = true;
                    }
                });
                if delete_bp {
                    data.blueprints.remove(pos);
                    state.selected_blueprint_id = data.blueprints.first().map(|b| b.id);
                    actions.dirty = true;
                }
            }
        });

    actions
}
