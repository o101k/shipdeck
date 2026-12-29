use super::motion::{DURATION_MEDIUM, entrance_progress, with_slide_fade};
use super::rich_editor::{
    RichEditorConfig, render_rich_markdown, rich_text_editor, starts_with_structured_block,
};
use super::sortable_list::{ReorderEvent, SortableList, remap_index_after_reorder};
use super::theme::ThemeTokens;
use super::widgets::{
    ButtonTone, StyledButton, consume_escape_in_workspace, right_aligned_horizontal,
};
use egui::{CornerRadius, Frame, Id, Margin, RichText, Sense, Stroke, Ui};

#[derive(Default)]
pub struct CheckList {
    pub draft: String,
    pub editing: Option<usize>,
    pub(super) edit_buf: String,
    focus_edit: bool,
    generation: u64,
    last_added: Option<usize>,
}

pub(super) enum Kind {
    Task,
    Verification,
}
pub(super) enum Change {
    Add(String),
    Edit(usize, String),
    Remove(usize, Id),
    Reorder(ReorderEvent),
}
#[derive(Default)]
pub(super) struct Response {
    pub copy: Option<String>,
    pub change: Option<Change>,
}

impl CheckList {
    pub fn cancel_edit(&mut self) {
        self.editing = None;
        self.edit_buf.clear();
    }
    pub fn on_removed(&mut self, removed_idx: usize) {
        self.last_added = None;
        if let Some(edit_idx) = self.editing {
            if edit_idx == removed_idx {
                self.editing = None;
                self.edit_buf.clear();
            } else if edit_idx > removed_idx {
                self.editing = Some(edit_idx - 1);
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        scope: Id,
        items: &[String],
        kind: Kind,
    ) -> Response {
        let mut result = Response::default();
        let (heading, hint_text, add_label, copy_label) = match kind {
            Kind::Task => (
                "Requirements & Checks",
                "Add a concrete outcome or verification criterion. Paste images here.",
                "Add Requirement or Check",
                "Copy all requirements",
            ),
            Kind::Verification => (
                "Verification Guidance",
                "When should this check run, and what should it verify?",
                "Add verification check",
                "Copy all checks",
            ),
        };
        let valid = |text: &str, except: Option<usize>| {
            !text.trim().is_empty()
                && (matches!(kind, Kind::Task)
                    || super::verification::valid_check(items, text, except))
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(heading)
                    .size(12.5)
                    .strong()
                    .color(tokens.text_secondary),
            );
            if !items.is_empty() {
                right_aligned_horizontal(ui, ("check_lists_hdr_copy", scope), |ui| {
                    if ui
                        .add(
                            StyledButton::new(tokens, "Copy all", ButtonTone::Ghost)
                                .font_size(10.5)
                                .text_color(tokens.text_muted)
                                .selected_accent(tokens.accent_primary)
                                .corner_radius(6)
                                .padding(egui::vec2(6.0, 2.0))
                                .accessible_label(copy_label),
                        )
                        .on_hover_text(copy_label)
                        .clicked()
                    {
                        let joined = items
                            .iter()
                            .map(|c| format!("- {}", c.trim()))
                            .collect::<Vec<_>>()
                            .join("\n");
                        result.copy = Some(joined);
                    }
                });
            }
        });
        ui.add_space(5.0);

        if self.editing.is_some_and(|i| i >= items.len()) {
            self.editing = None;
            self.edit_buf.clear();
        }
        if self.editing.is_some() && consume_escape_in_workspace(ui) {
            self.editing = None;
            self.edit_buf.clear();
        }

        let total_checks = items.len();
        let mut sortable = SortableList::begin(ui, ("check_lists", scope), total_checks);
        let mut start_edit_idx: Option<usize> = None;
        let mut save_edit: Option<(usize, String)> = None;
        let mut cancel_edit = false;

        for (idx, check) in items.iter().enumerate() {
            let is_editing = self.editing == Some(idx);
            let enter_t = if self.last_added == Some(idx) {
                entrance_progress(
                    ui.ctx(),
                    egui::Id::unique(("check_list_enter", scope, self.generation)),
                    DURATION_MEDIUM,
                )
            } else {
                1.0
            };
            let mut item_rect = None;
            with_slide_fade(ui, enter_t, egui::vec2(0.0, 8.0), |ui| {
                let frame_resp = Frame::new()
                    .fill(tokens.bg_surface_elevated)
                    .stroke(Stroke::new(
                        if is_editing { 1.4 } else { 1.0 },
                        if is_editing {
                            tokens.accent_primary
                        } else {
                            tokens.border_subtle
                        },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if is_editing {
                            ui.horizontal(|ui| {
                                sortable.drag_handle(
                                    ui,
                                    tokens,
                                    idx,
                                    &format!("Drag to reorder item {}", idx + 1),
                                );
                                ui.label(
                                    RichText::new(format!("Edit #{}", idx + 1))
                                        .size(11.5)
                                        .strong()
                                        .color(tokens.accent_primary),
                                );
                                right_aligned_horizontal(
                                    ui,
                                    ("check_list_edit_hdr_actions", scope, idx),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        let del_resp = ui
                                            .add(
                                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                    .font_size(12.0)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_coral)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(22.0, 22.0))
                                                    .padding(egui::vec2(4.0, 2.0))
                                                    .accessible_label(format!(
                                                        "Remove item {}",
                                                        idx + 1
                                                    )),
                                            )
                                            .on_hover_text("Delete");
                                        if del_resp.clicked() {
                                            result.change = Some(Change::Remove(idx, del_resp.id));
                                        }
                                    },
                                );
                            });
                            ui.add_space(5.0);
                            let edit_acc_label = format!("Edit Item {}", idx + 1);
                            if std::mem::take(&mut self.focus_edit) {
                                super::rich_editor::focus_first_block(ui, ("edit_check", scope));
                            }
                            let edit_resp = rich_text_editor(
                                ui,
                                tokens,
                                ("edit_check", scope),
                                &mut self.edit_buf,
                                RichEditorConfig::new("Edit item...", 3)
                                    .with_accessible_label(&edit_acc_label)
                                    .with_reference_images(matches!(kind, Kind::Task))
                                    .with_submit_on_singleline_enter(true),
                            );
                            ui.add_space(6.0);
                            let mut clicked_save = false;
                            ui.horizontal(|ui| {
                                right_aligned_horizontal(ui, ("edit_check_footer", scope), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                "Cancel",
                                                ButtonTone::Secondary,
                                            )
                                            .font_size(11.5)
                                            .corner_radius(6)
                                            .padding(egui::vec2(10.0, 4.0))
                                            .accessible_label("Cancel item edit"),
                                        )
                                        .clicked()
                                    {
                                        cancel_edit = true;
                                    }
                                    let can_save = valid(&self.edit_buf, Some(idx));
                                    clicked_save = ui
                                        .add_enabled(
                                            can_save,
                                            StyledButton::new(tokens, "Save", ButtonTone::Primary)
                                                .font_size(11.5)
                                                .strong()
                                                .corner_radius(6)
                                                .padding(egui::vec2(12.0, 4.0))
                                                .accessible_label("Save item edit"),
                                        )
                                        .on_disabled_hover_text("Enter a nonempty, distinct item")
                                        .clicked();
                                });
                            });
                            if edit_resp.submitted || clicked_save {
                                let updated = self.edit_buf.trim().to_string();
                                if valid(&updated, Some(idx)) {
                                    save_edit = Some((idx, updated));
                                }
                            }
                        } else {
                            const ROW_LINE_H: f32 = 22.0;
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                sortable.drag_handle(
                                    ui,
                                    tokens,
                                    idx,
                                    &format!("Drag to reorder item {}", idx + 1),
                                );
                                if !starts_with_structured_block(check) {
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(6.0, ROW_LINE_H),
                                        Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        dot_rect.center(),
                                        2.6,
                                        tokens.accent_amber,
                                    );
                                }
                                let content_w = (ui.available_width() - 112.0).max(120.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(content_w, 0.0),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        ui.set_min_width(content_w);
                                        let text_line_h =
                                            ui.text_style_height(&egui::TextStyle::Body);
                                        let top_pad = ((ROW_LINE_H - text_line_h) * 0.5).max(0.0);
                                        if top_pad > 0.0 {
                                            ui.add_space(top_pad);
                                        }
                                        render_rich_markdown(ui, tokens, check);
                                    },
                                );
                                right_aligned_horizontal(
                                    ui,
                                    ("check_list_row_actions", scope, idx),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        if ui
                                            .add(
                                                StyledButton::new(
                                                    tokens,
                                                    "Copy",
                                                    ButtonTone::Ghost,
                                                )
                                                .font_size(11.0)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(tokens.accent_sky)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(38.0, ROW_LINE_H))
                                                .padding(egui::vec2(6.0, 2.0))
                                                .accessible_label(format!("Copy item {}", idx + 1)),
                                            )
                                            .on_hover_text("Copy")
                                            .clicked()
                                        {
                                            result.copy = Some(check.clone());
                                        }
                                        if ui
                                            .add_enabled(
                                                self.editing.is_none(),
                                                StyledButton::new(
                                                    tokens,
                                                    "Edit",
                                                    ButtonTone::Ghost,
                                                )
                                                .font_size(11.0)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(tokens.accent_primary)
                                                .corner_radius(6)
                                                .min_size(egui::vec2(38.0, ROW_LINE_H))
                                                .padding(egui::vec2(6.0, 2.0))
                                                .accessible_label(format!("Edit item {}", idx + 1)),
                                            )
                                            .on_hover_text("Edit")
                                            .on_disabled_hover_text(
                                                "Save or cancel the current edit first",
                                            )
                                            .clicked()
                                        {
                                            start_edit_idx = Some(idx);
                                        }
                                        let del_resp = ui
                                            .add(
                                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                                    .font_size(12.0)
                                                    .text_color(tokens.text_muted)
                                                    .selected_accent(tokens.accent_coral)
                                                    .corner_radius(6)
                                                    .min_size(egui::vec2(22.0, ROW_LINE_H))
                                                    .padding(egui::vec2(4.0, 2.0))
                                                    .accessible_label(format!(
                                                        "Remove item {}",
                                                        idx + 1
                                                    )),
                                            )
                                            .on_hover_text("Delete");
                                        if del_resp.clicked() {
                                            result.change = Some(Change::Remove(idx, del_resp.id));
                                        }
                                    },
                                );
                            });
                        }
                    });
                item_rect = Some(frame_resp.response.rect);
            });
            if let Some(rect) = item_rect {
                sortable.register_item(ui, idx, rect, None);
            }
            ui.add_space(3.0);
        }

        let reorder_event = sortable.finish(ui, tokens);

        if cancel_edit {
            self.editing = None;
            self.edit_buf.clear();
        } else if let Some((idx, updated)) = save_edit
            && idx < items.len()
        {
            result.change = Some(Change::Edit(idx, updated));
            self.editing = None;
            self.edit_buf.clear();
        }
        if let Some(idx) = start_edit_idx
            && idx < items.len()
        {
            self.editing = Some(idx);
            self.edit_buf = items[idx].clone();
            self.focus_edit = true;
            ui.ctx().request_repaint();
        }
        if let Some(ev) = reorder_event {
            result.change = Some(Change::Reorder(ev));
            if let Some(edit_i) = self.editing {
                self.editing = Some(remap_index_after_reorder(edit_i, ev));
            }
            self.last_added = None;
        }

        let extra_resp = rich_text_editor(
            ui,
            tokens,
            ("check_list", scope),
            &mut self.draft,
            RichEditorConfig::new(hint_text, 3)
                .with_accessible_label(add_label)
                .with_reference_images(matches!(kind, Kind::Task))
                .with_submit_on_singleline_enter(true)
                .with_claim_entry_focus(matches!(kind, Kind::Task)),
        );

        ui.add_space(5.0);
        let mut clicked_add = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_add = valid(&self.draft, None);
                clicked_add = ui
                    .add_enabled(
                        can_add,
                        StyledButton::new(tokens, "Add", ButtonTone::Secondary)
                            .font_size(12.0)
                            .strong()
                            .corner_radius(7)
                            .min_size(egui::vec2(68.0, 28.0)),
                    )
                    .on_disabled_hover_text("Enter a nonempty, distinct item")
                    .clicked();
                if matches!(kind, Kind::Task) {
                    let hint = if self.draft.contains('\n') {
                        "Click Add to save this requirement"
                    } else {
                        "Enter to add · Shift+Enter for a new line"
                    };
                    ui.label(RichText::new(hint).size(10.5).color(tokens.text_muted));
                }
            });
        });

        if extra_resp.submitted || clicked_add {
            let text = self.draft.trim().to_string();
            if valid(&text, None) {
                result.change = Some(Change::Add(text));
                self.generation = self.generation.wrapping_add(1);
                self.last_added = Some(items.len());
                self.draft.clear();
            }
        }
        result
    }
}
