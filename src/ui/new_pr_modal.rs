use egui::{CornerRadius, Frame, Margin, Modifiers, Order, RichText, Shadow, Stroke};

use crate::model::MissionMode;

use super::motion::{DURATION_MEDIUM, entrance_progress};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, badge_pill, interactive_card_labelled_by,
    request_focus_slot, restore_focus_id, right_aligned_horizontal, set_keyboard_focus_visible,
};

#[derive(Default)]
pub struct NewPrModalState {
    is_open: bool,
    just_opened: bool,
    open_generation: u64,
    restore_focus: Option<egui::Id>,
    restore_focus_slot: Option<&'static str>,
}

impl NewPrModalState {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn open(
        &mut self,
        restore_focus: Option<egui::Id>,
        restore_focus_slot: Option<&'static str>,
    ) {
        self.is_open = true;
        self.just_opened = true;
        self.open_generation = self.open_generation.wrapping_add(1);
        self.restore_focus = restore_focus;
        self.restore_focus_slot = restore_focus_slot;
    }

    pub fn close(&mut self) -> (Option<egui::Id>, Option<&'static str>) {
        self.is_open = false;
        self.just_opened = false;
        (self.restore_focus.take(), self.restore_focus_slot.take())
    }
}

pub enum NewPrModalOutcome {
    Create(MissionMode),
    Cancelled,
}

/// Renders the New PR Mode confirmation modal (Normal Mode vs Fast Mode) when `state.is_open()`.
///
/// Follows WAI-ARIA Dialog conventions:
/// - Default focus lands on `Normal Mode` when opened.
/// - `ArrowLeft` / `ArrowRight` switch focus between `Normal Mode` and `Fast Mode`.
/// - `Enter` / `Space` confirms the focused mode card.
/// - `Escape`, `Cancel`, or clicking outside dismisses without creating a PR and restores focus.
pub fn render_new_pr_modal(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    state: &mut NewPrModalState,
) -> Option<NewPrModalOutcome> {
    if !state.is_open {
        return None;
    }

    let esc_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::Escape));
    if esc_pressed {
        let (restore_id, restore_slot) = state.close();
        restore_after_cancel(ctx, restore_id, restore_slot);
        return Some(NewPrModalOutcome::Cancelled);
    }

    let modal_id = egui::Id::unique("squaddeck_new_pr_mode_modal");
    let open_t = entrance_progress(
        ctx,
        egui::Id::unique(("new_pr_mode_modal_enter", state.open_generation)),
        DURATION_MEDIUM,
    );

    let backdrop_alpha = (150.0 * open_t).round() as u8;
    let y_offset = (1.0 - open_t) * 14.0;
    let shadow_alpha = ((if tokens.is_dark { 150.0 } else { 60.0 }) * open_t).round() as u8;

    let mut chosen_mode: Option<MissionMode> = None;
    let mut cancel_clicked = false;
    let mut normal_id: Option<egui::Id> = None;
    let mut fast_id: Option<egui::Id> = None;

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
                    color_with_alpha(tokens.accent_primary, (215.0 * open_t).round() as u8),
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
            ui.set_width(520.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                badge_pill(ui, "NEW PR", tokens.accent_primary);
                ui.label(
                    RichText::new("Choose PR Mode")
                        .size(16.5)
                        .family(semibold_family())
                        .color(tokens.text_primary),
                );
            });

            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Use Normal mode for saved repos and reusable templates, or Fast mode to type requirements and agents directly.",
                    )
                    .size(12.5)
                    .color(tokens.text_secondary),
                )
                .wrap(),
            );

            ui.add_space(14.0);

            ui.columns(2, |cols| {
                // Card 1: Normal Mode
                {
                    let ui = &mut cols[0];
                    let resp = interactive_card_labelled_by(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_primary)
                            .corner_radius(10)
                            .inner_margin(Margin::same(14))
                            .idle_fill(tokens.bg_surface_elevated),
                        |ui| {
                            let title_id = ui
                                .horizontal(|ui| {
                                    let id = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new("Normal Mode")
                                                    .size(14.0)
                                                    .family(semibold_family())
                                                    .color(tokens.text_primary),
                                            )
                                            .selectable(false),
                                        )
                                        .id;
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            badge_pill(ui, "STANDARD", tokens.accent_primary);
                                        },
                                    );
                                    id
                                })
                                .inner;
                            ui.add_space(8.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 50.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Pick a saved repo, choose or customize a squad template, and toggle focus areas.",
                                            )
                                            .size(12.0)
                                            .color(tokens.text_secondary),
                                        )
                                        .wrap()
                                        .selectable(false),
                                    );
                                },
                            );
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Saved repos & templates ->")
                                        .size(11.5)
                                        .family(semibold_family())
                                        .color(tokens.accent_primary),
                                )
                                .selectable(false),
                            );
                            title_id
                        },
                    );
                    normal_id = Some(resp.id);
                    if state.just_opened {
                        resp.request_focus();
                        state.just_opened = false;
                    }
                    if resp.clicked() {
                        chosen_mode = Some(MissionMode::Normal);
                    }
                }

                // Card 2: Fast Mode
                {
                    let ui = &mut cols[1];
                    let resp = interactive_card_labelled_by(
                        ui,
                        tokens,
                        InteractiveCardStyle::new(tokens.accent_mint)
                            .corner_radius(10)
                            .inner_margin(Margin::same(14))
                            .idle_fill(tokens.bg_surface_elevated),
                        |ui| {
                            let title_id = ui
                                .horizontal(|ui| {
                                    let id = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new("Fast Mode")
                                                    .size(14.0)
                                                    .family(semibold_family())
                                                    .color(tokens.text_primary),
                                            )
                                            .selectable(false),
                                        )
                                        .id;
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            badge_pill(ui, "FAST", tokens.accent_mint);
                                        },
                                    );
                                    id
                                })
                                .inner;
                            ui.add_space(8.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 50.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                "Type repo notes, requirements, and agents directly — no saved repos or templates linked.",
                                            )
                                            .size(12.0)
                                            .color(tokens.text_secondary),
                                        )
                                        .wrap()
                                        .selectable(false),
                                    );
                                },
                            );
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Direct inline forms ->")
                                        .size(11.5)
                                        .family(semibold_family())
                                        .color(tokens.accent_mint),
                                )
                                .selectable(false),
                            );
                            title_id
                        },
                    );
                    fast_id = Some(resp.id);
                    if resp.clicked() {
                        chosen_mode = Some(MissionMode::Fast);
                    }
                }
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Left/Right switch  ·  Enter confirm  ·  Esc cancel")
                        .size(11.0)
                        .color(tokens.text_muted),
                );
                right_aligned_horizontal(ui, "new_pr_mode_modal_actions", |ui| {
                    if ui
                        .add(
                            StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                .font_size(12.5)
                                .corner_radius(8)
                                .min_size(egui::vec2(92.0, 32.0)),
                        )
                        .clicked()
                    {
                        cancel_clicked = true;
                    }
                });
            });
        });

    if let (Some(n_id), Some(f_id)) = (normal_id, fast_id) {
        let focused = ctx.memory(|m| m.focused());
        let move_right = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::ArrowRight));
        let move_left = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, egui::Key::ArrowLeft));
        if move_right && focused == Some(n_id) {
            set_keyboard_focus_visible(ctx, true);
            restore_focus_id(ctx, f_id);
        } else if move_left && focused == Some(f_id) {
            set_keyboard_focus_visible(ctx, true);
            restore_focus_id(ctx, n_id);
        }
    }

    if let Some(mode) = chosen_mode {
        state.close();
        return Some(NewPrModalOutcome::Create(mode));
    }

    if cancel_clicked || modal_resp.should_close() {
        let (restore_id, restore_slot) = state.close();
        restore_after_cancel(ctx, restore_id, restore_slot);
        return Some(NewPrModalOutcome::Cancelled);
    }

    None
}

fn restore_after_cancel(
    ctx: &egui::Context,
    restore_id: Option<egui::Id>,
    restore_slot: Option<&'static str>,
) {
    if let Some(slot) = restore_slot {
        request_focus_slot(ctx, slot);
    } else if let Some(id) = restore_id {
        restore_focus_id(ctx, id);
    }
}
