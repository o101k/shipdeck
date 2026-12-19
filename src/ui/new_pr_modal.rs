use egui::{CornerRadius, Frame, Margin, Modifiers, Order, RichText, Shadow, Stroke};

use crate::model::MissionMode;

use super::motion::{DURATION_MEDIUM, entrance_progress};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    ButtonTone, InteractiveCardStyle, StyledButton, interactive_card_labelled_by,
    request_focus_slot, restore_focus_id, right_aligned_horizontal, set_keyboard_focus_visible,
    shortcut_label,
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
    CreateInRepo,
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
    contextual_repo: Option<&str>,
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

    let modal_id = egui::Id::unique("shipdeck_new_pr_mode_modal");
    let open_t = entrance_progress(
        ctx,
        egui::Id::unique(("new_pr_mode_modal_enter", state.open_generation)),
        DURATION_MEDIUM,
    );

    let backdrop_alpha = (150.0 * open_t).round() as u8;
    let y_offset = (1.0 - open_t) * 14.0;
    let shadow_alpha = ((if tokens.is_dark { 150.0 } else { 60.0 }) * open_t).round() as u8;

    let mut chosen_mode: Option<MissionMode> = None;
    let mut create_in_repo = false;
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
            ui.set_width(440.0);

            ui.label(
                RichText::new("New Task")
                    .size(16.0)
                    .family(semibold_family())
                    .color(tokens.text_primary),
            );

            ui.add_space(12.0);

            let card_content_h_id = modal_id.with("mode_card_content_height");
            let target_content_h = ctx.data(|d| d.get_temp::<f32>(card_content_h_id));
            let mut normal_natural_h = 0.0_f32;
            let mut fast_natural_h = 0.0_f32;

            ui.columns(2, |cols| {
                // Card 1: Normal Mode
                {
                    let (resp, natural_h) = render_mode_card(
                        &mut cols[0],
                        tokens,
                        tokens.accent_primary,
                        "Normal Mode",
                        "Reuse saved repos & playbooks, with focus chips and full tracking.",
                        target_content_h,
                    );
                    normal_natural_h = natural_h;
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
                    let (resp, natural_h) = render_mode_card(
                        &mut cols[1],
                        tokens,
                        tokens.accent_mint,
                        "Fast Mode",
                        "One-off task: type repo context and requirements inline.",
                        target_content_h,
                    );
                    fast_natural_h = natural_h;
                    fast_id = Some(resp.id);
                    if resp.clicked() {
                        chosen_mode = Some(MissionMode::Fast);
                    }
                }
            });

            if let Some(repo_name) = contextual_repo {
                let repo_name = repo_name.trim();
                let full_repo_name = if repo_name.is_empty() {
                    "saved repo"
                } else {
                    repo_name
                };
                let repo_name = if full_repo_name.chars().count() > 32 {
                    format!("{}…", full_repo_name.chars().take(31).collect::<String>())
                } else {
                    full_repo_name.to_string()
                };
                ui.add_space(10.0);
                if ui
                    .add(
                        StyledButton::new(
                            tokens,
                            format!("New task in {repo_name}  ({})", shortcut_label("Shift+N")),
                            ButtonTone::SoftAccent(tokens.accent_mint),
                        )
                        .font_size(12.5)
                        .strong()
                        .corner_radius(8)
                        .min_size(egui::vec2(ui.available_width(), 34.0))
                        .accessible_label(format!("New task in {full_repo_name}")),
                    )
                    .on_hover_text(full_repo_name)
                    .clicked()
                {
                    create_in_repo = true;
                }
            }

            let measured_content_h = normal_natural_h.max(fast_natural_h);
            if measured_content_h > 0.0
                && target_content_h.is_none_or(|prev| (prev - measured_content_h).abs() > 0.5)
            {
                ctx.data_mut(|d| d.insert_temp(card_content_h_id, measured_content_h));
                ctx.request_discard("new_pr_modal_equal_card_heights");
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                right_aligned_horizontal(ui, "new_pr_mode_modal_actions", |ui| {
                    if ui
                        .add(
                            StyledButton::new(tokens, "Cancel", ButtonTone::Secondary)
                                .font_size(12.5)
                                .corner_radius(8)
                                .min_size(egui::vec2(84.0, 30.0)),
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

    if create_in_repo {
        state.close();
        return Some(NewPrModalOutcome::CreateInRepo);
    }

    if cancel_clicked || modal_resp.should_close() {
        let (restore_id, restore_slot) = state.close();
        restore_after_cancel(ctx, restore_id, restore_slot);
        return Some(NewPrModalOutcome::Cancelled);
    }

    None
}

fn render_mode_card(
    ui: &mut egui::Ui,
    tokens: &ThemeTokens,
    accent: egui::Color32,
    title: &str,
    description: &str,
    target_content_h: Option<f32>,
) -> (egui::Response, f32) {
    let mut natural_h = 0.0_f32;
    let resp = interactive_card_labelled_by(
        ui,
        tokens,
        InteractiveCardStyle::new(accent)
            .corner_radius(10)
            .inner_margin(Margin::same(14))
            .idle_fill(tokens.bg_surface_elevated),
        |ui| {
            let title_id = ui
                .add(
                    egui::Label::new(
                        RichText::new(title)
                            .size(14.0)
                            .family(semibold_family())
                            .color(tokens.text_primary),
                    )
                    .selectable(false),
                )
                .id;
            ui.add_space(5.0);
            ui.add(
                egui::Label::new(
                    RichText::new(description)
                        .size(12.0)
                        .color(tokens.text_secondary),
                )
                .wrap()
                .selectable(false),
            );
            natural_h = ui.min_rect().height();
            if let Some(min_h) = target_content_h {
                ui.expand_to_include_y(ui.min_rect().top() + min_h);
            }
            title_id
        },
    );
    (resp, natural_h)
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
