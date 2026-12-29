use egui::{
    CornerRadius, Frame, Margin, Panel, Pos2, Rect, RichText, Sense, Shadow, Shape, Stroke,
    StrokeKind, Ui,
};

use crate::app::ActiveApp;
use crate::model::ThemeMode;
pub use crate::release_install::Progress as UpdateProgress;
use crate::updater::UpdateCandidate;

use super::home::{APP_LINKS, app_accent};
use super::motion::{
    DURATION_FAST, DURATION_MEDIUM, DURATION_MICRO, DURATION_SLOW, anim_bool, anim_color, anim_f32,
    anim_rect, click_pulse, motion_enabled, paint_elevated_glow,
    paint_pulsing_status_dot, paint_sheen_sweep,
};
use super::theme::{ThemeTokens, blend_color, color_with_alpha, lighten_color, semibold_family};
use super::widgets::{
    ButtonTone, StyledButton, handle_horizontal_group_arrows, right_aligned_horizontal,
    set_focus_region_bounds,
};

pub struct TopBarActions {
    pub switch_app: Option<ActiveApp>,
    pub toggle_theme: bool,
    pub toggle_sprint: bool,
    pub cycle_sprint_duration: bool,
    pub reset_sprint: bool,
    pub apply_update: bool,
    pub download_release: bool,
}

#[derive(Clone, Copy)]
pub enum ReleaseButton<'a> {
    Hidden,
    Checking,
    View(&'a str),
    Download(&'a str),
    Progress(UpdateProgress),
}

fn render_release_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    button: ReleaseButton<'_>,
    actions: &mut TopBarActions,
) {
    let (label, accessible, hint) = match button {
        ReleaseButton::Hidden => return,
        ReleaseButton::Checking => {
            ui.label(RichText::new("Checking for updates…").color(tokens.text_muted));
            return;
        }
        ReleaseButton::Progress(
            stage @ (UpdateProgress::Downloading(_) | UpdateProgress::Installing),
        ) => {
            let accent = tokens.accent_mint;
            let text = match stage {
                UpdateProgress::Downloading(percent) => format!("Downloading {percent}%"),
                _ => "Installing…".into(),
            };
            Frame::new()
                .fill(color_with_alpha(accent, 26))
                .stroke(Stroke::new(1.0, color_with_alpha(accent, 120)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_width(125.0);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add(egui::Spinner::new().size(13.0).color(accent));
                        ui.label(
                            RichText::new(text)
                                .size(11.5)
                                .family(semibold_family())
                                .color(accent),
                        );
                    });
                });
            return;
        }
        ReleaseButton::Progress(UpdateProgress::Installed) => (
            "Restart".into(),
            "Restart to update ShipDeck".into(),
            "Update installed. Restart to use the new version.",
        ),
        ReleaseButton::Download(tag) => (
            format!("Update {tag}"),
            format!("Download and install ShipDeck {tag}"),
            "Download and install this GitHub release. Restart when you're ready.\nRight-click for release notes and manual downloads.",
        ),
        ReleaseButton::View(tag) => (
            format!("View {tag} ↗"),
            format!("View ShipDeck {tag} on GitHub"),
            "Open release notes and downloads on GitHub",
        ),
    };
    let response = ui
        .add(
            StyledButton::new(tokens, label, ButtonTone::Secondary)
                .font_size(11.5)
                .strong()
                .text_color(tokens.accent_mint)
                .min_size(egui::vec2(147.0, 27.0))
                .corner_radius(14)
                .accessible_label(accessible),
        )
        .on_hover_text(hint);
    if let ReleaseButton::Download(tag) = button {
        response.context_menu(|ui| {
            ui.hyperlink_to(
                "View release on GitHub ↗",
                format!("https://github.com/o101k/shipdeck/releases/tag/{tag}"),
            );
        });
    }
    if response.clicked() {
        match button {
            ReleaseButton::View(tag) => ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                "https://github.com/o101k/shipdeck/releases/tag/{tag}"
            ))),
            ReleaseButton::Download(_) => actions.download_release = true,
            ReleaseButton::Progress(UpdateProgress::Installed) => actions.apply_update = true,
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_top_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    active_app: ActiveApp,
    theme_mode: ThemeMode,
    sprint_remaining_secs: u64,
    sprint_running: bool,
    sprint_session_active: bool,
    sprint_minutes: u16,
    available_update: Option<&UpdateCandidate>,
    release_button: ReleaseButton<'_>,
) -> TopBarActions {
    let mut actions = TopBarActions {
        switch_app: None,
        toggle_theme: false,
        toggle_sprint: false,
        cycle_sprint_duration: false,
        reset_sprint: false,
        apply_update: false,
        download_release: false,
    };

    let panel_resp = Panel::top("shipdeck_top_bar")
        .exact_size(48.0)
        .frame(
            Frame::new()
                .fill(tokens.bg_rail)
                .stroke(Stroke::new(1.0, tokens.border_subtle))
                .inner_margin(Margin::symmetric(16, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                // A local rebuild and a GitHub release can be shown simultaneously.
                // At minimum width keep all controls and use only the brand mark.
                let compact = ui.available_width() < 1100.0
                    && available_update.is_some()
                    && !matches!(
                        release_button,
                        ReleaseButton::Hidden | ReleaseButton::Progress(_)
                    );
                let (mark_rect, mark_resp) =
                    ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::hover());
                let brand_hovered = mark_resp.hovered();
                let brand_hover_t = anim_bool(
                    ui.ctx(),
                    egui::Id::unique("brand_mark_hover"),
                    brand_hovered,
                    DURATION_MICRO,
                );
                let prev_brand_id = egui::Id::unique("brand_mark_prev_hover");
                let prev_brand_hovered = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(prev_brand_id))
                    .unwrap_or(false);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(prev_brand_id, brand_hovered));
                paint_brand_mark(
                    ui,
                    mark_rect,
                    tokens,
                    brand_hover_t,
                    brand_hovered && !prev_brand_hovered,
                );
                if !compact {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("ShipDeck")
                            .size(15.5)
                            .family(semibold_family())
                            .color(tokens.text_primary),
                    );
                }
                ui.add_space(8.0);

                // Subtle vertical hairline divider between brand and app switcher
                let (div_rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 18.0), Sense::hover());
                ui.painter().line_segment(
                    [div_rect.center_top(), div_rect.center_bottom()],
                    Stroke::new(1.0, tokens.border_subtle),
                );
                ui.add_space(8.0);

                // Gliding segmented app switcher
                Frame::new()
                    .fill(tokens.bg_surface)
                    .stroke(Stroke::new(1.0, tokens.border_subtle))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(3, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let pill_fill_slot = ui.painter().add(Shape::Noop);
                            let pill_stroke_slot = ui.painter().add(Shape::Noop);
                            let mut active_rect = None;
                            let mut active_accent = tokens.accent_primary;
                            let mut nav_items = Vec::with_capacity(APP_LINKS.len());

                            for (target_app, label, _) in APP_LINKS {
                                let accent = app_accent(target_app, tokens);
                                let acc_label = if target_app == ActiveApp::Home {
                                    label.to_owned()
                                } else {
                                    format!("Switch to {label}")
                                };
                                let is_active = active_app == target_app;
                                let resp = ui.add(
                                    StyledButton::new(tokens, label, ButtonTone::Ghost)
                                        .font_size(11.5)
                                        .strong()
                                        .selected(is_active)
                                        .selected_accent(accent)
                                        .managed_selected_bg(true)
                                        .corner_radius(11)
                                        .padding(egui::vec2(if compact { 6.0 } else { 10.0 }, 4.0))
                                        .accessible_label(acc_label),
                                );
                                if is_active {
                                    active_rect = Some(resp.rect);
                                    active_accent = accent;
                                }
                                nav_items.push((resp.id, resp.enabled()));
                                if resp.clicked() && active_app != target_app {
                                    actions.switch_app = Some(target_app);
                                }
                            }

                            if let Some(target_rect) = active_rect {
                                let gliding = anim_rect(
                                    ui.ctx(),
                                    egui::Id::unique("top_bar_app_switcher_pill"),
                                    target_rect,
                                    DURATION_FAST,
                                );
                                let pill_accent = anim_color(
                                    ui.ctx(),
                                    egui::Id::unique("top_bar_app_switcher_accent"),
                                    active_accent,
                                    DURATION_FAST,
                                );
                                let radius = CornerRadius::same(11);
                                ui.painter().set(
                                    pill_fill_slot,
                                    Shape::rect_filled(
                                        gliding,
                                        radius,
                                        color_with_alpha(
                                            pill_accent,
                                            if tokens.is_dark { 42 } else { 28 },
                                        ),
                                    ),
                                );
                                ui.painter().set(
                                    pill_stroke_slot,
                                    Shape::rect_stroke(
                                        gliding,
                                        radius,
                                        Stroke::new(1.2, pill_accent),
                                        StrokeKind::Inside,
                                    ),
                                );
                            }

                            handle_horizontal_group_arrows(ui, &nav_items);
                        });
                    });

                // Right cluster in natural left-to-right visual & Tab order:
                // 0. Update Ready (when detected) -> 1. Focus Sprint Timer -> 2. Theme Toggle
                right_aligned_horizontal(ui, "top_bar_right_cluster", |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    render_release_button(ui, tokens, release_button, &mut actions);

                    if let Some(update) = available_update
                        && !matches!(release_button, ReleaseButton::Progress(_))
                    {
                        let accent = tokens.accent_mint;
                        Frame::new()
                            .fill(color_with_alpha(accent, if tokens.is_dark { 30 } else { 22 }))
                            .stroke(Stroke::new(1.1, color_with_alpha(accent, 150)))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(7.0, 7.0),
                                        Sense::hover(),
                                    );
                                    paint_pulsing_status_dot(
                                        ui,
                                        dot_rect.center(),
                                        3.0,
                                        accent,
                                        false,
                                    );
                                    if ui
                                        .add(
                                            StyledButton::new(
                                                tokens,
                                                update.button_label(),
                                                ButtonTone::Ghost,
                                            )
                                            .font_size(11.5)
                                            .strong()
                                            .text_color(accent)
                                            .selected_accent(accent)
                                            .corner_radius(10)
                                            .padding(egui::vec2(6.0, 3.0))
                                            .accessible_label("Restart to update ShipDeck"),
                                        )
                                        .on_hover_text(update.hover_summary())
                                        .clicked()
                                    {
                                        actions.apply_update = true;
                                    }
                                });
                            });
                    }

                    // 1. Focus Sprint Timer Pill (Focus/Pause -> Duration -> Reset)
                    let mins = sprint_remaining_secs / 60;
                    let secs = sprint_remaining_secs % 60;
                    let timer_text = format!("{mins:02}:{secs:02}");
                    let running_t = anim_bool(
                        ui.ctx(),
                        egui::Id::unique("sprint_running_blend"),
                        sprint_running,
                        DURATION_MEDIUM,
                    );
                    let sprint_accent =
                        blend_color(tokens.accent_sky, tokens.accent_amber, running_t);
                    // Gentle time-based breathing glow. Deliberately schedules no repaints: it
                    // advances on the app's existing ~4Hz sprint countdown ticks instead of
                    // forcing a continuous 60 FPS repaint loop while a sprint is running.
                    let breathe = if sprint_running && motion_enabled(ui.ctx()) {
                        let phase = (ui.ctx().input(|i| i.time) % 2.0) * std::f64::consts::PI;
                        0.5 + 0.5 * phase.sin() as f32
                    } else {
                        0.0
                    };
                    let pill_fill_alpha = (18.0 + 16.0 * running_t + 8.0 * breathe).round() as u8;
                    let pill_stroke_alpha = (100.0 + 48.0 * running_t + 30.0 * breathe).round() as u8;
                    let pill_shadow = if running_t > 0.05 {
                        let a = ((if tokens.is_dark { 46.0 } else { 28.0 })
                            * running_t
                            * (0.7 + 0.3 * breathe))
                            .round() as u8;
                        Shadow {
                            offset: [0, 1],
                            blur: 12,
                            spread: 0,
                            color: color_with_alpha(sprint_accent, a),
                        }
                    } else {
                        Shadow::NONE
                    };

                    let total_secs = u64::from(sprint_minutes.max(1)) * 60;
                    let target_elapsed_ratio = if total_secs > 0 {
                        1.0 - (sprint_remaining_secs as f32 / total_secs as f32)
                    } else {
                        0.0
                    }
                    .clamp(0.0, 1.0);
                    let smooth_elapsed = anim_f32(
                        ui.ctx(),
                        egui::Id::unique("sprint_elapsed_ratio"),
                        target_elapsed_ratio,
                        DURATION_SLOW,
                    );

                    let sprint_frame = Frame::new()
                        .fill(color_with_alpha(sprint_accent, pill_fill_alpha))
                        .stroke(Stroke::new(
                            1.0 + 0.25 * running_t,
                            color_with_alpha(sprint_accent, pill_stroke_alpha),
                        ))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(9, 3))
                        .shadow(pill_shadow)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;

                                if running_t > 0.05 {
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(7.0 * running_t, 7.0),
                                        Sense::hover(),
                                    );
                                    paint_pulsing_status_dot(
                                        ui,
                                        dot_rect.center(),
                                        2.8 * running_t,
                                        sprint_accent,
                                        sprint_running,
                                    );
                                }

                                let play_label = if sprint_running { "Pause" } else { "Focus" };
                                if ui
                                    .add(
                                        StyledButton::new(
                                            tokens,
                                            format!("{play_label} {timer_text}"),
                                            ButtonTone::Ghost,
                                        )
                                        .font_size(11.5)
                                        .monospace()
                                        .text_color(sprint_accent)
                                        .selected_accent(sprint_accent)
                                        .corner_radius(10)
                                        .padding(egui::vec2(6.0, 3.0)),
                                    )
                                    .on_hover_text("Start / pause sprint")
                                    .clicked()
                                {
                                    actions.toggle_sprint = true;
                                }

                                if ui
                                    .add(
                                        StyledButton::new(
                                            tokens,
                                            format!("{sprint_minutes}m"),
                                            ButtonTone::Secondary,
                                        )
                                        .font_size(10.5)
                                        .fill_override(tokens.bg_input)
                                        .selected_accent(sprint_accent)
                                        .corner_radius(10)
                                        .padding(egui::vec2(7.0, 3.0)),
                                    )
                                    .on_hover_text("Sprint length (5 / 15 / 25m)")
                                    .clicked()
                                {
                                    actions.cycle_sprint_duration = true;
                                }

                                if (sprint_running
                                    || sprint_session_active
                                    || sprint_remaining_secs != total_secs)
                                    && ui
                                        .add(
                                            StyledButton::new(tokens, "Reset", ButtonTone::Ghost)
                                                .font_size(10.5)
                                                .text_color(tokens.text_muted)
                                                .selected_accent(sprint_accent)
                                                .corner_radius(10)
                                                .padding(egui::vec2(6.0, 3.0)),
                                        )
                                        .on_hover_text("Reset timer")
                                        .clicked()
                                {
                                    actions.reset_sprint = true;
                                }
                            });
                        });

                    // Subtle animated sprint elapsed progress underline along bottom of the pill
                    if smooth_elapsed > 0.005 {
                        let r = sprint_frame.response.rect;
                        let inset = 12.0;
                        let bar_w = (r.width() - inset * 2.0).max(0.0) * smooth_elapsed;
                        if bar_w > 2.0 {
                            let line_rect = Rect::from_min_size(
                                Pos2::new(r.left() + inset, r.bottom() - 2.2),
                                egui::vec2(bar_w, 1.8),
                            );
                            ui.painter().rect_filled(
                                line_rect,
                                CornerRadius::same(1),
                                color_with_alpha(sprint_accent, 210),
                            );
                        }
                    }

                    // 2. Theme Toggle pill
                    let theme_label = match theme_mode {
                        ThemeMode::Dark => "Dark",
                        ThemeMode::Light => "Light",
                    };
                    if ui
                        .add(
                            StyledButton::new(tokens, theme_label, ButtonTone::Secondary)
                                .font_size(12.0)
                                .corner_radius(16)
                                .padding(egui::vec2(12.0, 5.0)),
                        )
                        .on_hover_text("Toggle theme")
                        .clicked()
                    {
                        actions.toggle_theme = true;
                    }
                });
            });
        });

    set_focus_region_bounds(ui.ctx(), Some(panel_resp.response.rect.bottom()), None);

    actions
}

fn paint_brand_mark(
    ui: &Ui,
    rect: Rect,
    tokens: &ThemeTokens,
    hover_t: f32,
    hover_entered: bool,
) {
    let painter = ui.painter();
    let radius = CornerRadius::same(6);
    if hover_t > 0.01 {
        paint_elevated_glow(
            painter,
            rect,
            radius,
            tokens.accent_primary,
            0.35 + 0.65 * hover_t,
            tokens.is_dark,
        );
    }

    let base_bg = egui::Color32::from_rgb(0x15, 0x17, 0x28);
    let bg = blend_color(base_bg, lighten_color(base_bg, 0.14), hover_t);
    let rim = blend_color(tokens.accent_primary, tokens.accent_sky, 0.30 + 0.25 * hover_t);
    painter.rect(
        rect,
        radius,
        bg,
        Stroke::new(1.0, rim),
        egui::StrokeKind::Inside,
    );

    let sx = rect.width() / 24.0;
    let sy = rect.height() / 24.0;
    let pt = |x: f32, y: f32| Pos2::new(rect.left() + x * sx, rect.top() + y * sy);

    // Origami ship sail (crisp white)
    let sail = vec![pt(6.8, 5.6), pt(14.0, 9.5), pt(9.8, 12.1)];
    painter.add(egui::Shape::convex_polygon(
        sail,
        egui::Color32::from_rgb(0xF6, 0xF9, 0xFF),
        Stroke::NONE,
    ));

    // Origami ship hull — front shaded facet & bright bow facet
    let hull_left = vec![pt(4.5, 12.6), pt(10.2, 12.1), pt(7.6, 15.6)];
    let hull_right = vec![
        pt(10.2, 12.1),
        pt(19.6, 8.6),
        pt(16.4, 13.6),
        pt(7.6, 15.6),
    ];
    painter.add(egui::Shape::convex_polygon(
        hull_left,
        egui::Color32::from_rgb(0xC2, 0xD6, 0xE6),
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        hull_right,
        egui::Color32::from_rgb(0xE2, 0xEE, 0xF6),
        Stroke::NONE,
    ));

    // Parallel angled deck bars (violet + sky cyan) with rounded caps
    let bar_w = (1.65 * sx.min(sy)).clamp(1.2, 2.4);
    let cap_r = bar_w * 0.5;
    let violet_a = pt(6.2, 17.8);
    let violet_b = pt(15.6, 15.5);
    painter.line_segment([violet_a, violet_b], Stroke::new(bar_w, tokens.accent_primary));
    painter.circle_filled(violet_a, cap_r, tokens.accent_primary);
    painter.circle_filled(violet_b, cap_r, tokens.accent_primary);

    let sky_a = pt(7.7, 20.1);
    let sky_b = pt(14.2, 18.5);
    painter.line_segment([sky_a, sky_b], Stroke::new(bar_w, tokens.accent_sky));
    painter.circle_filled(sky_a, cap_r, tokens.accent_sky);
    painter.circle_filled(sky_b, cap_r, tokens.accent_sky);

    if let Some(p) = click_pulse(
        ui.ctx(),
        egui::Id::unique("brand_mark_sheen"),
        hover_entered,
        DURATION_FAST * 2.4,
    ) {
        paint_sheen_sweep(painter, rect, radius, p, tokens.is_dark);
    }
}
