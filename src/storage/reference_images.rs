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

fn lowercase_extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

#[cfg(target_os = "macos")]
fn is_macos_convertible_extension(ext: &str) -> bool {
    matches!(
        ext,
        "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tiff" | "tif" | "heic"
    )
}

/// Returns whether a dropped file path has an image extension supported on this platform.
pub fn is_supported_image_path(path: &Path) -> bool {
    let Some(ext) = lowercase_extension(path) else {
        return false;
    };
    #[cfg(target_os = "macos")]
    {
        ext == "png" || is_macos_convertible_extension(&ext)
    }
    #[cfg(not(target_os = "macos"))]
    {
        ext == "png"
    }
}

fn decode_png_file(path: &Path) -> Result<egui::ColorImage, String> {
    let meta = std::fs::metadata(path)
        .map_err(|_| "Image file could not be read.".to_string())?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > (MAX_PIXELS as u64 * 5) {
        return Err("Image is empty, not a regular file, or too large (up to 16 megapixels).".into());
    }
    let reader = image::ImageReader::open(path).map_err(|_| "Image file could not be opened.".to_string())?;
    decode_png(reader)
}

pub(crate) fn save_png(root: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    save(root, &decode_png(reader)?)
}

fn decode_png<R: std::io::BufRead + std::io::Seek>(mut reader: image::ImageReader<R>) -> Result<egui::ColorImage, String> {
    reader.set_format(ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION as u32);
    limits.max_image_height = Some(MAX_DIMENSION as u32);
    limits.max_alloc = Some(MAX_PIXELS as u64 * 4);
    reader.limits(limits);
    let rgba = reader
        .decode()
        .map_err(|_| "Image could not be decoded as a valid PNG.".to_string())?
        .to_rgba8();
    let width = rgba.width() as usize;
    let height = rgba.height() as usize;
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || width
            .checked_mul(height)
            .is_none_or(|count| count > MAX_PIXELS)
    {
        return Err("Image is too large or invalid (up to 16 megapixels).".into());
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [width, height],
        rgba.as_raw(),
    ))
}

#[cfg(target_os = "macos")]
struct TempFileGuard(PathBuf);

#[cfg(target_os = "macos")]
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Validates and imports a local image file into ShipDeck's `reference-images/` directory as a
/// normalized UUID-named PNG.
pub fn save_from_file(root: &Path, source: &Path) -> Result<PathBuf, String> {
    let meta = std::fs::metadata(source)
        .map_err(|_| "Dropped image file could not be read.".to_string())?;
    if !meta.is_file() {
        return Err("Dropped item is not a regular file.".into());
    }
    if meta.len() == 0 || meta.len() > (MAX_PIXELS as u64 * 5) {
        return Err("Image file is empty or too large (up to 16 megapixels).".into());
    }

    let ext = lowercase_extension(source).unwrap_or_default();
    if ext == "png" {
        let color_image = decode_png_file(source)?;
        return save(root, &color_image);
    }

    #[cfg(target_os = "macos")]
    {
        if !is_macos_convertible_extension(&ext) {
            return Err(
                "Unsupported file type. Drop a PNG, JPG, WebP, GIF, BMP, TIFF, or HEIC image."
                    .into(),
            );
        }
        let temp_png = std::env::temp_dir().join(format!("shipdeck-sips-{}.png", Uuid::new_v4()));
        let _guard = TempFileGuard(temp_png.clone());
        let status = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "png"])
            .arg(source)
            .arg("--out")
            .arg(&temp_png)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| format!("Could not invoke sips to convert dropped image: {e}"))?;
        if !status.success() {
            return Err("Could not convert dropped image to PNG.".into());
        }
        let color_image = decode_png_file(&temp_png)?;
        save(root, &color_image)
    }

    #[cfg(not(target_os = "macos"))]
    {
        Err("Only PNG images can be dropped on this platform (or paste an image with Ctrl+V)."
            .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("shipdeck-{label}-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_sample_png(path: &Path) {
        let mut png = Vec::new();
        let pixels: [u8; 16] = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, 2, 2, image::ExtendedColorType::Rgba8)
            .expect("encode sample png");
        std::fs::write(path, png).expect("write sample png");
    }

    #[test]
    fn supported_image_path_checks_png_case_insensitively() {
        assert!(is_supported_image_path(Path::new("/tmp/mockup.png")));
        assert!(is_supported_image_path(Path::new("/tmp/MOCKUP.PNG")));
        assert!(!is_supported_image_path(Path::new("/tmp/notes.txt")));
        assert!(!is_supported_image_path(Path::new("/tmp/no_extension")));
    }

    #[test]
    fn save_from_file_imports_valid_png_with_uuid_name() {
        let dir = TempDirGuard::new("ref-img-valid");
        let source = dir.path().join("dropped.png");
        write_sample_png(&source);

        let saved = save_from_file(dir.path(), &source).expect("valid png should import");
        assert!(saved.exists());
        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(
            parse_line(dir.path(), &markdown(&saved)).as_deref(),
            Some(saved.as_path())
        );

        let decoded = decode_png_file(&saved).expect("saved image should decode as png");
        assert_eq!(decoded.size, [2, 2]);

        let thumb = thumbnail(dir.path(), &saved).expect("imported image should render thumbnail");
        assert!(thumb.size[0] > 0 && thumb.size[0] <= 320);
        assert!(thumb.size[1] > 0 && thumb.size[1] <= 180);
    }

    #[test]
    fn save_from_file_rejects_non_image_and_corrupt_files() {
        let dir = TempDirGuard::new("ref-img-invalid");

        let txt = dir.path().join("notes.txt");
        std::fs::write(&txt, "not an image").expect("write txt");
        assert!(save_from_file(dir.path(), &txt).is_err());

        let fake_png = dir.path().join("corrupt.png");
        std::fs::write(&fake_png, b"this is not png data").expect("write fake png");
        assert!(save_from_file(dir.path(), &fake_png).is_err());

        assert!(save_from_file(dir.path(), dir.path()).is_err());
        assert!(save_from_file(dir.path(), &dir.path().join("missing.png")).is_err());
    }
}
