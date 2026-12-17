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

const APP_ICON_BASE_SIZE: u32 = 128;
const APP_ICON_128_RGBA: &[u8] = include_bytes!("../../assets/icon/app_icon_128.rgba");

/// Returns a `size x size` RGBA buffer of the ShipDeck app icon, resampled from
/// the embedded 128x128 transparent-squircle icon asset.
pub fn build_icon_rgba(size: u32) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    if size == APP_ICON_BASE_SIZE {
        return APP_ICON_128_RGBA.to_vec();
    }

    let src_size = APP_ICON_BASE_SIZE as usize;
    let dst_size = size as usize;
    let mut out = vec![0u8; dst_size * dst_size * 4];
    let scale = src_size as f32 / dst_size as f32;

    for y in 0..dst_size {
        let sy = ((y as f32 + 0.5) * scale - 0.5).clamp(0.0, (src_size - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_size - 1);
        let fy = sy - y0 as f32;

        for x in 0..dst_size {
            let sx = ((x as f32 + 0.5) * scale - 0.5).clamp(0.0, (src_size - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(src_size - 1);
            let fx = sx - x0 as f32;

            let i00 = (y0 * src_size + x0) * 4;
            let i10 = (y0 * src_size + x1) * 4;
            let i01 = (y1 * src_size + x0) * 4;
            let i11 = (y1 * src_size + x1) * 4;

            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;

            let dst = (y * dst_size + x) * 4;
            for c in 0..4 {
                let v = f32::from(APP_ICON_128_RGBA[i00 + c]) * w00
                    + f32::from(APP_ICON_128_RGBA[i10 + c]) * w10
                    + f32::from(APP_ICON_128_RGBA[i01 + c]) * w01
                    + f32::from(APP_ICON_128_RGBA[i11 + c]) * w11;
                out[dst + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    out
}

/// Returns the embedded 128x128 RGBA app icon for `eframe::NativeOptions`.
pub fn build_app_icon() -> egui::IconData {
    egui::IconData {
        rgba: APP_ICON_128_RGBA.to_vec(),
        width: APP_ICON_BASE_SIZE,
        height: APP_ICON_BASE_SIZE,
    }
}

/// Exports a `size x size` ShipDeck icon in binary PPM (P6) format over an obsidian backdrop.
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
