use egui::{Color32, RichText, ScrollArea, Ui};
use uuid::Uuid;

use crate::compiler::render_claude_skill;
use crate::model::Playbook;
use crate::presets::starter_playbooks_catalog;
use crate::storage::AppData;

use super::confirm_modal::{DeleteRequest, DeleteTarget};
use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::icon::UiIcon;
use super::rich_editor::{RichEditorConfig, rich_text_editor};
use super::theme::ThemeTokens;
use super::widgets::{
    ButtonTone, StyledButton, badge_pill, claim_focus_slot, claim_form_entry_focus,
    enhance_checkbox_focus, enhance_standard_focus, optional_field_label, pill_chip,
    request_focus_slot, right_aligned_horizontal, section_card,
};

pub const FOCUS_SLOT_PLAYBOOK_NAME: &str = "playbooks_name_input";

pub fn make_blank_playbook() -> Playbook {
    let id = Uuid::new_v4();
    Playbook {
        id,
        slug: format!("playbook-{}", &id.to_string()[..5]),
        category: "Custom".into(),
        ..Default::default()
    }
}

#[derive(Default)]
pub struct SimplePlaybooksState {
    pub selected_playbook_id: Option<Uuid>,
    pub new_check: String,
}

impl SimplePlaybooksState {
    pub fn with_selected(selected_playbook_id: Option<Uuid>) -> Self {
        Self {
            selected_playbook_id,
            ..Default::default()
        }
    }
}

pub struct SimplePlaybooksActions {
    pub dirty: bool,
    pub toast: Option<(String, Color32)>,
    pub copy_text: Option<String>,
    pub back_to_pr: bool,
    pub request_delete: Option<DeleteRequest>,
}

impl SimplePlaybooksActions {
    fn empty() -> Self {
        Self {
            dirty: false,
            toast: None,
            copy_text: None,
            back_to_pr: false,
            request_delete: None,
        }
    }
}

pub fn render_simple_playbooks(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    data: &mut AppData,
    state: &mut SimplePlaybooksState,
) -> SimplePlaybooksActions {
    let mut actions = SimplePlaybooksActions::empty();
    if state
        .selected_playbook_id
        .is_none_or(|id| !data.playbooks.iter().any(|playbook| playbook.id == id))
    {
        state.selected_playbook_id = data.playbooks.first().map(|playbook| playbook.id);
    }

    section_card(ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Playbooks")
                    .size(18.0)
                    .strong()
                    .color(tokens.text_primary),
            );
            right_aligned_horizontal(ui, "playbooks_header_actions", |ui| {
                let new_button = ui.add(
                        StyledButton::new(tokens, "+ New Playbook", ButtonTone::Primary)
                            .font_size(11.5)
                            .corner_radius(7),
                    );
                if data.playbooks.is_empty() {
                    claim_form_entry_focus(ui, &new_button);
                }
                if new_button.clicked() {
                    let playbook = make_blank_playbook();
                    state.selected_playbook_id = Some(playbook.id);
                    data.playbooks.push(playbook);
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PLAYBOOK_NAME);
                    actions.dirty = true;
                }
                let starter_id = ui.make_persistent_id("playbooks_starter_menu");
                let starter_popup_id = starter_id.with("popup");
                let starter_open = egui::Popup::is_id_open(ui.ctx(), starter_popup_id);
                let starter_response = ui.add(
                    StyledButton::new(tokens, "+ Starter Playbook", ButtonTone::Secondary)
                        .id(starter_id)
                        .font_size(11.5)
                        .selected(starter_open)
                        .disclosure_chevron(starter_open)
                        .corner_radius(7),
                );
                egui::Popup::menu(&starter_response)
                    .id(starter_popup_id)
                    .show(|ui| {
                        for starter in starter_playbooks_catalog() {
                            if ui.button(&starter.name).clicked() {
                                let mut imported = starter;
                                imported.id = Uuid::new_v4();
                                let name_exists = data.playbooks.iter().any(|playbook| {
                                    playbook.name.eq_ignore_ascii_case(&imported.name)
                                });
                                if name_exists {
                                    imported.name.push_str(" (Copy)");
                                    imported.slug = slugify(&imported.name);
                                }
                                state.selected_playbook_id = Some(imported.id);
                                data.playbooks.push(imported);
                                request_focus_slot(ui.ctx(), FOCUS_SLOT_PLAYBOOK_NAME);
                                actions.dirty = true;
                                ui.close();
                            }
                        }
                });
                if let Some(selected_id) = state.selected_playbook_id
                    && let Some(original) = data
                        .playbooks
                        .iter()
                        .find(|playbook| playbook.id == selected_id)
                        .cloned()
                    && ui
                        .add(StyledButton::new(tokens, "Duplicate", ButtonTone::Secondary))
                        .clicked()
                {
                    let mut duplicate = original;
                    duplicate.id = Uuid::new_v4();
                    let original_name = if duplicate.name.trim().is_empty() {
                        "Untitled Playbook"
                    } else {
                        duplicate.name.trim()
                    };
                    duplicate.name = format!("{original_name} (Copy)");
                    duplicate.slug = slugify(&duplicate.name);
                    state.selected_playbook_id = Some(duplicate.id);
                    data.playbooks.push(duplicate);
                    request_focus_slot(ui.ctx(), FOCUS_SLOT_PLAYBOOK_NAME);
                    actions.dirty = true;
                }
                if ui
                    .add(
                        StyledButton::new(tokens, "Back", ButtonTone::Ghost)
                            .leading_icon(UiIcon::arrow_left()),
                    )
                    .clicked()
                {
                    actions.back_to_pr = true;
                }
            });
        });

        ui.add_space(10.0);
        if data.playbooks.is_empty() {
            ui.label(
                RichText::new("No saved playbooks yet. Add one or import a starter to reuse concise task guidance.")
                    .size(12.5)
                    .color(tokens.text_muted),
            );
        } else {
            searchable_scroll_area(
                ScrollArea::horizontal().id_salt("saved_playbook_pills"),
                ui,
                "saved_playbook_pills",
                FindAxis::Horizontal,
                |ui| {
                    ui.horizontal(|ui| {
                        for playbook in &data.playbooks {
                            let active = state.selected_playbook_id == Some(playbook.id);
                            let name = if playbook.name.trim().is_empty() {
                                "Untitled Playbook"
                            } else {
                                playbook.name.trim()
                            };
                            if pill_chip(ui, tokens, name, active, tokens.accent_primary)
                                .on_hover_text(&playbook.description)
                                .clicked()
                            {
                                state.selected_playbook_id = Some(playbook.id);
                            }
                        }
                    });
                },
            );
        }
    });

    let Some(selected_id) = state.selected_playbook_id else {
        return actions;
    };
    let Some(index) = data.playbooks.iter().position(|playbook| playbook.id == selected_id) else {
        return actions;
    };
    let playbook = &mut data.playbooks[index];

    ui.add_space(10.0);
    searchable_scroll_area(
        ScrollArea::vertical()
            .id_salt("simple_playbooks_scroll")
            .auto_shrink([false, false]),
        ui,
        "simple_playbooks_scroll",
        FindAxis::Vertical,
        |ui| {
            section_card(ui, tokens, |ui| {
                ui.columns(2, |columns| {
                    let name_label = optional_field_label(&mut columns[0], tokens, "Name", 11.5, false);
                    let name_response = columns[0]
                        .add(
                            egui::TextEdit::singleline(&mut playbook.name)
                                .hint_text("e.g. Feature Build")
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(name_label.id);
                    enhance_standard_focus(&columns[0], &name_response, 6, tokens);
                    claim_focus_slot(&columns[0], &name_response, FOCUS_SLOT_PLAYBOOK_NAME);
                    claim_form_entry_focus(&columns[0], &name_response);
                    if name_response.changed() {
                        if !playbook.name.trim().is_empty() {
                            playbook.slug = slugify(&playbook.name);
                        }
                        actions.dirty = true;
                    }

                    let description_label =
                        optional_field_label(&mut columns[1], tokens, "Description", 11.5, false);
                    let description_response = columns[1]
                        .add(
                            egui::TextEdit::singleline(&mut playbook.description)
                                .hint_text("When to use this playbook")
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(description_label.id);
                    enhance_standard_focus(&columns[1], &description_response, 6, tokens);
                    if description_response.changed() {
                            actions.dirty = true;
                    }
                });

                ui.add_space(8.0);
                optional_field_label(ui, tokens, "Instructions", 11.5, true);
                let instructions = rich_text_editor(
                    ui,
                    tokens,
                    ("playbook_instructions", selected_id),
                    &mut playbook.instructions,
                    RichEditorConfig::new("Plain-English methodology for this kind of task...", 3)
                        .with_accessible_label("Playbook Instructions"),
                );
                if instructions.changed {
                    actions.dirty = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Checklist")
                            .size(12.5)
                            .strong()
                            .color(tokens.text_secondary),
                    );
                    badge_pill(ui, &playbook.checklist.len().to_string(), tokens.accent_primary);
                });
                let mut remove_check = None;
                for (index, item) in playbook.checklist.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let response = ui.add(
                            egui::TextEdit::singleline(item)
                                .hint_text("Reusable checklist item")
                                .desired_width(ui.available_width() - 34.0),
                        );
                        enhance_standard_focus(ui, &response, 6, tokens);
                        if response.changed() {
                            actions.dirty = true;
                        }
                        if ui
                            .add(StyledButton::new(tokens, "×", ButtonTone::Ghost).accessible_label(
                                format!("Remove playbook checklist item {}", index + 1),
                            ))
                            .clicked()
                        {
                            remove_check = Some(index);
                        }
                    });
                }
                if let Some(index) = remove_check {
                    actions.request_delete = Some(DeleteRequest::new(
                        DeleteTarget::PlaybookCheck {
                            playbook_id: selected_id,
                            index,
                        },
                        "Delete checklist item?",
                        playbook.checklist[index].clone(),
                        "Removes this reusable item from the playbook.",
                    ));
                }
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut state.new_check)
                            .hint_text("Add a reusable checklist item")
                            .desired_width(ui.available_width() - 78.0),
                    );
                    enhance_standard_focus(ui, &response, 6, tokens);
                    let enter = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let can_add = !state.new_check.trim().is_empty();
                    if (ui
                        .add_enabled(can_add, StyledButton::new(tokens, "+ Add", ButtonTone::Secondary))
                        .clicked()
                        || enter)
                        && can_add
                    {
                        playbook.checklist.push(state.new_check.trim().to_string());
                        state.new_check.clear();
                        actions.dirty = true;
                    }
                });

                ui.add_space(8.0);
                let fresh_review = ui.checkbox(
                    &mut playbook.fresh_review,
                    "Default to an independent read-only review pass over the final diff",
                );
                enhance_checkbox_focus(ui, &fresh_review, tokens);
                if fresh_review.changed() {
                    actions.dirty = true;
                }

                ui.add_space(8.0);
                optional_field_label(ui, tokens, "Expected Summary", 11.5, true);
                let summary = rich_text_editor(
                    ui,
                    tokens,
                    ("playbook_output_notes", selected_id),
                    &mut playbook.output_notes,
                    RichEditorConfig::new("Optional final summary format...", 2)
                        .with_accessible_label("Playbook Expected Summary"),
                );
                if summary.changed {
                    actions.dirty = true;
                }

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let export_id = ui.make_persistent_id(("playbook_skill_export", selected_id));
                    let export_popup_id = export_id.with("popup");
                    let export_open = egui::Popup::is_id_open(ui.ctx(), export_popup_id);
                    let export_response = ui.add(
                        StyledButton::new(tokens, "Export Skill (SKILL.md)", ButtonTone::Secondary)
                            .id(export_id)
                            .selected(export_open)
                            .disclosure_chevron(export_open)
                            .corner_radius(7),
                    );
                    egui::Popup::menu(&export_response)
                        .id(export_popup_id)
                        .show(|ui| {
                            if ui.button("Copy Claude Skill (SKILL.md)").clicked() {
                                let (_, content) = render_claude_skill(playbook, None);
                                actions.copy_text = Some(content);
                                actions.toast = Some(("Copied Claude Skill".into(), tokens.accent_sky));
                                ui.close();
                            }
                            if ui.button("Save Claude Skill to Folder...").clicked() {
                                let (relative_path, content) = render_claude_skill(playbook, None);
                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                    let destination = folder.join(relative_path);
                                    let result = std::fs::create_dir_all(
                                        destination.parent().unwrap_or(folder.as_path()),
                                    )
                                    .and_then(|()| std::fs::write(&destination, content));
                                    match result {
                                        Ok(()) => {
                                            actions.toast = Some((
                                                format!("Saved {}", destination.display()),
                                                tokens.accent_mint,
                                            ));
                                        }
                                        Err(error) => {
                                            actions.toast = Some((
                                                format!("Could not save skill: {error}"),
                                                tokens.accent_coral,
                                            ));
                                        }
                                    }
                                }
                                ui.close();
                            }
                    });
                    right_aligned_horizontal(ui, "playbook_delete_action", |ui| {
                        if ui
                            .add(
                                StyledButton::new(tokens, "Delete Playbook", ButtonTone::SoftAccent(tokens.accent_coral))
                                    .font_size(11.5),
                            )
                            .clicked()
                        {
                            actions.request_delete = Some(DeleteRequest::new(
                                DeleteTarget::Playbook { playbook_id: selected_id },
                                "Delete playbook?",
                                if playbook.name.trim().is_empty() {
                                    "Untitled Playbook"
                                } else {
                                    playbook.name.trim()
                                },
                                "Missions keep their other settings, but this playbook will no longer be available.",
                            ));
                        }
                    });
                });
            });
        },
    );
    actions
}

fn slugify(value: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for character in value.trim().to_ascii_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "playbook".into()
    } else {
        slug
    }
}
