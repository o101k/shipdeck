use std::f32::consts::{FRAC_PI_2, PI};
use std::fs;
use std::io::Write;
use std::path::Path;

/// Cardinal orientation for the directional arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// Vector icons used across ShipDeck UI controls, drawn natively on `egui::Painter`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiIcon {
    /// Single arrow (pointing Up by default), rotated by direction.
    Arrow(Direction),
    /// Single chevron (pointing Down by default), rotated `0..PI` as `open_progress` goes `0..1`.
    Chevron { open_progress: f32 },
}

impl UiIcon {
    pub const fn arrow_up() -> Self {
        Self::Arrow(Direction::Up)
    }

    pub const fn arrow_down() -> Self {
        Self::Arrow(Direction::Down)
    }

    pub const fn arrow_left() -> Self {
        Self::Arrow(Direction::Left)
    }

    pub const fn arrow_right() -> Self {
        Self::Arrow(Direction::Right)
    }

    pub const fn chevron_down() -> Self {
        Self::Chevron { open_progress: 0.0 }
    }

    pub const fn chevron_up() -> Self {
        Self::Chevron { open_progress: 1.0 }
    }

    pub const fn chevron(open: bool) -> Self {
        Self::Chevron {
            open_progress: if open { 1.0 } else { 0.0 },
        }
    }

    pub const fn chevron_animated(open_progress: f32) -> Self {
        Self::Chevron { open_progress }
    }

    pub fn rotation_radians(self) -> f32 {
        match self {
            Self::Arrow(Direction::Up) => 0.0,
            Self::Arrow(Direction::Right) => FRAC_PI_2,
            Self::Arrow(Direction::Down) => PI,
            Self::Arrow(Direction::Left) => -FRAC_PI_2,
            Self::Chevron { open_progress } => open_progress.clamp(0.0, 1.0) * PI,
        }
    }

    /// Draws the tinted vector icon inside `rect` directly on `ui.painter()`.
    ///
    /// The icon geometry lives in a local `[0..16] x [0..16]` coordinate space centered at
    /// `(8, 8)`; it is scaled to `rect` and rotated around `rect.center()` by
    /// [`Self::rotation_radians`] with no rasterization, image loaders, or textures.
    pub fn paint_at(self, ui: &egui::Ui, rect: egui::Rect, tint: egui::Color32) {
        if rect.width() <= 0.5 || rect.height() <= 0.5 {
            return;
        }

        let painter = ui.painter();
        let scale = rect.width().min(rect.height()) / 16.0;
        let center = rect.center();
        let (sin_a, cos_a) = self.rotation_radians().sin_cos();

        let map = |x: f32, y: f32| {
            let dx = (x - 8.0) * scale;
            let dy = (y - 8.0) * scale;
            egui::pos2(
                center.x + dx * cos_a - dy * sin_a,
                center.y + dx * sin_a + dy * cos_a,
            )
        };

        match self {
            Self::Arrow(_) => {
                let stroke_w = (1.75 * scale).clamp(1.1, 3.0);
                let stroke = egui::Stroke::new(stroke_w, tint);
                let cap_r = stroke_w * 0.5;
                let shaft_base = map(8.0, 12.5);
                let shaft_tip = map(8.0, 3.5);
                painter.line_segment([shaft_base, shaft_tip], stroke);

                let p_left = map(4.25, 7.25);
                let p_right = map(11.75, 7.25);
                painter.add(egui::Shape::line(vec![p_left, shaft_tip, p_right], stroke));
                for pt in [shaft_base, p_left, shaft_tip, p_right] {
                    painter.circle_filled(pt, cap_r, tint);
                }
            }
            Self::Chevron { .. } => {
                let stroke_w = (1.85 * scale).clamp(1.1, 3.0);
                let stroke = egui::Stroke::new(stroke_w, tint);
                let cap_r = stroke_w * 0.5;
                let p_left = map(4.0, 6.0);
                let p_tip = map(8.0, 10.0);
                let p_right = map(12.0, 6.0);
                painter.add(egui::Shape::line(vec![p_left, p_tip, p_right], stroke));
                for pt in [p_left, p_tip, p_right] {
                    painter.circle_filled(pt, cap_r, tint);
                }
            }
        }
    }
}

/// Generates a crisp `size x size` RGBA squircle icon with violet-to-sky gradient
/// and two clean geometric lightning/deck triangles.
pub fn build_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let scale = size as f32 / 64.0;

    for y in 0..size {
        for x in 0..size {
            // Normalize into 64x64 coordinate space
            let fx = (x as f32 + 0.5) / scale;
            let fy = (y as f32 + 0.5) / scale;
            let cx = (fx - 32.0).abs();
            let cy = (fy - 32.0).abs();

            // Squircle signed distance approximation (radius 29, corner 14)
            let inner = 15.0f32;
            let corner_r = 14.0f32;
            let dx = (cx - inner).max(0.0);
            let dy = (cy - inner).max(0.0);
            let dist = (dx * dx + dy * dy).sqrt() - corner_r;

            let aa = 0.7 / scale.max(1.0);
            let alpha = if dist <= -aa {
                1.0
            } else if dist >= aa {
                0.0
            } else {
                0.5 - dist / (2.0 * aa)
            };

            let idx = ((y * size + x) * 4) as usize;
            if alpha <= 0.0 {
                continue;
            }

            let t = (fx + fy) / 128.0;
            let mut r = 13.0 + t * 20.0;
            let mut g = 15.0 + t * 18.0;
            let mut b = 22.0 + t * 38.0;

            if dist > -3.5 {
                let ring = ((dist + 3.5) / 3.5).clamp(0.0, 1.0);
                let grad_r = 124.0 * (1.0 - t) + 56.0 * t;
                let grad_g = 92.0 * (1.0 - t) + 189.0 * t;
                let grad_b = 255.0 * (1.0 - t) + 248.0 * t;
                r = r * (1.0 - ring * 0.85) + grad_r * ring * 0.85;
                g = g * (1.0 - ring * 0.85) + grad_g * ring * 0.85;
                b = b * (1.0 - ring * 0.85) + grad_b * ring * 0.85;
            }

            let in_deck_top = (15.0..=49.0).contains(&fx) && (16.0..=21.0).contains(&fy);
            let in_bolt_upper = (24.0..=34.5).contains(&fy)
                && (fx >= (36.0 - (fy - 24.0) * 0.9))
                && (fx <= 40.0);
            let in_bolt_lower = (31.5..=47.0).contains(&fy)
                && (fx >= 24.0)
                && (fx <= (39.0 - (fy - 31.5) * 0.9));

            if in_deck_top {
                r = 124.0 * (1.0 - t) + 56.0 * t;
                g = 92.0 * (1.0 - t) + 189.0 * t;
                b = 255.0 * (1.0 - t) + 248.0 * t;
            }
            if in_bolt_upper || in_bolt_lower {
                r = 245.0;
                g = 247.0;
                b = 252.0;
            }

            rgba[idx] = r.clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (alpha * 255.0).clamp(0.0, 255.0) as u8;
        }
    }

    rgba
}

/// Generates a crisp 64x64 RGBA icon for `eframe::NativeOptions`.
pub fn build_app_icon() -> egui::IconData {
    egui::IconData {
        rgba: build_icon_rgba(64),
        width: 64,
        height: 64,
    }
}

/// Exports a vector-rasterized `size x size` ShipDeck icon in binary PPM (P6) format
/// over an obsidian backdrop (for `.icns` conversion via `sips`/`iconutil` on macOS).
pub fn export_icon_ppm(path: &Path, size: u32) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create icon output directory: {e}"))?;
    }

    let rgba = build_icon_rgba(size);
    let mut file = fs::File::create(path)
        .map_err(|e| format!("Failed to create PPM icon {}: {e}", path.display()))?;
    write!(file, "P6\n{size} {size}\n255\n")
        .map_err(|e| format!("Failed to write PPM header: {e}"))?;

    let mut rgb = Vec::with_capacity((size * size * 3) as usize);
    for px in rgba.as_chunks::<4>().0 {
        let a = f32::from(px[3]) / 255.0;
        let bg = [13.0f32, 15.0f32, 20.0f32];
        rgb.push((f32::from(px[0]) * a + bg[0] * (1.0 - a)).round() as u8);
        rgb.push((f32::from(px[1]) * a + bg[1] * (1.0 - a)).round() as u8);
        rgb.push((f32::from(px[2]) * a + bg[2] * (1.0 - a)).round() as u8);
    }
    file.write_all(&rgb)
        .map_err(|e| format!("Failed to write PPM pixel bytes: {e}"))?;
    Ok(())
}
