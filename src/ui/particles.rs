use std::time::Instant;

use egui::{
    Color32, CornerRadius, LayerId, Margin, Order, Pos2, Rect, RichText, Shadow, Stroke, Vec2,
};

use super::motion::{
    DURATION_MEDIUM, anim_f32, ease_out_cubic, ease_out_quint, motion_enabled, remove_anim_f32,
};
use super::theme::{ThemeTokens, color_with_alpha, lighten_color};

#[derive(Debug, Clone, Copy)]
enum ParticleShape {
    Diamond,
    Ribbon,
    Spark,
}

#[derive(Debug, Clone)]
struct Particle {
    pos: Pos2,
    vel: Vec2,
    color: Color32,
    size: f32,
    age: f32,
    lifetime: f32,
    angle: f32,
    angular_vel: f32,
    shape: ParticleShape,
}

#[derive(Debug, Clone)]
struct Toast {
    id: u64,
    message: String,
    accent: Color32,
    age_secs: f32,
}

pub struct FeedbackEngine {
    particles: Vec<Particle>,
    toasts: Vec<Toast>,
    /// Toast ids removed since the last render pass; their egui temp state is
    /// released on the next `tick_and_render` so `ctx.data` never accumulates.
    expired_toast_ids: Vec<u64>,
    last_frame_at: Instant,
    next_toast_id: u64,
    seed: u64,
}

impl Default for FeedbackEngine {
    fn default() -> Self {
        Self {
            particles: Vec::new(),
            toasts: Vec::new(),
            expired_toast_ids: Vec::new(),
            last_frame_at: Instant::now(),
            next_toast_id: 1,
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

/// egui id of the stack-glide animation state belonging to toast `id`.
fn toast_stack_anim_id(id: u64) -> egui::Id {
    egui::Id::unique(("shipdeck_toast", id)).with("stack_y")
}

impl FeedbackEngine {
    pub fn push_toast(&mut self, message: impl Into<String>, accent: Color32) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1).max(1);
        self.toasts.push(Toast {
            id,
            message: message.into(),
            accent,
            age_secs: 0.0,
        });
        if self.toasts.len() > 4 {
            let evicted = self.toasts.remove(0);
            self.expired_toast_ids.push(evicted.id);
        }
    }

    pub fn latest_toast_message(&self) -> Option<&str> {
        self.toasts.last().map(|t| t.message.as_str())
    }

    pub fn spawn_burst(&mut self, origin: Pos2, palette: &[Color32], count: usize) {
        if palette.is_empty() {
            return;
        }
        for i in 0..count {
            let angle = (self.next_f32() * std::f32::consts::TAU) - std::f32::consts::FRAC_PI_2;
            let speed = 115.0 + self.next_f32() * 235.0;
            let vel = Vec2::new(angle.cos() * speed, angle.sin() * speed - 72.0);
            let color = palette[i % palette.len()];
            let size = 3.5 + self.next_f32() * 3.8;
            let lifetime = 0.68 + self.next_f32() * 0.48;
            let spin = (self.next_f32() - 0.5) * 11.0;
            let shape = match i % 3 {
                0 => ParticleShape::Diamond,
                1 => ParticleShape::Ribbon,
                _ => ParticleShape::Spark,
            };
            let init_angle = self.next_f32() * std::f32::consts::TAU;
            self.particles.push(Particle {
                pos: origin,
                vel,
                color,
                size,
                age: 0.0,
                lifetime,
                angle: init_angle,
                angular_vel: spin,
                shape,
            });
        }
    }

    fn next_f32(&mut self) -> f32 {
        // Simple deterministic xorshift64* PRNG (zero external crate needed)
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        let val = self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((val >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub fn tick_and_render(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        let now = Instant::now();
        let wall_dt = (now - self.last_frame_at).as_secs_f32().clamp(0.0, 0.05);
        self.last_frame_at = now;
        let animate = motion_enabled(ctx);
        // Use egui's simulated dt when animations are active and wall_dt is tiny (e.g. unit tests)
        let dt = if animate && wall_dt < 0.004 {
            ctx.input(|i| i.stable_dt).clamp(0.0, 0.05)
        } else {
            wall_dt
        };

        // Update particles
        for p in &mut self.particles {
            p.age += dt;
            p.vel.y += 420.0 * dt; // gravity
            p.vel *= 1.0 - (1.85 * dt).min(0.4); // air drag
            p.pos += p.vel * dt;
            p.angle += p.angular_vel * dt;
        }
        self.particles.retain(|p| p.age < p.lifetime);
        // Release the burst buffer once effects settle so a large celebration burst
        // doesn't pin its peak capacity for the rest of the session.
        if self.particles.is_empty() && self.particles.capacity() > 64 {
            self.particles.shrink_to_fit();
        }

        // Age & prune expired toasts (> 3.2s of simulated frame time)
        const TOAST_TTL: f32 = 3.2;
        for t in &mut self.toasts {
            t.age_secs += dt;
        }
        let expired_ids = &mut self.expired_toast_ids;
        for t in self.toasts.iter().filter(|t| t.age_secs >= TOAST_TTL) {
            expired_ids.push(t.id);
        }
        self.toasts.retain(|t| t.age_secs < TOAST_TTL);

        // Drop the egui temp state of every toast that left the stack (expired or evicted).
        for id in self.expired_toast_ids.drain(..) {
            remove_anim_f32(ctx, toast_stack_anim_id(id));
        }

        // Paint particles on foreground tooltip layer
        if !self.particles.is_empty() {
            let painter = ctx.layer_painter(LayerId::new(
                Order::Tooltip,
                egui::Id::unique("shipdeck_particles"),
            ));
            for p in &self.particles {
                let life_left = 1.0 - (p.age / p.lifetime).clamp(0.0, 1.0);
                let pop_in = ease_out_cubic((p.age / 0.065).clamp(0.0, 1.0));
                let scale = pop_in * (0.45 + 0.55 * life_left);
                let alpha = (life_left * life_left * 255.0) as u8;
                let col = color_with_alpha(p.color, alpha);
                let (sin_a, cos_a) = p.angle.sin_cos();

                match p.shape {
                    ParticleShape::Diamond => {
                        let r = p.size * scale;
                        let pts = vec![
                            rotate_offset(p.pos, 0.0, -r, sin_a, cos_a),
                            rotate_offset(p.pos, r * 0.78, 0.0, sin_a, cos_a),
                            rotate_offset(p.pos, 0.0, r, sin_a, cos_a),
                            rotate_offset(p.pos, -r * 0.78, 0.0, sin_a, cos_a),
                        ];
                        painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
                    }
                    ParticleShape::Ribbon => {
                        let hw = p.size * 0.95 * scale;
                        let hh = p.size * 0.36 * scale;
                        let pts = vec![
                            rotate_offset(p.pos, -hw, -hh, sin_a, cos_a),
                            rotate_offset(p.pos, hw, -hh, sin_a, cos_a),
                            rotate_offset(p.pos, hw, hh, sin_a, cos_a),
                            rotate_offset(p.pos, -hw, hh, sin_a, cos_a),
                        ];
                        painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
                    }
                    ParticleShape::Spark => {
                        let r = p.size * 0.55 * scale;
                        let halo_col = color_with_alpha(lighten_color(p.color, 0.25), alpha / 3);
                        painter.circle_filled(p.pos, r * 2.0, halo_col);
                        painter.circle_filled(p.pos, r, col);
                    }
                }
            }
        }

        // Paint floating top-right ToastStack below the top bar with smooth slide/fade & stack glide
        if !self.toasts.is_empty() {
            let mut target_y = 0.0_f32;
            for toast in self.toasts.iter().rev() {
                let elapsed = toast.age_secs;
                let enter_t = if animate {
                    ease_out_quint((elapsed / DURATION_MEDIUM).clamp(0.0, 1.0))
                } else {
                    1.0
                };
                let exit_t = if elapsed > 2.65 {
                    ((TOAST_TTL - elapsed) / 0.55).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let exit_eased = ease_out_cubic(exit_t);
                let visibility = (enter_t * exit_eased).clamp(0.0, 1.0);
                let alpha = (visibility * 246.0).round() as u8;
                let slide_x = if animate {
                    (1.0 - enter_t) * 28.0 + (1.0 - exit_eased) * 18.0
                } else {
                    0.0
                };

                let toast_area_id = egui::Id::unique(("shipdeck_toast", toast.id));
                let animated_y = anim_f32(
                    ctx,
                    toast_stack_anim_id(toast.id),
                    target_y,
                    DURATION_MEDIUM,
                );
                let ttl_remaining = (1.0 - (elapsed / TOAST_TTL)).clamp(0.0, 1.0);
                let shadow_alpha =
                    ((if tokens.is_dark { 105.0 } else { 38.0 }) * visibility).round() as u8;

                let resp = egui::Area::new(toast_area_id)
                    .order(Order::Tooltip)
                    .anchor(
                        egui::Align2::RIGHT_TOP,
                        egui::vec2(-16.0 + slide_x, 56.0 + animated_y),
                    )
                    .interactable(false)
                    .show(ctx, |ui| {
                        let frame_resp = egui::Frame::new()
                            .fill(color_with_alpha(tokens.bg_surface_elevated, alpha))
                            .stroke(Stroke::new(1.2, color_with_alpha(toast.accent, alpha)))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(14, 9))
                            .shadow(Shadow {
                                offset: [0, 5],
                                blur: 16,
                                spread: 0,
                                color: color_with_alpha(Color32::BLACK, shadow_alpha),
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 7.0;
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::vec2(8.0, 8.0),
                                        egui::Sense::hover(),
                                    );
                                    let dot_glow = color_with_alpha(toast.accent, alpha / 3);
                                    ui.painter().circle_filled(dot.center(), 5.2, dot_glow);
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        3.4,
                                        color_with_alpha(toast.accent, alpha),
                                    );
                                    ui.label(
                                        RichText::new(&toast.message)
                                            .size(12.5)
                                            .strong()
                                            .color(color_with_alpha(tokens.text_primary, alpha)),
                                    );
                                });
                            });

                        // Subtle animated TTL progress bar along the bottom edge of the toast
                        let r = frame_resp.response.rect;
                        let inset = 12.0;
                        let bar_max_w = (r.width() - inset * 2.0).max(0.0);
                        if bar_max_w > 6.0 && ttl_remaining > 0.01 {
                            let bar_rect = Rect::from_min_size(
                                Pos2::new(r.left() + inset, r.bottom() - 2.6),
                                Vec2::new(bar_max_w * ttl_remaining, 1.8),
                            );
                            ui.painter().rect_filled(
                                bar_rect,
                                CornerRadius::same(1),
                                color_with_alpha(toast.accent, ((alpha as f32) * 0.65) as u8),
                            );
                        }
                    });
                target_y += resp.response.rect.height() + 8.0;
            }
        }

        // Only request continuous repaints while particles or toasts are animating. A running
        // sprint countdown is refreshed by the app's own coarse timer ticks instead.
        if !self.particles.is_empty() || !self.toasts.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}

#[inline]
fn rotate_offset(origin: Pos2, dx: f32, dy: f32, sin_a: f32, cos_a: f32) -> Pos2 {
    Pos2::new(
        origin.x + dx * cos_a - dy * sin_a,
        origin.y + dx * sin_a + dy * cos_a,
    )
}
