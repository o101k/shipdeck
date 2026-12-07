use std::borrow::Cow;
use std::f32::consts::{FRAC_PI_2, PI};
use std::fs;
use std::io::Write;
use std::path::Path;

/// Unique byte URI for the bundled directional arrow SVG (`assets/icons/arrow.svg`).
pub const ARROW_SVG_URI: &str = "bytes://shipdeck/icons/arrow.svg";
/// Unique byte URI for the bundled disclosure chevron SVG (`assets/icons/chevron.svg`).
pub const CHEVRON_SVG_URI: &str = "bytes://shipdeck/icons/chevron.svg";

const ARROW_SVG_BYTES: &[u8] = include_bytes!("../../assets/icons/arrow.svg");
const CHEVRON_SVG_BYTES: &[u8] = include_bytes!("../../assets/icons/chevron.svg");

/// Ensures `egui_extras` SVG image loaders are installed on `ctx` once.
pub fn ensure_svg_loaders_installed(ctx: &egui::Context) {
    let flag_id = egui::Id::unique("shipdeck_svg_loaders_installed");
    let installed = ctx.data(|d| d.get_temp::<bool>(flag_id).unwrap_or(false));
    if !installed {
        egui_extras::install_image_loaders(ctx);
        ctx.data_mut(|d| d.insert_temp(flag_id, true));
    }
}

/// Cardinal orientation for the unified directional arrow SVG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// Vector SVG icons used across ShipDeck UI controls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiIcon {
    /// Single arrow SVG (`arrow.svg`, pointing Up by default), rotated/flipped by direction.
    Arrow(Direction),
    /// Single chevron SVG (`chevron.svg`, pointing Down by default), flipped `0..PI` as `open_progress` goes `0..1`.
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

    pub const fn uri(self) -> &'static str {
        match self {
            Self::Arrow(_) => ARROW_SVG_URI,
            Self::Chevron { .. } => CHEVRON_SVG_URI,
        }
    }

    pub fn source(self) -> egui::ImageSource<'static> {
        let (uri, bytes) = match self {
            Self::Arrow(_) => (ARROW_SVG_URI, ARROW_SVG_BYTES),
            Self::Chevron { .. } => (CHEVRON_SVG_URI, CHEVRON_SVG_BYTES),
        };
        egui::ImageSource::Bytes {
            uri: Cow::Borrowed(uri),
            bytes: egui::load::Bytes::Static(bytes),
        }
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

    /// Rasterizes and paints the tinted SVG icon inside `rect`.
    pub fn paint_at(self, ui: &egui::Ui, rect: egui::Rect, tint: egui::Color32) {
        if rect.width() <= 0.5 || rect.height() <= 0.5 {
            return;
        }
        ensure_svg_loaders_installed(ui.ctx());
        let mut img = egui::Image::new(self.source())
            .tint(tint)
            .show_loading_spinner(false);
        let angle = self.rotation_radians();
        if angle.abs() > 1e-4 {
            img = img.rotate(angle, egui::Vec2::splat(0.5));
        }
        img.paint_at(ui, rect);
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
