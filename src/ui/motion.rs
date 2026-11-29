use std::time::Duration;

use egui::emath::TSTransform;
use egui::epaint::RectShape;
use egui::{
    AsIdSalt, Color32, CornerRadius, Id, Pos2, Rect, Shadow, Stroke, StrokeKind, Ui, Vec2,
};

use super::theme::{blend_color, color_with_alpha};

/// Fast micro-interaction timing (hover, press, focus ring).
pub const DURATION_MICRO: f32 = 0.11;
/// Snappy control state changes (selection, pill toggles, sliding tabs).
pub const DURATION_FAST: f32 = 0.16;
/// View/step transitions, disclosures, modal entrance, toast glide.
pub const DURATION_MEDIUM: f32 = 0.22;
/// Expressive global transitions (theme crossfade, click ripple, validation shake).
pub const DURATION_SLOW: f32 = 0.28;

/// Returns `true` when UI animations are active (`style.animation_time > 0.0`).
/// Respects egui's global animation setting (and snaps cleanly in headless tests).
#[inline]
pub fn motion_enabled(ctx: &egui::Context) -> bool {
    ctx.global_style().animation_time > 0.0
}

#[inline]
pub fn scaled_duration(ctx: &egui::Context, base_secs: f32) -> f32 {
    if motion_enabled(ctx) {
        base_secs.max(0.0)
    } else {
        0.0
    }
}

/// Smooth ease-out cubic: brisk launch, soft landing.
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

/// Ultra-crisp ease-out quint: high-craft Apple/Linear deceleration curve.
#[inline]
pub fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv * inv * inv
}

/// Subtle spring-like overshoot for micro-pops (chip dots, color swatches).
/// Output peaks gently around `1.06` before settling cleanly at `1.0`.
#[inline]
pub fn ease_out_back_subtle(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    const C1: f32 = 1.15;
    const C3: f32 = C1 + 1.0;
    let f = t - 1.0;
    1.0 + C3 * f * f * f + C1 * f * f
}

/// Smoothly animates a boolean to `0.0..=1.0` with `ease_out_cubic`.
pub fn anim_bool(ctx: &egui::Context, id: Id, target: bool, secs: f32) -> f32 {
    anim_bool_eased(ctx, id, target, secs, ease_out_cubic)
}

/// Smoothly animates a boolean to `0.0..=1.0` with a custom easing curve.
pub fn anim_bool_eased(
    ctx: &egui::Context,
    id: Id,
    target: bool,
    secs: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, target, scaled_duration(ctx, secs), easing)
}

#[derive(Clone, Copy)]
struct EasedF32State {
    from: f32,
    to: f32,
    start_time: f64,
}

/// Smoothly interpolates an `f32` value using `ease_out_cubic`.
pub fn anim_f32(ctx: &egui::Context, id: Id, target: f32, secs: f32) -> f32 {
    let dur = scaled_duration(ctx, secs);
    let now = ctx.input(|i| i.time);
    if dur <= 0.0 {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                EasedF32State {
                    from: target,
                    to: target,
                    start_time: now - 1.0,
                },
            );
        });
        return target;
    }

    let mut state = ctx.data(|d| d.get_temp::<EasedF32State>(id)).unwrap_or(
        EasedF32State {
            from: target,
            to: target,
            start_time: now - f64::from(dur),
        },
    );

    let prev_u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    let current = state.from + (state.to - state.from) * ease_out_cubic(prev_u);

    if (state.to - target).abs() > 1e-4 {
        state = EasedF32State {
            from: current,
            to: target,
            start_time: now,
        };
    }

    let u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    let value = if u >= 1.0 {
        state.to
    } else {
        ctx.request_repaint();
        state.from + (state.to - state.from) * ease_out_cubic(u)
    };

    ctx.data_mut(|d| d.insert_temp(id, state));
    value
}

#[derive(Clone, Copy)]
struct EasedRectState {
    from: Rect,
    to: Rect,
    start_time: f64,
}

/// Smoothly glides a `Rect` (e.g. segmented control active pill, Cmd+K selection highlight).
/// Snaps cleanly if motion is disabled or if the layout jumped drastically (e.g. window resize).
pub fn anim_rect(ctx: &egui::Context, id: Id, target: Rect, secs: f32) -> Rect {
    let dur = scaled_duration(ctx, secs);
    let now = ctx.input(|i| i.time);
    if dur <= 0.0 {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                EasedRectState {
                    from: target,
                    to: target,
                    start_time: now - 1.0,
                },
            );
        });
        return target;
    }

    let mut state = ctx.data(|d| d.get_temp::<EasedRectState>(id)).unwrap_or(
        EasedRectState {
            from: target,
            to: target,
            start_time: now - f64::from(dur),
        },
    );

    let prev_u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    let current = lerp_rect(state.from, state.to, ease_out_quint(prev_u));

    let moved = (state.to.min - target.min).length_sq() > 0.25
        || (state.to.max - target.max).length_sq() > 0.25;
    if moved {
        let large_jump = (current.center().y - target.center().y).abs() > 280.0
            || (current.center().x - target.center().x).abs() > 520.0;
        if large_jump {
            state = EasedRectState {
                from: target,
                to: target,
                start_time: now - f64::from(dur),
            };
        } else {
            state = EasedRectState {
                from: current,
                to: target,
                start_time: now,
            };
        }
    }

    let u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    let rect = if u >= 1.0 {
        state.to
    } else {
        ctx.request_repaint();
        lerp_rect(state.from, state.to, ease_out_quint(u))
    };

    ctx.data_mut(|d| d.insert_temp(id, state));
    rect
}

/// Resets an `anim_rect` state so the next call snaps cleanly to the new target.
pub fn reset_anim_rect(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove::<EasedRectState>(id));
}

#[inline]
pub fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let t = t.clamp(0.0, 1.0);
    Rect::from_min_max(
        Pos2::new(
            a.min.x + (b.min.x - a.min.x) * t,
            a.min.y + (b.min.y - a.min.y) * t,
        ),
        Pos2::new(
            a.max.x + (b.max.x - a.max.x) * t,
            a.max.y + (b.max.y - a.max.y) * t,
        ),
    )
}

#[derive(Clone, Copy)]
struct EasedColorState {
    from: Color32,
    to: Color32,
    start_time: f64,
}

/// Smoothly crossfades a color over `secs` using `ease_out_cubic`.
pub fn anim_color(ctx: &egui::Context, id: Id, target: Color32, secs: f32) -> Color32 {
    let dur = scaled_duration(ctx, secs);
    let now = ctx.input(|i| i.time);
    if dur <= 0.0 {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                EasedColorState {
                    from: target,
                    to: target,
                    start_time: now - 1.0,
                },
            );
        });
        return target;
    }

    let mut state = ctx.data(|d| d.get_temp::<EasedColorState>(id)).unwrap_or(
        EasedColorState {
            from: target,
            to: target,
            start_time: now - f64::from(dur),
        },
    );

    let prev_u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    let current = blend_color(state.from, state.to, ease_out_cubic(prev_u));

    if state.to != target {
        state = EasedColorState {
            from: current,
            to: target,
            start_time: now,
        };
    }

    let u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    let color = if u >= 1.0 {
        state.to
    } else {
        ctx.request_repaint();
        blend_color(state.from, state.to, ease_out_cubic(u))
    };

    ctx.data_mut(|d| d.insert_temp(id, state));
    color
}

#[derive(Clone, Copy)]
struct TransitionState {
    last_key: u64,
    start_time: f64,
}

/// Returns an eased `0.0 -> 1.0` progress whenever `key` changes (starts settled at `1.0` on first call).
pub fn transition_progress(ctx: &egui::Context, id: Id, key: u64, secs: f32) -> f32 {
    let dur = scaled_duration(ctx, secs);
    let now = ctx.input(|i| i.time);

    let mut state = ctx.data(|d| d.get_temp::<TransitionState>(id)).unwrap_or(
        TransitionState {
            last_key: key,
            start_time: now - f64::from(dur.max(1.0)),
        },
    );

    if state.last_key != key {
        state.last_key = key;
        state.start_time = now;
    }

    ctx.data_mut(|d| d.insert_temp(id, state));

    if dur <= 0.0 {
        return 1.0;
    }

    let u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    if u < 1.0 {
        ctx.request_repaint();
    }
    ease_out_quint(u)
}

#[derive(Clone, Copy)]
struct EntranceState {
    start_time: f64,
}

/// Returns an eased `0.0 -> 1.0` entrance progress starting from `0.0` the first time `id` is seen.
pub fn entrance_progress(ctx: &egui::Context, id: Id, secs: f32) -> f32 {
    let dur = scaled_duration(ctx, secs);
    if dur <= 0.0 {
        return 1.0;
    }
    let now = ctx.input(|i| i.time);
    let state = ctx
        .data(|d| d.get_temp::<EntranceState>(id))
        .unwrap_or_else(|| {
            let s = EntranceState { start_time: now };
            ctx.data_mut(|d| d.insert_temp(id, s));
            s
        });

    let u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    if u < 1.0 {
        ctx.request_repaint();
    }
    ease_out_quint(u)
}

#[derive(Clone, Copy)]
struct ClickPulseState {
    trigger_time: f64,
}

/// Tracks a brief `0.0 -> 1.0` pulse fired whenever `clicked` is true.
/// Returns `Some(progress)` while active, or `None` when settled/disabled.
pub fn click_pulse(ctx: &egui::Context, id: Id, clicked: bool, secs: f32) -> Option<f32> {
    let dur = scaled_duration(ctx, secs);
    if dur <= 0.0 {
        return None;
    }
    let now = ctx.input(|i| i.time);
    if clicked {
        ctx.data_mut(|d| d.insert_temp(id, ClickPulseState { trigger_time: now }));
    }
    let state = ctx.data(|d| d.get_temp::<ClickPulseState>(id))?;
    let elapsed = (now - state.trigger_time) as f32;
    if elapsed < 0.0 || elapsed >= dur {
        return None;
    }
    ctx.request_repaint();
    Some((elapsed / dur).clamp(0.0, 1.0))
}

#[derive(Clone, Copy)]
struct ShakeState {
    last_trigger: u64,
    start_time: f64,
}

/// Returns a damped horizontal micro-shake offset (`px`) whenever `trigger_count` increments.
pub fn shake_offset_x(ctx: &egui::Context, id: Id, trigger_count: u64) -> f32 {
    let dur = scaled_duration(ctx, DURATION_SLOW);
    if dur <= 0.0 || trigger_count == 0 {
        return 0.0;
    }
    let now = ctx.input(|i| i.time);
    let mut state = ctx.data(|d| d.get_temp::<ShakeState>(id)).unwrap_or(
        ShakeState {
            last_trigger: 0,
            start_time: -10.0,
        },
    );
    if state.last_trigger != trigger_count {
        state.last_trigger = trigger_count;
        state.start_time = now;
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
    let u = (((now - state.start_time) as f32) / dur).clamp(0.0, 1.0);
    if u >= 1.0 {
        return 0.0;
    }
    ctx.request_repaint();
    let decay = (1.0 - u) * (1.0 - u);
    (u * 3.0 * std::f32::consts::TAU).sin() * decay * 5.0
}

/// Smooth looping `0.0..1.0` phase for subtle live ambient indicators (pulsing status dots).
/// Only schedules gentle 60fps repaints while `motion_enabled(ctx)` is true.
pub fn pulse_wave(ctx: &egui::Context, period_secs: f32) -> f32 {
    if !motion_enabled(ctx) || period_secs <= 0.0 {
        return 0.0;
    }
    ctx.request_repaint_after(Duration::from_millis(16));
    let now = ctx.input(|i| i.time);
    ((now % f64::from(period_secs)) / f64::from(period_secs)) as f32
}

/// Renders an animated slide + opacity entrance without affecting hit-testing or AccessKit rects.
/// Always uses a consistent child `Ui` scope so widget IDs and keyboard focus never shift
/// when the transition finishes.
pub fn with_slide_fade<R>(
    ui: &mut Ui,
    progress: f32,
    offset: Vec2,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = progress.clamp(0.0, 1.0);
    if p >= 0.999 {
        return ui.scope(add_contents).inner;
    }
    let delta = offset * (1.0 - p);
    ui.with_visual_transform(TSTransform::from_translation(delta), |ui| {
        ui.multiply_opacity(p.clamp(0.04, 1.0));
        add_contents(ui)
    })
    .inner
}

/// Smoothly expands/collapses a disclosure section using egui's `CollapsingState` height clip
/// paired with opacity fade and a subtle upward settle. Disables inner widgets while collapsing
/// so keyboard focus and pointer events never land on closing controls, and keeps the child `Ui`
/// scope depth invariant across opening and settled states so keyboard focus never drops.
pub fn animated_disclosure(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    open: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id(id_salt);
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    state.set_open(open);
    let openness = state.openness(ui.ctx());
    if openness <= 0.0 {
        state.store(ui.ctx());
        return;
    }

    state.show_body_unindented(ui, |ui| {
        if openness < 0.999 {
            let dy = (1.0 - openness) * -6.0;
            ui.with_visual_transform(TSTransform::from_translation(Vec2::new(0.0, dy)), |ui| {
                ui.multiply_opacity(openness.clamp(0.05, 1.0));
                if !open {
                    ui.disable();
                }
                add_contents(ui);
            });
        } else {
            ui.scope(add_contents);
        }
    });
}

/// Paints a soft ambient elevation shadow / accent glow behind a card or primary button.
pub fn paint_elevated_glow(
    painter: &egui::Painter,
    rect: Rect,
    corner_radius: CornerRadius,
    accent: Color32,
    intensity: f32,
    is_dark: bool,
) {
    let t = intensity.clamp(0.0, 1.0);
    if t <= 0.01 {
        return;
    }
    let max_alpha = if is_dark { 58.0 } else { 38.0 };
    let alpha = (max_alpha * t).round() as u8;
    let blur = (6.0 + 10.0 * t).round() as u8;
    let offset_y = (1.0 + 2.0 * t).round() as i8;
    let shadow = Shadow {
        offset: [0, offset_y],
        blur,
        spread: 0,
        color: color_with_alpha(accent, alpha),
    };
    painter.add(shadow.as_shape(rect, corner_radius));
}

/// Paints a crisp 1px top specular bevel highlight inside filled buttons for physical depth.
pub fn paint_top_specular_edge(
    painter: &egui::Painter,
    rect: Rect,
    corner_radius: CornerRadius,
    alpha: u8,
) {
    if alpha == 0 || rect.width() < 12.0 {
        return;
    }
    let inset_x = f32::from(corner_radius.nw.max(corner_radius.ne))
        .min(rect.width() * 0.25)
        .max(4.0);
    let y = rect.top() + 1.0;
    painter.line_segment(
        [
            Pos2::new(rect.left() + inset_x, y),
            Pos2::new(rect.right() - inset_x, y),
        ],
        Stroke::new(1.0, color_with_alpha(Color32::WHITE, alpha)),
    );
}

/// Paints a refined expanding outline pulse on button/card click (`progress` in `0.0..=1.0`).
pub fn paint_click_ring(
    painter: &egui::Painter,
    rect: Rect,
    corner_radius: CornerRadius,
    color: Color32,
    progress: f32,
) {
    let p = progress.clamp(0.0, 1.0);
    let eased = ease_out_cubic(p);
    let alpha = ((1.0 - eased) * 145.0).round() as u8;
    if alpha == 0 {
        return;
    }
    let expand = 1.0 + eased * 5.0;
    let delta_r = expand.round() as u8;
    let expanded_radius = CornerRadius {
        nw: corner_radius.nw.saturating_add(delta_r),
        ne: corner_radius.ne.saturating_add(delta_r),
        sw: corner_radius.sw.saturating_add(delta_r),
        se: corner_radius.se.saturating_add(delta_r),
    };
    painter.rect_stroke(
        rect.expand(expand),
        expanded_radius,
        Stroke::new(1.5 * (1.0 - eased * 0.5), color_with_alpha(color, alpha)),
        StrokeKind::Outside,
    );
}

/// Paints a subtle blurred glass sheen gliding horizontally across a pill/button (`progress` in `0.0..=1.0`).
pub fn paint_sheen_sweep(
    painter: &egui::Painter,
    rect: Rect,
    corner_radius: CornerRadius,
    progress: f32,
    is_dark: bool,
) {
    let p = progress.clamp(0.0, 1.0);
    if p <= 0.01 || p >= 0.99 || rect.width() < 20.0 {
        return;
    }
    let inner = rect.shrink(1.5);
    let clip = painter.clip_rect().intersect(inner);
    if !clip.is_positive() {
        return;
    }
    let sheen_w = (rect.width() * 0.28).clamp(24.0, 72.0);
    let cx = rect.left() - sheen_w + (rect.width() + sheen_w * 2.0) * p;
    let bell = (p * std::f32::consts::PI).sin();
    let max_alpha = if is_dark { 46.0 } else { 62.0 };
    let alpha = (max_alpha * bell).round() as u8;
    if alpha == 0 {
        return;
    }
    let sheen_rect = Rect::from_center_size(
        Pos2::new(cx, rect.center().y),
        Vec2::new(sheen_w, rect.height() * 1.15),
    );
    let clipped_painter = painter.with_clip_rect(clip);
    clipped_painter.add(
        RectShape::filled(
            sheen_rect,
            corner_radius,
            color_with_alpha(Color32::WHITE, alpha),
        )
        .with_blur_width(14.0),
    );
}

/// Paints a crisp status dot with an optional soft radar-pulse halo when `pulse_active` is true.
pub fn paint_pulsing_status_dot(
    ui: &Ui,
    center: Pos2,
    radius: f32,
    color: Color32,
    pulse_active: bool,
) {
    let painter = ui.painter();
    if pulse_active && motion_enabled(ui.ctx()) {
        let phase = pulse_wave(ui.ctx(), 1.9);
        let eased = ease_out_cubic(phase);
        let halo_r = radius + eased * 4.8;
        let halo_alpha = ((1.0 - eased) * 125.0).round() as u8;
        if halo_alpha > 0 {
            painter.circle_stroke(
                center,
                halo_r,
                Stroke::new(1.25, color_with_alpha(color, halo_alpha)),
            );
        }
        let breathe = 0.5 + 0.5 * (phase * std::f32::consts::TAU).sin();
        let glow_alpha = (28.0 + 26.0 * breathe).round() as u8;
        painter.circle_filled(center, radius + 1.8, color_with_alpha(color, glow_alpha));
    }
    painter.circle_filled(center, radius, color);
}

/// Paints a sleek vertical active indicator pill along the left edge of a selected item.
pub fn paint_left_accent_bar(
    painter: &egui::Painter,
    rect: Rect,
    color: Color32,
    active_t: f32,
) {
    let t = active_t.clamp(0.0, 1.0);
    if t <= 0.02 {
        return;
    }
    let max_h = (rect.height() - 12.0).max(6.0);
    let h = max_h * t;
    let cy = rect.center().y;
    let bar = Rect::from_min_max(
        Pos2::new(rect.left() + 1.5, cy - h * 0.5),
        Pos2::new(rect.left() + 4.2, cy + h * 0.5),
    );
    let alpha = (255.0 * t).round() as u8;
    painter.rect_filled(bar, CornerRadius::same(2), color_with_alpha(color, alpha));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemeTokens;

    #[test]
    fn easing_curves_respect_endpoints_and_shape() {
        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-6);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert!((ease_out_cubic(-1.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_cubic(2.0) - 1.0).abs() < 1e-6);

        assert!((ease_out_quint(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_quint(1.0) - 1.0).abs() < 1e-6);
        assert!(ease_out_quint(0.5) > ease_out_cubic(0.5));

        assert!((ease_out_back_subtle(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_back_subtle(1.0) - 1.0).abs() < 1e-6);
        let peak = (1..100)
            .map(|i| ease_out_back_subtle(i as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        assert!(
            peak > 1.0 && peak < 1.15,
            "expected subtle spring overshoot in (1.0, 1.15), got {peak}"
        );
    }

    #[test]
    fn lerp_rect_and_theme_tokens_lerp_interpolate_smoothly() {
        let a = Rect::from_min_max(Pos2::new(0.0, 10.0), Pos2::new(100.0, 40.0));
        let b = Rect::from_min_max(Pos2::new(100.0, 30.0), Pos2::new(220.0, 70.0));
        assert_eq!(lerp_rect(a, b, 0.0), a);
        assert_eq!(lerp_rect(a, b, 1.0), b);
        let mid = lerp_rect(a, b, 0.5);
        assert!((mid.min.x - 50.0).abs() < 1e-5);
        assert!((mid.max.y - 55.0).abs() < 1e-5);

        let dark = ThemeTokens::dark();
        let light = ThemeTokens::light();
        let at_zero = ThemeTokens::lerp(&dark, &light, 0.0);
        let at_one = ThemeTokens::lerp(&dark, &light, 1.0);
        let at_half = ThemeTokens::lerp(&dark, &light, 0.5);
        assert_eq!(at_zero.bg_canvas, dark.bg_canvas);
        assert_eq!(at_one.bg_canvas, light.bg_canvas);
        assert_ne!(at_half.bg_canvas, dark.bg_canvas);
        assert_ne!(at_half.bg_canvas, light.bg_canvas);
    }
}
