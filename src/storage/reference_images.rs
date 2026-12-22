//! Local, immutable images referenced by Markdown in requirements.
//! Files are shared across copied tasks/passes and kept until Clear All Data.
use std::path::{Path, PathBuf};

use crate::model::mission::REFERENCE_IMAGE_PREFIX as PREFIX;
use image::{ImageEncoder, ImageFormat};
use uuid::Uuid;

pub const DIR_NAME: &str = "reference-images";
const MAX_PIXELS: usize = 16_777_216;
const MAX_DIMENSION: usize = 8192;

const SUFFIX: &str = ">)";

pub fn save(root: &Path, image: &egui::ColorImage) -> Result<PathBuf, String> {
    let [width, height] = image.size;
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || width
            .checked_mul(height)
            .is_none_or(|count| count > MAX_PIXELS || count != image.pixels.len())
    {
        return Err("Image is too large or invalid (up to 16 megapixels).".into());
    }
    let root = root.join(DIR_NAME);
    std::fs::create_dir_all(&root).map_err(|e| format!("Could not create image folder: {e}"))?;
    let root = root
        .canonicalize()
        .map_err(|e| format!("Could not resolve image folder: {e}"))?;
    let path = root.join(format!("{}.png", Uuid::new_v4()));
    if path.to_str().is_none_or(|p| p.contains(['\n', '\r', '>'])) {
        return Err("Image folder is not representable in Markdown.".into());
    }
    let pixels: Vec<_> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &pixels,
            width as u32,
            height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("Could not encode the pasted image: {e}"))?;
    super::toml_store::write_bytes_atomic(&path, &png)?;
    Ok(path)
}

pub fn markdown(path: &Path) -> String {
    format!("{PREFIX}{}{SUFFIX}", path.display())
}

/// Recognize only a UUID-named image directly inside our image folder. Never
/// preview arbitrary Markdown URLs or paths supplied by a pasted document.
pub fn parse_line(root: &Path, line: &str) -> Option<PathBuf> {
    let path = PathBuf::from(line.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?);
    let expected = root.join(DIR_NAME).canonicalize().ok()?;
    if path.parent()? != expected || path.extension()? != "png" {
        return None;
    }
    Uuid::parse_str(path.file_stem()?.to_str()?).ok()?;
    Some(path)
}

pub fn thumbnail(root: &Path, path: &Path) -> Result<egui::ColorImage, String> {
    if parse_line(root, &markdown(path)).as_deref() != Some(path) {
        return Err("Image is outside ShipDeck's reference folder.".into());
    }
    let meta = std::fs::symlink_metadata(path).map_err(|_| "Image unavailable.".to_string())?;
    if !meta.is_file() || meta.len() > (MAX_PIXELS as u64 * 5) {
        return Err("Image is not a valid local attachment.".into());
    }
    let mut reader =
        image::ImageReader::open(path).map_err(|_| "Image unavailable.".to_string())?;
    reader.set_format(ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION as u32);
    limits.max_image_height = Some(MAX_DIMENSION as u32);
    limits.max_alloc = Some(MAX_PIXELS as u64 * 4);
    reader.limits(limits);
    let rgba = reader
        .decode()
        .map_err(|_| "Image could not be decoded.".to_string())?
        .thumbnail(320, 180)
        .to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}
