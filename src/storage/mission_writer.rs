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
/// `YYYY-MM-DD-<repo-slug>-<pr-or-title-slug>.md`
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

    let (pr_or_title_raw, append_short_id) =
        if !mission.pr_ref.trim().is_empty() && !mission.title.trim().is_empty() {
            let pr_clean = sanitize_slug_segment(&mission.pr_ref);
            let title_clean = sanitize_slug_segment(&mission.title);
            let raw = if title_clean.contains(&pr_clean) {
                mission.title.clone()
            } else {
                format!("pr-{}-{}", mission.pr_ref, mission.title)
            };
            (raw, false)
        } else if !mission.pr_ref.trim().is_empty() {
            (format!("pr-{}", mission.pr_ref), false)
        } else if !mission.title.trim().is_empty() {
            (mission.title.clone(), false)
        } else if !mission.branch.trim().is_empty() {
            (mission.branch.clone(), false)
        } else if let Some(first_check) = mission
            .extra_checks
            .iter()
            .find(|c| !c.trim().is_empty())
        {
            (requirement_label(first_check).to_string(), true)
        } else if let Some(first_carried) = mission
            .carried_checks
            .iter()
            .find(|c| !c.text.trim().is_empty())
        {
            (requirement_label(&first_carried.text).to_string(), true)
        } else if !mission.active_chip_ids.is_empty() {
            (mission.active_chip_ids.join("-"), true)
        } else {
            ("mission".to_string(), true)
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

    let prefix = format!("{date_part}-{repo_part}-");
    let max_body = MAX_SLUG_LEN.saturating_sub(prefix.len() + pass_suffix.len() + 3); // 3 for ".md"
    let bounded_target = if append_short_id {
        let short_id = &mission.id.to_string()[..8];
        let suffix_len = short_id.len() + 1; // "-<8 hex chars>"
        let max_stem = max_body.saturating_sub(suffix_len).max(8);
        let mut stem = target_part;
        if stem.len() > max_stem {
            stem.truncate(max_stem);
            while stem.ends_with('-') {
                stem.pop();
            }
        }
        if stem.is_empty() {
            format!("mission-{short_id}")
        } else {
            format!("{stem}-{short_id}")
        }
    } else {
        let mut stem = target_part;
        if stem.len() > max_body {
            stem.truncate(max_body.max(8));
            while stem.ends_with('-') {
                stem.pop();
            }
        }
        if stem.is_empty() {
            "mission".to_string()
        } else {
            stem
        }
    };

    format!("{prefix}{bounded_target}{pass_suffix}.md")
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
