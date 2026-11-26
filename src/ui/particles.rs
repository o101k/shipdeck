use std::time::Instant;

use egui::{Color32, CornerRadius, LayerId, Margin, Order, Pos2, RichText, Stroke, Vec2};

use super::theme::{ThemeTokens, color_with_alpha};

#[derive(Debug, Clone)]
struct Particle {
    pos: Pos2,
    vel: Vec2,
    color: Color32,
    size: f32,
    age: f32,
    lifetime: f32,
    is_diamond: bool,
}

#[derive(Debug, Clone)]
struct Toast {
    message: String,
    accent: Color32,
    age_secs: f32,
}

pub struct DopamineEngine {
    particles: Vec<Particle>,
    toasts: Vec<Toast>,
    pub displayed_daily_progress: f32,
    last_frame_at: Instant,
    seed: u64,
}

impl Default for DopamineEngine {
    fn default() -> Self {
        Self {
            particles: Vec::new(),
            toasts: Vec::new(),
            displayed_daily_progress: 0.0,
            last_frame_at: Instant::now(),
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl DopamineEngine {
    pub fn push_toast(&mut self, message: impl Into<String>, accent: Color32) {
        self.toasts.push(Toast {
            message: message.into(),
            accent,
            age_secs: 0.0,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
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
            let speed = 110.0 + self.next_f32() * 230.0;
            let vel = Vec2::new(angle.cos() * speed, angle.sin() * speed - 65.0);
            let color = palette[i % palette.len()];
            let size = 3.5 + self.next_f32() * 3.5;
            let lifetime = 0.65 + self.next_f32() * 0.45;
            self.particles.push(Particle {
                pos: origin,
                vel,
                color,
                size,
                age: 0.0,
                lifetime,
                is_diamond: i % 2 == 0,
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

    pub fn tick_and_render(
        &mut self,
        ctx: &egui::Context,
        tokens: &ThemeTokens,
        target_daily_progress: f32,
        sprint_running: bool,
    ) {
        let now = Instant::now();
        let dt = (now - self.last_frame_at).as_secs_f32().clamp(0.0, 0.05);
        self.last_frame_at = now;

        // Ease daily progress bar smoothly
        let diff = target_daily_progress - self.displayed_daily_progress;
        let progress_animating = diff.abs() > 0.002;
        if progress_animating {
            self.displayed_daily_progress += diff * (dt * 10.0).min(1.0);
        } else {
            self.displayed_daily_progress = target_daily_progress;
        }

        // Update particles
        for p in &mut self.particles {
            p.age += dt;
            p.vel.y += 420.0 * dt; // gravity
            p.vel *= 1.0 - (1.8 * dt).min(0.4); // air drag
            p.pos += p.vel * dt;
        }
        self.particles.retain(|p| p.age < p.lifetime);

        // Age & prune expired toasts (> 3.2s of simulated frame time)
        const TOAST_TTL: f32 = 3.2;
        for t in &mut self.toasts {
            t.age_secs += dt;
        }
        self.toasts.retain(|t| t.age_secs < TOAST_TTL);

        // Paint particles on foreground tooltip layer
        if !self.particles.is_empty() {
            let painter = ctx.layer_painter(LayerId::new(
                Order::Tooltip,
                egui::Id::unique("squaddeck_particles"),
            ));
            for p in &self.particles {
                let t = 1.0 - (p.age / p.lifetime).clamp(0.0, 1.0);
                let alpha = (t * t * 255.0) as u8;
                let col = color_with_alpha(p.color, alpha);
                if p.is_diamond {
                    let r = p.size * (0.6 + 0.4 * t);
                    let pts = vec![
                        Pos2::new(p.pos.x, p.pos.y - r),
                        Pos2::new(p.pos.x + r, p.pos.y),
                        Pos2::new(p.pos.x, p.pos.y + r),
                        Pos2::new(p.pos.x - r, p.pos.y),
                    ];
                    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
                } else {
                    painter.circle_filled(p.pos, p.size * 0.55 * (0.5 + 0.5 * t), col);
                }
            }
        }

        // Paint floating bottom-right ToastStack
        if !self.toasts.is_empty() {
            let screen = ctx.content_rect();
            let mut y_bottom = screen.bottom() - 18.0;
            for (idx, toast) in self.toasts.iter().rev().enumerate() {
                let elapsed = toast.age_secs;
                let fade = if elapsed > 2.6 {
                    ((TOAST_TTL - elapsed) / 0.6).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let alpha = (fade * 245.0) as u8;
                let area_pos = Pos2::new(screen.right() - 18.0, y_bottom);
                let resp = egui::Area::new(egui::Id::unique(("squaddeck_toast", idx)))
                    .order(Order::Tooltip)
                    .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -(screen.bottom() - area_pos.y)))
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(color_with_alpha(tokens.bg_surface_elevated, alpha))
                            .stroke(Stroke::new(1.2, color_with_alpha(toast.accent, alpha)))
                            .corner_radius(CornerRadius::same(18))
                            .inner_margin(Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 7.0;
                                    let (dot, _) =
                                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                                    ui.painter().circle_filled(
                                        dot.center(),
                                        3.5,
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
                    });
                y_bottom -= resp.response.rect.height() + 8.0;
            }
        }

        // Only request continuous repaints while animations or sprint countdown are active.
        if !self.particles.is_empty() || !self.toasts.is_empty() || progress_animating || sprint_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}
