use egui::{TextEdit, Ui};
use uuid::Uuid;

use super::theme::ThemeTokens;
use super::widgets::{ButtonTone, StyledButton};
use crate::model::{AgentReport, RepoProfile};

#[derive(Default)]
pub struct KnowledgeEditor {
    scope: Option<(Uuid, Option<Uuid>)>,
    draft: Option<(Option<String>, String)>,
    suggestions: std::collections::HashMap<Uuid, String>,
    removed: Option<(usize, String)>,
}

fn button<'a>(tokens: &'a ThemeTokens, text: &str) -> StyledButton<'a> {
    StyledButton::new(tokens, text, ButtonTone::Secondary)
        .font_size(12.0)
        .min_size(egui::vec2(56.0, 30.0))
}

impl KnowledgeEditor {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        repo: &mut RepoProfile,
        reports: &mut [AgentReport],
        task: Option<(Uuid, bool)>,
    ) -> bool {
        let scope = Some((repo.id, task.map(|(id, _)| id)));
        if self.scope != scope {
            *self = Self {
                scope,
                ..Default::default()
            };
        }
        let mut changed = false;
        let facts = &mut repo.knowledge;
        let add = ui
            .horizontal_wrapped(|ui| {
                ui.strong(format!("Repo Knowledge ({})", facts.len()));
                ui.add_enabled(self.draft.is_none(), button(tokens, "+ Add"))
                    .clicked()
            })
            .inner;
        if matches!(task, Some((_, true))) {
            ui.weak("Saved to this task’s inline repo only.");
        } else {
            ui.weak(format!(
                "Included in future tasks and instruction exports for {}.",
                repo.name
            ));
        }

        for report in reports.iter_mut().rev() {
            let Some(original) = &report.repo_lesson else {
                continue;
            };
            let text = self
                .suggestions
                .entry(report.id)
                .or_insert_with(|| original.clone());
            ui.add_space(6.0);
            ui.strong(format!("{} suggests remembering", report.agent));
            let (save, dismiss) = edit_row(
                ui,
                tokens,
                egui::Id::unique(("suggestion", report.id)),
                text,
                facts,
                None,
                "Dismiss",
            );
            if save {
                facts.push(text.trim().to_owned());
            }
            if save || dismiss {
                self.suggestions.remove(&report.id);
                report.repo_lesson = None;
                changed = true;
            }
        }

        // The other editor may have changed this repo since the draft was opened.
        if let Some((Some(original), _)) = &self.draft
            && !facts.contains(original)
        {
            self.draft = None;
        }
        if let Some((original, text)) = &mut self.draft {
            let index = original
                .as_ref()
                .and_then(|old| facts.iter().position(|f| f == old));
            let (save, cancel) = edit_row(
                ui,
                tokens,
                egui::Id::unique(("knowledge", scope)),
                text,
                facts,
                index,
                "Cancel",
            );
            if save {
                let value = text.trim().to_owned();
                if let Some(i) = index {
                    facts[i] = value;
                } else {
                    facts.push(value);
                }
                changed = true;
            }
            if save || cancel {
                self.draft = None;
            }
        }

        if add {
            self.draft = Some((None, String::new()));
            ui.memory_mut(|m| m.request_focus(egui::Id::unique(("knowledge", scope))));
        }

        let mut remove = None;
        for (i, fact) in facts.iter().enumerate() {
            if matches!(&self.draft, Some((Some(old), _)) if fact == old) {
                continue;
            }
            ui.horizontal_top(|ui| {
                if ui
                    .add_enabled(self.draft.is_none(), button(tokens, "Edit"))
                    .clicked()
                {
                    self.draft = Some((Some(fact.clone()), fact.clone()));
                    ui.memory_mut(|m| m.request_focus(egui::Id::unique(("knowledge", scope))));
                }
                if ui
                    .add_enabled(self.draft.is_none(), button(tokens, "Remove"))
                    .clicked()
                {
                    remove = Some(i);
                }
                ui.add(egui::Label::new(fact).wrap());
            });
        }
        if let Some(i) = remove {
            self.removed = Some((i, facts.remove(i)));
            changed = true;
        }
        if let Some((i, fact)) = &self.removed {
            let mut undo = false;
            ui.horizontal_wrapped(|ui| {
                undo = ui
                    .add_enabled(
                        self.draft.is_none() && !facts.contains(fact),
                        button(tokens, "Undo"),
                    )
                    .clicked();
                ui.weak(format!("Removed “{fact}”"));
            });
            if undo {
                facts.insert((*i).min(facts.len()), fact.clone());
                self.removed = None;
                changed = true;
            }
        }
        changed
    }
}

fn edit_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: egui::Id,
    text: &mut String,
    facts: &[String],
    index: Option<usize>,
    cancel: &str,
) -> (bool, bool) {
    let label = ui.label(if cancel == "Dismiss" {
        "Suggested repo fact"
    } else {
        "Repo fact"
    });
    let input = ui
        .add(
            TextEdit::singleline(text)
                .id(id)
                .hint_text("What would help the next agent working here?")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
    super::widgets::enhance_standard_focus(ui, &input, 6, tokens);
    if input.gained_focus() {
        input.scroll_to_me(None);
    }
    let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let duplicate = facts
        .iter()
        .enumerate()
        .any(|(i, fact)| Some(i) != index && fact == text.trim());
    let valid = !text.trim().is_empty() && !duplicate;
    ui.horizontal_wrapped(|ui| {
        let save = ui
            .add_enabled(
                valid,
                StyledButton::new(tokens, "Save", ButtonTone::Primary),
            )
            .clicked();
        let cancel = ui.add(button(tokens, cancel)).clicked();
        if duplicate {
            ui.weak("Already saved");
        }
        (valid && (save || enter), cancel)
    })
    .inner
}
