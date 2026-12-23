use egui::{CornerRadius, Frame, Margin, Modifiers, Order, RichText, Shadow, Stroke};
use uuid::Uuid;

use super::motion::{DURATION_MEDIUM, entrance_progress};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, request_focus_slot, restore_focus_id, right_aligned_horizontal,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteTarget {
    Mission {
        mission_id: Uuid,
    },
    MissionSeries {
        series_key: Uuid,
    },
    ExtraCheck {
        mission_id: Uuid,
        index: usize,
    },
    CarriedCheck {
        mission_id: Uuid,
        index: usize,
    },
    Playbook {
        playbook_id: Uuid,
    },
    PlaybookCheck {
        playbook_id: Uuid,
        index: usize,
    },
    Repo {
        repo_id: Uuid,
    },
    RepoTechTag {
        repo_id: Uuid,
        index: usize,
    },
    RepoSensitivePath {
        repo_id: Uuid,
        index: usize,
    },
    RepoCustomVar {
        repo_id: Uuid,
        index: usize,
    },
    WorktreeCleanup {
        mission_id: Uuid,
        main_repo_root: std::path::PathBuf,
        worktree_path: std::path::PathBuf,
        branch: String,
    },
    SyncDirtyWorktree {
        mission_id: Uuid,
        main_repo_root: std::path::PathBuf,
        worktree_path: std::path::PathBuf,
        branch: String,
    },
}

#[derive(Debug, Clone)]
pub struct DeleteRequest {
    pub target: DeleteTarget,
    pub title: String,
    pub item_label: String,
    pub description: String,
    pub restore_focus: Option<egui::Id>,
    pub restore_focus_slot: Option<&'static str>,
    pub cancel_label: Option<String>,
    pub confirm_label: Option<String>,
}

impl DeleteRequest {
    pub fn new(
        target: DeleteTarget,
        title: impl Into<String>,
        item_label: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            target,
            title: title.into(),
            item_label: item_label.into(),
            description: description.into(),
            restore_focus: None,
            restore_focus_slot: None,
            cancel_label: None,
            confirm_label: None,
        }
    }

    pub fn with_restore_focus(mut self, id: egui::Id) -> Self {
        self.restore_focus = Some(id);
        self
    }

    pub fn with_restore_focus_slot(mut self, slot: &'static str) -> Self {
        self.restore_focus_slot = Some(slot);
        self
    }

    /// Overrides the cancel button label; `"Cancel"` when unset.
    pub fn with_cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }

    /// Overrides the destructive button label; `"Delete"` when unset.
    pub fn with_confirm_label(mut self, label: impl Into<String>) -> Self {
        self.confirm_label = Some(label.into());
        self
    }
}

#[derive(Default)]
pub struct ConfirmDeleteState {
    pending: Option<DeleteRequest>,
    just_opened: bool,
    open_generation: u64,
}

impl ConfirmDeleteState {
    pub fn is_open(&self) -> bool {
        self.pending.is_some()
    }

    pub fn pending(&self) -> Option<&DeleteRequest> {
        self.pending.as_ref()
    }

    pub fn open(&mut self, request: DeleteRequest) {
        self.pending = Some(request);
        self.just_opened = true;
        self.open_generation = self.open_generation.wrapping_add(1);
    }

    pub fn close(&mut self) -> Option<DeleteRequest> {
        self.just_opened = false;
        self.pending.take()
    }
}

pub enum ConfirmDeleteOutcome {
    Confirmed(DeleteTarget),
    Cancelled,
}

/// Renders the centralized destructive-action confirmation modal when `state.is_open()`.
///
/// - Initial focus lands on the primary confirmation button (`Delete` / custom `confirm_label`) when opened.
/// - `Escape` or clicking outside dismisses without deleting and restores keyboard focus.
/// - `ArrowLeft` / `ArrowRight` switch focus between `Cancel` and the confirmation button.
pub fn render_confirm_delete_modal(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    state: &mut ConfirmDeleteState,
) -> Option<ConfirmDeleteOutcome> {
    let req = state.pending.clone()?;
    let cancel_label = req.cancel_label.as_deref().unwrap_or("Cancel");
    let confirm_label = req.confirm_label.as_deref().unwrap_or("Delete");

    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape));
    if esc_pressed {
        let dismissed = state.close();
        restore_after_cancel(ctx, dismissed.as_ref());
        return Some(ConfirmDeleteOutcome::Cancelled);
    }

    let modal_id = egui::Id::unique("shipdeck_confirm_delete_modal");
    let open_t = entrance_progress(
        ctx,
        egui::Id::unique(("confirm_delete_modal_enter", state.open_generation)),
        DURATION_MEDIUM,
    );

    let backdrop_alpha = (150.0 * open_t).round() as u8;
    let y_offset = (1.0 - open_t) * 14.0;
    let shadow_alpha = ((if tokens.is_dark { 150.0 } else { 60.0 }) * open_t).round() as u8;

    let mut cancel_clicked = false;
    let mut confirm_clicked = false;
    let mut cancel_id = None;
    let mut confirm_id = None;

    let modal_resp = egui::Modal::new(modal_id)
        .area(
            egui::Area::new(modal_id)
                .kind(egui::UiKind::Modal)
                .order(Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, y_offset)),
        )
        .backdrop_color(color_with_alpha(egui::Color32::BLACK, backdrop_alpha))
        .frame(
            Frame::new()
                .fill(color_with_alpha(
                    tokens.bg_surface,
                    (255.0 * open_t).round() as u8,
                ))
                .stroke(Stroke::new(
                    1.5,
                    color_with_alpha(tokens.accent_coral, (215.0 * open_t).round() as u8),
                ))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(18))
                .shadow(Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: color_with_alpha(egui::Color32::BLACK, shadow_alpha),
                }),
        )
        .show(ctx, |ui| {
            if open_t < 0.999 {
                ui.multiply_opacity(open_t.clamp(0.05, 1.0));
            }
            ui.set_width(390.0);

            ui.label(
                RichText::new(&req.title)
                    .size(16.0)
                    .family(semibold_family())
                    .color(tokens.text_primary),
            );

            let preview = summarize_item_preview(&req.item_label, 180);
            if !preview.is_empty() {
                ui.add_space(10.0);
                Frame::new()
                    .fill(tokens.bg_input)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                RichText::new(&preview)
                                    .size(12.5)
                                    .strong()
                                    .color(tokens.text_primary),
                            )
                            .wrap(),
                        );
                    });
            }

            if !req.description.trim().is_empty() {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(req.description.trim())
                            .size(12.0)
                            .color(tokens.text_secondary),
                    )
                    .wrap(),
                );
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                right_aligned_horizontal(ui, "confirm_delete_modal_actions", |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    let cancel_resp = ui.add(
                        StyledButton::new(tokens, cancel_label, ButtonTone::Secondary)
                            .font_size(12.5)
                            .corner_radius(8)
                            .min_size(egui::vec2(84.0, 30.0)),
                    );
                    cancel_id = Some(cancel_resp.id);
                    if cancel_resp.clicked() {
                        cancel_clicked = true;
                    }

                    let confirm_resp = ui.add(
                        StyledButton::new(
                            tokens,
                            confirm_label,
                            ButtonTone::SolidAccent(tokens.accent_coral),
                        )
                        .font_size(12.5)
                        .strong()
                        .corner_radius(8)
                        .min_size(egui::vec2(96.0, 30.0)),
                    );
                    confirm_id = Some(confirm_resp.id);
                    if state.just_opened {
                        confirm_resp.request_focus();
                        state.just_opened = false;
                    }
                    if confirm_resp.clicked() {
                        confirm_clicked = true;
                    }
                });
            });
        });

    if let (Some(c_id), Some(ok_id)) = (cancel_id, confirm_id) {
        let focused = ctx.memory(|m| m.focused());
        let move_right = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::ArrowRight));
        let move_left = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::ArrowLeft));
        if move_right && focused == Some(c_id) {
            super::widgets::set_keyboard_focus_visible(ctx, true);
            restore_focus_id(ctx, ok_id);
        } else if move_left && focused == Some(ok_id) {
            super::widgets::set_keyboard_focus_visible(ctx, true);
            restore_focus_id(ctx, c_id);
        }
    }

    if confirm_clicked {
        let confirmed = state.close();
        if let Some(done) = confirmed {
            return Some(ConfirmDeleteOutcome::Confirmed(done.target));
        }
        return None;
    }

    if cancel_clicked || modal_resp.should_close() {
        let dismissed = state.close();
        restore_after_cancel(ctx, dismissed.as_ref());
        return Some(ConfirmDeleteOutcome::Cancelled);
    }

    None
}

fn restore_after_cancel(ctx: &egui::Context, req: Option<&DeleteRequest>) {
    let Some(req) = req else {
        return;
    };
    if let Some(slot) = req.restore_focus_slot {
        request_focus_slot(ctx, slot);
    } else if let Some(id) = req.restore_focus {
        restore_focus_id(ctx, id);
    }
}

pub fn summarize_item_preview(raw: &str, max_chars: usize) -> String {
    let collapsed = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_request_labels_default_and_custom() {
        let req = DeleteRequest::new(
            DeleteTarget::Mission {
                mission_id: Uuid::new_v4(),
            },
            "Delete mission?",
            "Mission title",
            "This cannot be undone.",
        );
        assert_eq!(req.cancel_label, None);
        assert_eq!(req.confirm_label, None);

        let req = req
            .with_cancel_label("Keep Worktree")
            .with_confirm_label("Force Remove");
        assert_eq!(req.cancel_label.as_deref(), Some("Keep Worktree"));
        assert_eq!(req.confirm_label.as_deref(), Some("Force Remove"));
        assert_eq!(req.title, "Delete mission?");
        assert_eq!(req.item_label, "Mission title");
    }

    #[test]
    fn worktree_cleanup_target_keeps_paths_and_branch() {
        let req = DeleteRequest::new(
            DeleteTarget::WorktreeCleanup {
                mission_id: Uuid::new_v4(),
                main_repo_root: std::path::PathBuf::from("/tmp/repo"),
                worktree_path: std::path::PathBuf::from("/tmp/repo-worktrees/feat-x"),
                branch: "feat/x".to_string(),
            },
            "Clean up worktree?",
            "feat/x",
            "Force-removes the worktree.",
        );
        match req.target {
            DeleteTarget::WorktreeCleanup {
                main_repo_root,
                worktree_path,
                branch,
                ..
            } => {
                assert_eq!(main_repo_root, std::path::PathBuf::from("/tmp/repo"));
                assert_eq!(
                    worktree_path,
                    std::path::PathBuf::from("/tmp/repo-worktrees/feat-x")
                );
                assert_eq!(branch, "feat/x");
            }
            other => panic!("unexpected target: {other:?}"),
        }
    }
}
