use std::collections::{HashMap, HashSet};

use egui::{Id, TextEdit, Ui};
use uuid::Uuid;

use super::check_list::{Change, CheckList, Kind};
use super::sortable_list::apply_reorder;
use super::theme::ThemeTokens;
use super::widgets::{ButtonTone, StyledButton, enhance_standard_focus};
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
fn rows(notes: &str) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for line in notes.split('\n') {
        if line.contains("; ") && line.split("; ").all(|s| PRESETS.contains(&s)) {
            result.extend(line.split("; ").map(str::to_owned));
        } else if line.starts_with("    ")
            && let Some(previous) = result.last_mut()
            && !previous.trim().is_empty()
        {
            previous.push('\n');
            previous.push_str(line);
        } else {
            result.push(line.to_owned());
        }
    }
    result
}

fn display(row: &str) -> String {
    content(row).replace("\n    ", "\n")
}

pub(super) fn valid_check(items: &[String], text: &str, except: Option<usize>) -> bool {
    let needle = key(text);
    !needle.is_empty()
        && !items
            .iter()
            .enumerate()
            .any(|(i, row)| Some(i) != except && key(row) == needle)
}

fn append(notes: &mut String, text: &str) {
    if !notes.is_empty() && !notes.ends_with('\n') {
        notes.push('\n');
    }
    notes.push_str("- ");
    notes.push_str(&text.trim().replace('\n', "\n    "));
}

#[derive(Default)]
pub struct VerificationEditor {
    scope: Option<(Uuid, Option<Uuid>)>,
    checks: CheckList,
    suggestions: HashMap<SuggestionKey, String>,
    removed: Option<(String, String)>,
    last_notes: String,
    previous_open: bool,
    saved_open: bool,
}

impl VerificationEditor {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        repo: &mut RepoProfile,
        passes: &mut [(u16, &mut [AgentReport])],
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
        let list_id = Id::unique(("verification", scope));
        if passes.is_empty() {
            return self.list(ui, tokens, list_id, notes);
        }
        let inline = matches!(task, Some((_, true)));
        if inline {
            ui.weak("Checks apply to this task’s inline repo only.");
        } else {
            ui.weak(format!(
                "Approved checks apply to future tasks in {}.",
                repo.name
            ));
        }
        let handled = self.review_suggestions(ui, tokens, passes, notes);
        let count = rows(notes)
            .iter()
            .filter(|row| !row.trim().is_empty())
            .count();
        let title = if inline {
            "Saved inline checks"
        } else {
            "Saved repo checks"
        };
        if count == 0 {
            self.saved_open = true;
        } else if disclosure(ui, tokens, format!("{title} ({count})"), self.saved_open) {
            self.saved_open = !self.saved_open;
        }
        (self.saved_open && self.list(ui, tokens, list_id, notes)) || handled
    }

    pub fn commit_draft(&mut self, notes: &mut String) {
        if valid_check(&rows(notes), &self.checks.draft, None) {
            append(notes, &self.checks.draft);
        }
    }

    pub fn list(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        scope: Id,
        notes: &mut String,
    ) -> bool {
        if self.last_notes != *notes {
            self.checks.cancel_edit();
            self.removed = None;
        }
        let mut raw = rows(notes);
        let indices: Vec<_> = (0..raw.len())
            .filter(|&i| !raw[i].trim().is_empty())
            .collect();
        let items: Vec<_> = indices.iter().map(|&i| display(&raw[i])).collect();
        let result = self
            .checks
            .show(ui, tokens, scope, &items, Kind::Verification);
        if let Some(text) = result.copy {
            ui.ctx().copy_text(text);
        }
        let mut changed = false;
        if let Some(change) = result.change {
            changed = true;
            self.removed = None;
            match change {
                Change::Add(text) => append(notes, &text),
                Change::Edit(i, text) => apply(notes, Some(indices[i]), &text),
                Change::Remove(i, _) => {
                    self.checks.on_removed(i);
                    self.removed = Some((notes.clone(), items[i].clone()));
                    raw.remove(indices[i]);
                    *notes = raw.join("\n");
                }
                Change::Reorder(mut event) => {
                    event.from = indices[event.from];
                    event.to = indices[event.to];
                    apply_reorder(&mut raw, event);
                    *notes = raw.join("\n");
                }
            }
        }
        if let Some((old, deleted)) = &self.removed {
            let undo = ui
                .horizontal_wrapped(|ui| {
                    let undo = ui
                        .add(StyledButton::new(tokens, "Undo", ButtonTone::Secondary))
                        .clicked();
                    ui.weak(format!("Removed “{deleted}”"));
                    undo
                })
                .inner;
            if undo {
                notes.clone_from(old);
                self.checks.cancel_edit();
                self.removed = None;
                changed = true;
            }
        }
        self.last_notes.clone_from(notes);
        changed
    }

    fn review_suggestions(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        passes: &mut [(u16, &mut [AgentReport])],
        notes: &mut String,
    ) -> bool {
        let mut seen = HashSet::new();
        let mut handled = None;
        let lines = rows(notes);
        let current = passes[0].0;
        let mut pending = Vec::new();
        for (pass, reports) in passes.iter() {
            for suggestion in reports
                .iter()
                .rev()
                .flat_map(|r| &r.suggested_verifications)
            {
                let key = suggestion_key(suggestion);
                if valid_check(&lines, &suggestion.check, None) && seen.insert(key.clone()) {
                    pending.push((*pass, suggestion, key));
                }
            }
        }
        let current_count = pending
            .iter()
            .take_while(|(pass, _, _)| *pass == current)
            .count();
        let previous_count = pending.len() - current_count;
        if !pending.is_empty() {
            ui.strong(format!(
                "Pass {current} · Current suggestions ({current_count})"
            ));
        }
        let mut last_pass = current;
        for (index, (pass, suggestion, key)) in pending.into_iter().enumerate() {
            if index == current_count {
                if disclosure(
                    ui,
                    tokens,
                    format!("Suggestions from previous passes ({previous_count})"),
                    self.previous_open,
                ) {
                    self.previous_open = !self.previous_open;
                }
                if !self.previous_open {
                    break;
                }
            }
            if last_pass != pass {
                ui.strong(format!("From pass {pass}"));
                last_pass = pass;
            }
            let text = self
                .suggestions
                .entry(key.clone())
                .or_insert_with(|| suggestion.check.clone());
            ui.add_space(6.0);
            let target = suggestion.replaces.as_deref().and_then(|old| {
                ui.label(format!("Check to replace • {old}"));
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
                Id::unique(("suggestion", self.scope, &key)),
                text,
                notes,
                if suggestion.replaces.is_some() {
                    Edit::Update
                } else {
                    Edit::Add
                },
                !stale && self.checks.editing.is_none(),
            );
            if save {
                apply(notes, target, text);
            }
            if save || dismiss {
                handled = Some(key);
                break;
            }
        }
        if let Some(handled) = handled {
            self.suggestions.remove(&handled);
            for report in passes
                .iter_mut()
                .flat_map(|(_, reports)| reports.iter_mut())
            {
                report
                    .suggested_verifications
                    .retain(|s| suggestion_key(s) != handled);
            }
            return true;
        }

        false
    }
}

fn disclosure(ui: &mut Ui, tokens: &ThemeTokens, title: String, open: bool) -> bool {
    ui.add_space(6.0);
    ui.add(
        StyledButton::new(tokens, title, ButtonTone::Secondary)
            .disclosure_chevron(open)
            .selected(open)
            .min_size(egui::vec2(180.0, 32.0)),
    )
    .clicked()
}

type SuggestionKey = (String, Option<String>);

fn suggestion_key(s: &VerificationSuggestion) -> SuggestionKey {
    (
        key(&s.check),
        s.replaces.as_deref().map(|old| content(old).to_owned()),
    )
}

fn apply(notes: &mut String, index: Option<usize>, text: &str) {
    if let Some(i) = index {
        let mut lines = rows(notes);
        let row = &lines[i];
        let old = content(row);
        let start = row.trim_end().len() - old.len();
        let replacement = format!(
            "{}{}{}",
            &row[..start],
            text.trim().replace('\n', "\n    "),
            &row[start + old.len()..]
        );
        lines[i] = replacement;
        *notes = lines.join("\n");
    } else {
        append(notes, content(text));
    }
}

enum Edit {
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
    let action = match edit {
        Edit::Add => "Add check",
        Edit::Update => "Update check",
    };
    let label = ui.strong("Suggested verification");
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
    let duplicate = !text.trim().is_empty() && !valid_check(&rows(notes), text, None);
    let valid = enabled && !key(text).is_empty() && !duplicate && !text.contains(['\r', '\n']);
    ui.horizontal_wrapped(|ui| {
        let save = ui
            .add_enabled(
                valid,
                StyledButton::new(tokens, action, ButtonTone::Primary),
            )
            .clicked();
        let cancel = ui
            .add(StyledButton::new(tokens, "Dismiss", ButtonTone::Secondary))
            .clicked();
        if duplicate {
            ui.weak("Already saved");
        }
        (valid && (save || enter), cancel)
    })
    .inner
}

/// Apply a reviewed suggestion under the same duplicate and exact-match rules as the editor.
pub(crate) fn approve(notes: &mut String, suggestion: &VerificationSuggestion, text: &str) -> Result<(), &'static str> {
    let lines = rows(notes);
    let target = if let Some(old) = &suggestion.replaces {
        let mut matches = lines.iter().enumerate().filter(|(_, line)| content(line)==content(old));
        let Some((i,_)) = matches.next() else { return Err("Check no longer exists"); };
        if matches.next().is_some() {return Err("Ambiguous check");}
        Some(i)
    } else {None};
    if text.contains(['\r','\n']) || !valid_check(&lines,text,None) {
        return Err("Empty, multiline or duplicate verification");
    }
    apply(notes,target,text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_checks_survive_reopening_and_editing() {
        let mut notes = String::new();
        let check = "Check the UI\n\n- Light theme\n- Dark theme";
        append(&mut notes, check);
        append(&mut notes, "Run lint");
        assert_eq!(rows(&notes).len(), 2);
        assert_eq!(display(&rows(&notes)[0]), check);
        apply(&mut notes, Some(0), "Run tests\nCheck output");
        assert_eq!(display(&rows(&notes)[0]), "Run tests\nCheck output");
        assert_eq!(display(&rows(&notes)[1]), "Run lint");
    }

    #[test]
    fn edit_preserves_other_lines_and_command_separators() {
        let mut notes = "## Local checks\n\n- Run `cd ui; pnpm test`\n  * Run lint\n".to_owned();
        assert_eq!(rows(&notes).len(), 5);
        apply(&mut notes, Some(3), "Run clippy");
        assert_eq!(
            notes,
            "## Local checks\n\n- Run `cd ui; pnpm test`\n  * Run clippy\n"
        );
        assert!(!valid_check(&rows(&notes), " Run  CLIPPY. ", None));
    }
}
