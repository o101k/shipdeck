//! Images are immutable. Resolve only UUIDs already linked from this pass.
//! No arbitrary source paths, URL fetches or raw managed paths on the wire.
use super::catalog::{Catalog, Mode::*, Result};
use crate::{
    model::{Mission, mission::REFERENCE_IMAGE_PREFIX},
    storage::reference_images as images,
};
use base64::prelude::*;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Add {
    task_id: Uuid,
    requirement_index: usize,
    png_base64: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Get {
    task_id: Uuid,
    image_id: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Remove {
    task_id: Uuid,
    requirement_index: usize,
    image_id: Uuid,
}

fn managed(root: &Path) -> bool {
    let dir = root.join(images::DIR_NAME);
    match fs::symlink_metadata(dir) {
        Ok(meta) => meta.is_dir(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}
fn linked(root: &Path, m: &Mission) -> BTreeMap<Uuid, PathBuf> {
    if !managed(root) {
        return BTreeMap::new();
    }
    m.extra_checks
        .iter()
        .map(String::as_str)
        .chain(m.carried_checks.iter().map(|c| c.text.as_str()))
        .flat_map(str::lines)
        .filter_map(|line| {
            let path = images::parse_line(root, line.trim())?;
            let id = path.file_stem()?.to_str()?.parse().ok()?;
            Some((id, path))
        })
        .collect()
}
fn marker(id: Uuid) -> String {
    format!("![Reference image](shipdeck-image:{id})")
}
pub(super) fn expose(root: &Path, m: &mut Mission) -> Vec<Uuid> {
    let paths = linked(root, m);
    for text in m
        .extra_checks
        .iter_mut()
        .chain(m.carried_checks.iter_mut().map(|c| &mut c.text))
    {
        for (id, path) in &paths {
            *text = text.replace(&images::markdown(path), &marker(*id));
        }
        if text.contains(REFERENCE_IMAGE_PREFIX) {
            *text = text
                .lines()
                .map(|line| {
                    if line.contains(REFERENCE_IMAGE_PREFIX) {
                        "[Unavailable image]"
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    paths.into_keys().collect()
}
pub(super) fn restore(root: &Path, m: &Mission, checks: &mut [String]) -> Result<()> {
    let paths = linked(root, m);
    for text in checks {
        if text.trim().is_empty() || text.contains(REFERENCE_IMAGE_PREFIX) {
            return Err("Use image_add for managed images and supply nonempty requirements");
        }
        for (id, path) in &paths {
            *text = text.replace(&marker(*id), &images::markdown(path));
        }
        if text.contains("shipdeck-image:") {
            return Err("Unknown image on this pass");
        }
    }
    Ok(())
}

pub(super) fn register(t: &mut Catalog) {
    t.add("image_add", Write, "Append a base64 PNG (max 4 MiB) to an existing zero-based requirement. Shared immutable copy.", |c, a: Add| {
        let i = c.index(a.task_id)?;
        let check = c.data.missions[i]
            .extra_checks
            .get_mut(a.requirement_index)
            .ok_or("Invalid requirement_index")?;
        let root = c.store.root_dir();
        if !managed(root) {
            return Err("Unsafe image directory");
        }
        let bytes = BASE64_STANDARD
            .decode(a.png_base64)
            .map_err(|_| "Invalid base64")?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err("PNG too large");
        }
        let path = images::save_png(root, &bytes)
            .map_err(|_| "Invalid or oversized PNG, or storage unavailable")?;
        check.push('\n');
        check.push_str(&images::markdown(&path));
        Ok(json!({"image_id":path.file_stem().and_then(|s|s.to_str())}))
    });
    t.add(
        "image_get",
        Read,
        "Read a managed PNG by image_id from task_get, scoped to that pass. Up to 16 MiB.",
        |c, a: Get| {
            let paths = linked(c.store.root_dir(), c.task(a.task_id)?);
            let path = paths.get(&a.image_id).ok_or("Image not linked to task")?;
            if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
            {
                return Err("Image is unavailable or too large");
            }
            let png = fs::read(path).map_err(|_| "Image unavailable")?;
            if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err("Invalid PNG");
            }
            Ok(json!({"png_base64":BASE64_STANDARD.encode(png)}))
        },
    );
    t.add("image_remove", Write, "Unlink a managed image from one zero-based requirement. The file and other tasks remain intact.", |c, a: Remove| {
        let i = c.index(a.task_id)?;
        let m = &mut c.data.missions[i];
        let paths = linked(c.store.root_dir(), m);
        let path = paths.get(&a.image_id).ok_or("Image not linked to task")?;
        let text = m
            .extra_checks
            .get_mut(a.requirement_index)
            .ok_or("Invalid requirement_index")?;
        let target = images::markdown(path);
        if !text.lines().any(|s| s.trim() == target) {
            return Err("Image not linked to requirement");
        }
        *text = text
            .lines()
            .filter(|s| s.trim() != target)
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            m.extra_checks.remove(a.requirement_index);
        }
        Ok(json!({"unlinked":a.image_id}))
    });
}
