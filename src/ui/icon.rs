use std::fs;
use std::io::Write;
use std::path::Path;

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

/// Exports a vector-rasterized `size x size` SquadDeck icon in binary PPM (P6) format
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
