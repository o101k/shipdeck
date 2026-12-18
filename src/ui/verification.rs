use std::collections::{HashMap, HashSet};

use egui::{Id, TextEdit, Ui};
use uuid::Uuid;

use super::rich_editor::{RichEditorConfig, rich_text_editor};
use super::theme::ThemeTokens;
use super::widgets::{ButtonTone, StyledButton, enhance_standard_focus, pill_chip};
use crate::model::{AgentReport, RepoProfile, VerificationSuggestion};

const PRESETS: [&str; 5] = [
    "Run tests",
    "Lint & types",
    "Build check",
    "Verify migrations",
    "UI/E2E smoke",
];

fn content(line: &str) -> &str {
    let line = line.trim();
    ["- ", "* ", "+ "]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix))
        .unwrap_or(line)
        .trim()
}

fn key(text: &str) -> String {
    content(text)
        .trim_end_matches('.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// Older quick-add buttons joined presets with semicolons. Only split known
// preset lists so shell commands and free-form Markdown stay intact.
fn rows(notes: &str) -> Vec<&str> {
    let mut result = Vec::new();
    for line in notes.split('\n') {
        if line.contains("; ") && line.split("; ").all(|s| PRESETS.contains(&s)) {
            result.extend(line.split("; "));
        } else {
            result.push(line);
        }
    }
    result
}

fn duplicate(notes: &str, text: &str, except: Option<usize>) -> bool {
    let needle = key(text);
    rows(notes)
        .iter()
        .enumerate()
        .any(|(i, row)| Some(i) != except && key(row) == needle)
}

fn append(notes: &mut String, text: &str) {
    if !notes.is_empty() && !notes.ends_with('\n') {
        notes.push('\n');
    }
    notes.push_str("- ");
    notes.push_str(content(text));
}

pub fn quick_checks(ui: &mut Ui, tokens: &ThemeTokens, notes: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for phrase in PRESETS {
            let selected = duplicate(notes, phrase, None);
            if pill_chip(
                ui,
                tokens,
                &format!("+ {phrase}"),
                selected,
                tokens.accent_mint,
            )
            .clicked()
                && !selected
            {
                append(notes, phrase);
            }
        }
    });
}

#[derive(Default)]
pub struct VerificationEditor {
    scope: Option<(Uuid, Option<Uuid>)>,
    bulk: bool,
    draft: Option<(Option<usize>, String)>,
    suggestions: HashMap<Uuid, String>,
    // Only undo a removal while the notes still match the post-removal version.
    removed: Option<(String, String)>,
    last_notes: String,
}

fn button<'a>(tokens: &'a ThemeTokens, text: &str) -> StyledButton<'a> {
    StyledButton::new(tokens, text, ButtonTone::Secondary)
        .font_size(12.0)
        .min_size(egui::vec2(56.0, 30.0))
}

impl VerificationEditor {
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
        let notes = &mut repo.verification_notes;
        if self.last_notes != *notes {
            self.draft = None;
            self.removed = None;
        }
        let before = notes.clone();
        let input_id = Id::unique(("verification", scope));
        let add = ui
            .horizontal_wrapped(|ui| {
                ui.strong("Verification Guidance");
                let add = ui
                    .add_enabled(self.draft.is_none(), button(tokens, "+ Add"))
                    .clicked();
                if ui
                    .add_enabled(
                        self.draft.is_none(),
                        button(tokens, if self.bulk { "List view" } else { "Edit all" }),
                    )
                    .clicked()
                {
                    self.bulk = !self.bulk;
                }
                add
            })
            .inner;
        if matches!(task, Some((_, true))) {
            ui.weak("Saved to this task’s inline repo only.");
        } else {
            ui.weak(format!(
                "Suggested checks for future tasks in {}.",
                repo.name
            ));
        }

        let handled = self.review_suggestions(ui, tokens, reports, notes);

        if self.bulk {
            rich_text_editor(
                ui,
                tokens,
                ("verification_notes", scope),
                notes,
                RichEditorConfig::new("One check per line", 4)
                    .with_accessible_label("All verification checks"),
            );
        } else {
            if let Some((index, text)) = &mut self.draft {
                let (save, cancel) = edit_row(
                    ui,
                    tokens,
                    input_id,
                    text,
                    notes,
                    Edit::Manual(*index),
                    true,
                );
                if save {
                    apply(notes, *index, text);
                }
                if save || cancel {
                    self.draft = None;
                }
            }
            let mut remove = None;
            let lines = rows(notes);
            for (i, line) in lines.iter().enumerate() {
                if content(line).is_empty() || matches!(self.draft, Some((Some(j), _)) if i == j) {
                    continue;
                }
                ui.horizontal_top(|ui| {
                    if ui
                        .add_enabled(self.draft.is_none(), button(tokens, "Edit"))
                        .clicked()
                    {
                        self.draft = Some((Some(i), content(line).to_owned()));
                        ui.memory_mut(|m| m.request_focus(input_id));
                    }
                    if ui
                        .add_enabled(self.draft.is_none(), button(tokens, "Remove"))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    ui.add(egui::Label::new(content(line)).wrap());
                });
            }
            if let Some(i) = remove {
                let mut lines = lines;
                let deleted = content(lines.remove(i)).to_owned();
                self.removed = Some((notes.clone(), deleted));
                *notes = lines.join("\n");
            }
        }

        if add {
            self.bulk = false;
            self.draft = Some((None, String::new()));
            ui.memory_mut(|m| m.request_focus(input_id));
        }
        if task.is_none() || matches!(task, Some((_, true))) {
            ui.add_space(4.0);
            quick_checks(ui, tokens, notes);
        }
        if *notes != before && self.removed.as_ref().is_some_and(|(old, _)| old != &before) {
            self.removed = None;
        }
        if let Some((old, deleted)) = &self.removed {
            let undo = ui
                .horizontal_wrapped(|ui| {
                    let undo = ui
                        .add_enabled(self.draft.is_none(), button(tokens, "Undo"))
                        .clicked();
                    ui.weak(format!("Removed “{deleted}”"));
                    undo
                })
                .inner;
            if undo {
                notes.clone_from(old);
                self.removed = None;
            }
        }
        self.last_notes.clone_from(notes);
        handled || *notes != before
    }

    fn review_suggestions(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        reports: &mut [AgentReport],
        notes: &mut String,
    ) -> bool {
        let mut seen = HashSet::new();
        let mut handled = None;
        for report in reports.iter().rev() {
            let Some(suggestion) = &report.suggested_verification else {
                continue;
            };
            if duplicate(notes, &suggestion.check, None) || !seen.insert(suggestion_key(suggestion))
            {
                continue;
            }
            let text = self
                .suggestions
                .entry(report.id)
                .or_insert_with(|| suggestion.check.clone());
            ui.add_space(6.0);
            let target = suggestion.replaces.as_deref().and_then(|old| {
                ui.label(format!("Previous check • {old}"));
                let lines = rows(notes);
                let mut matches = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| content(line) == content(old));
                let first = matches.next().map(|(i, _)| i);
                first.filter(|_| matches.next().is_none())
            });
            let stale = suggestion.replaces.is_some() && target.is_none();
            if stale {
                ui.weak("The original check changed or is ambiguous. Review the list before editing it manually.");
            }
            let (save, dismiss) = edit_row(
                ui,
                tokens,
                Id::unique(("suggestion", report.id)),
                text,
                notes,
                if suggestion.replaces.is_some() {
                    Edit::Update
                } else {
                    Edit::Add
                },
                !stale && self.draft.is_none(),
            );
            if save {
                apply(notes, target, text);
                self.bulk = false;
                self.draft = None;
            }
            if save || dismiss {
                handled = Some(suggestion_key(suggestion));
                break;
            }
        }
        if let Some(handled) = handled {
            for report in reports {
                if report
                    .suggested_verification
                    .as_ref()
                    .is_some_and(|s| suggestion_key(s) == handled)
                {
                    self.suggestions.remove(&report.id);
                    report.suggested_verification = None;
                }
            }
            return true;
        }

        false
    }
}

fn suggestion_key(s: &VerificationSuggestion) -> (String, Option<String>) {
    (
        key(&s.check),
        s.replaces.as_deref().map(|old| content(old).to_owned()),
    )
}

fn apply(notes: &mut String, index: Option<usize>, text: &str) {
    if let Some(i) = index {
        let mut lines = rows(notes);
        let row = lines[i];
        let old = content(row);
        let start = row.trim_end().len() - old.len();
        let replacement = format!(
            "{}{}{}",
            &row[..start],
            content(text),
            &row[start + old.len()..]
        );
        lines[i] = &replacement;
        *notes = lines.join("\n");
    } else {
        append(notes, text);
    }
}

enum Edit {
    Manual(Option<usize>),
    Add,
    Update,
}

fn edit_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id: Id,
    text: &mut String,
    notes: &str,
    edit: Edit,
    enabled: bool,
) -> (bool, bool) {
    let (action, except) = match edit {
        Edit::Manual(index) => ("Save", index),
        Edit::Add => ("Add check", None),
        Edit::Update => ("Update check", None),
    };
    let manual = matches!(edit, Edit::Manual(_));
    let label = ui.strong(if manual {
        "Verification check"
    } else {
        "Suggested verification"
    });
    let input = ui
        .add(
            TextEdit::singleline(text)
                .id(id)
                .hint_text("When should this check run, and what should it verify?")
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label.id);
    enhance_standard_focus(ui, &input, 6, tokens);
    if input.gained_focus() {
        input.scroll_to_me(None);
    }
    let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let duplicate = !text.trim().is_empty() && duplicate(notes, text, except);
    let valid = enabled && !key(text).is_empty() && !duplicate && !text.contains(['\r', '\n']);
    ui.horizontal_wrapped(|ui| {
        let save = ui
            .add_enabled(
                valid,
                StyledButton::new(tokens, action, ButtonTone::Primary),
            )
            .clicked();
        let cancel = ui
            .add(button(tokens, if manual { "Cancel" } else { "Dismiss" }))
            .clicked();
        if duplicate {
            ui.weak("Already saved");
        }
        (valid && (save || enter), cancel)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_preserves_other_lines_and_command_separators() {
        let mut notes = "## Local checks\n\n- Run `cd ui; pnpm test`\n  * Run lint\n".to_owned();
        assert_eq!(rows(&notes).len(), 5);
        apply(&mut notes, Some(3), "Run clippy");
        assert_eq!(
            notes,
            "## Local checks\n\n- Run `cd ui; pnpm test`\n  * Run clippy\n"
        );
        assert!(duplicate(&notes, " Run  CLIPPY. ", None));
    }
}
