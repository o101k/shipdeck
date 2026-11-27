use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::model::{Mission, RepoProfile};

use super::toml_store::write_bytes_atomic;

const MAX_SLUG_LEN: usize = 80;

/// Sanitizes arbitrary text into ASCII lowercase + single hyphens.
pub fn sanitize_slug_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_hyphen = true; // suppresses leading hyphen

    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_hyphen = false;
        } else if !prev_hyphen {
            out.push('-');
            prev_hyphen = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Generates a deterministic filename of the form:
/// `YYYY-MM-DD-<repo-slug>-<pr-or-title-slug>.md`
/// with sanitized ASCII lowercase + hyphens and bounded length.
pub fn mission_filename(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    date: DateTime<Utc>,
) -> String {
    let date_part = date.format("%Y-%m-%d").to_string();

    let repo_raw = repo
        .map(|r| {
            if !r.slug.trim().is_empty() {
                r.slug.as_str()
            } else {
                r.name.as_str()
            }
        })
        .unwrap_or("general");
    let repo_part = {
        let s = sanitize_slug_segment(repo_raw);
        if s.is_empty() {
            "general".to_string()
        } else {
            s
        }
    };

    let pr_or_title_raw = if !mission.pr_ref.trim().is_empty() && !mission.title.trim().is_empty()
    {
        let pr_clean = sanitize_slug_segment(&mission.pr_ref);
        let title_clean = sanitize_slug_segment(&mission.title);
        if title_clean.contains(&pr_clean) {
            mission.title.clone()
        } else {
            format!("pr-{}-{}", mission.pr_ref, mission.title)
        }
    } else if !mission.pr_ref.trim().is_empty() {
        format!("pr-{}", mission.pr_ref)
    } else if !mission.title.trim().is_empty() {
        mission.title.clone()
    } else if !mission.branch.trim().is_empty() {
        mission.branch.clone()
    } else if let Some(first_check) = mission
        .extra_checks
        .iter()
        .find(|c| !c.trim().is_empty())
    {
        first_check.clone()
    } else if !mission.active_chip_ids.is_empty() {
        let short_id = &mission.id.to_string()[..8];
        format!("{}-{short_id}", mission.active_chip_ids.join("-"))
    } else {
        let short_id = &mission.id.to_string()[..8];
        format!("review-{short_id}")
    };

    let target_part = {
        let s = sanitize_slug_segment(&pr_or_title_raw);
        if s.is_empty() {
            "mission".to_string()
        } else {
            s
        }
    };

    let prefix = format!("{date_part}-{repo_part}-");
    let max_body = MAX_SLUG_LEN.saturating_sub(prefix.len() + 3); // 3 for ".md"
    let mut bounded_target = target_part;
    if bounded_target.len() > max_body {
        bounded_target.truncate(max_body.max(8));
        while bounded_target.ends_with('-') {
            bounded_target.pop();
        }
    }
    if bounded_target.is_empty() {
        bounded_target = "mission".to_string();
    }

    format!("{prefix}{bounded_target}.md")
}

/// Atomically writes compiled mission markdown into `<missions_dir>/<slug>.md`.
pub fn write_mission_file(
    missions_dir: &Path,
    filename: &str,
    markdown_content: &str,
) -> Result<PathBuf, String> {
    let target = missions_dir.join(filename);
    write_bytes_atomic(&target, markdown_content.as_bytes())?;
    Ok(target)
}
