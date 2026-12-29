use std::path::{Path, PathBuf};

use jiff::Timestamp;

use crate::model::{Mission, RepoProfile, mission::requirement_label};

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
/// `YYYY-MM-DD-<repo-slug>-<pr-or-title-slug>-<short-id>[-pass-N].md`
/// with sanitized ASCII lowercase + hyphens and bounded length.
pub fn mission_filename(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    date: Timestamp,
) -> String {
    let date_part = date.strftime("%Y-%m-%d").to_string();

    let repo_raw = repo
        .map(|r| {
            if !r.slug.trim().is_empty() {
                r.slug.as_str()
            } else {
                r.name.as_str()
            }
        })
        .filter(|s| !s.trim().is_empty())
        .or_else(|| mission.attached_repo_display_name())
        .unwrap_or("general");
    let repo_part = {
        let s = sanitize_slug_segment(repo_raw);
        if s.is_empty() {
            "general".to_string()
        } else {
            s
        }
    };

    let pr_or_title_raw = if !mission.pr_ref.trim().is_empty() && !mission.title.trim().is_empty() {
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
    } else if let Some(first_check) = mission.extra_checks.iter().find(|c| !c.trim().is_empty()) {
        requirement_label(first_check).to_string()
    } else if let Some(first_carried) = mission
        .carried_checks
        .iter()
        .find(|c| !c.text.trim().is_empty())
    {
        requirement_label(&first_carried.text).to_string()
    } else if !mission.active_chip_ids.is_empty() {
        mission.active_chip_ids.join("-")
    } else {
        "mission".to_string()
    };

    let target_part = {
        let s = sanitize_slug_segment(&pr_or_title_raw);
        if s.is_empty() {
            "mission".to_string()
        } else {
            s
        }
    };

    let pass_suffix = if mission.is_follow_up_pass() {
        format!("-pass-{}", mission.effective_pass_number())
    } else {
        String::new()
    };

    // Different tasks often share a branch or title. Give every brief the
    // same short ID used by report-back, even after truncating long slugs.
    let suffix = format!("-{}{pass_suffix}.md", &mission.id.to_string()[..8]);
    let available = MAX_SLUG_LEN - date_part.len() - suffix.len() - 2;
    let repo = &repo_part[..repo_part.len().min(available - 8)];
    let target = &target_part[..target_part.len().min(available - repo.len())];
    format!(
        "{date_part}-{}-{}{suffix}",
        repo.trim_end_matches('-'),
        target.trim_end_matches('-')
    )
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
