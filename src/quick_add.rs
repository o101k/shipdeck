use uuid::Uuid;

use crate::model::RepoProfile;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickAddParsed {
    pub title: String,
    pub pr_ref: String,
    pub branch: String,
    pub matched_repo_id: Option<Uuid>,
}

/// Parses fast capture lines into structured mission fields:
/// - `"https://github.com/org/acme-api-rust/pull/418"` -> `pr_ref: "#418"`, `title: "PR #418"`, matches `acme-api-rust`
/// - `"#418 Stripe webhook idempotency"` -> `pr_ref: "#418"`, `title: "PR #418: Stripe webhook idempotency"`
/// - `"feat/auth-modal fix focus trap"` -> `branch: "feat/auth-modal"`, `title: "feat/auth-modal fix focus trap"`
/// - plain text -> `title: text`
pub fn parse_quick_add(input: &str, repos: &[RepoProfile]) -> QuickAddParsed {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return QuickAddParsed::default();
    }

    if let Some(url_parsed) = try_parse_pr_url(trimmed, repos) {
        return url_parsed;
    }

    if let Some(pr_parsed) = try_parse_pr_ref(trimmed, repos) {
        return pr_parsed;
    }

    if let Some(branch_parsed) = try_parse_branch_lead(trimmed, repos) {
        return branch_parsed;
    }

    QuickAddParsed {
        title: trimmed.to_string(),
        pr_ref: String::new(),
        branch: String::new(),
        matched_repo_id: match_repo_from_text(trimmed, repos),
    }
}

fn try_parse_pr_url(input: &str, repos: &[RepoProfile]) -> Option<QuickAddParsed> {
    let lower = input.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }

    // Split optional trailing notes after the URL token.
    let mut parts = input.splitn(2, char::is_whitespace);
    let url_token = parts.next()?.trim_end_matches('/');
    let trailing_title = parts.next().map(str::trim).unwrap_or("");

    let clean_url = url_token
        .split(['?', '#'])
        .next()
        .unwrap_or(url_token)
        .trim_end_matches('/');
    let segments: Vec<&str> = clean_url.split('/').collect();

    // Look for `/pull/<number>` (GitHub) or `/merge_requests/<number>` (GitLab) or `/pulls/<number>` (Gitea/Forgejo).
    let mut pr_number: Option<&str> = None;
    let mut repo_segment: Option<&str> = None;

    for idx in 0..segments.len() {
        let seg = segments[idx];
        if (seg == "pull" || seg == "pulls" || seg == "merge_requests")
            && let Some(num) = segments.get(idx + 1)
            && !num.is_empty()
            && num.chars().all(|c| c.is_ascii_digit())
        {
            pr_number = Some(num);
            if idx >= 1 {
                repo_segment = Some(segments[idx - 1]);
            }
            break;
        }
    }

    let pr_num = pr_number?;
    let pr_ref = format!("#{pr_num}");
    let matched_repo_id = repo_segment
        .and_then(|name| match_repo_by_name_or_url(name, clean_url, repos))
        .or_else(|| match_repo_from_text(clean_url, repos));

    let title = if trailing_title.is_empty() {
        format!("PR {pr_ref}")
    } else {
        format!("PR {pr_ref}: {trailing_title}")
    };

    Some(QuickAddParsed {
        title,
        pr_ref,
        branch: String::new(),
        matched_repo_id,
    })
}

fn try_parse_pr_ref(input: &str, repos: &[RepoProfile]) -> Option<QuickAddParsed> {
    let rest = input.strip_prefix('#')?;
    let digits_len = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits_len == 0 {
        return None;
    }

    let digits = &rest[..digits_len];
    let after = rest[digits_len..].trim_start();
    // Ensure `#123` is followed by end-of-string or whitespace/punctuation, not `#123abc`.
    if let Some(first_after) = rest[digits_len..].chars().next()
        && first_after.is_ascii_alphanumeric()
    {
        return None;
    }

    let pr_ref = format!("#{digits}");
    let clean_desc = after.trim_start_matches([':', '-', ' ']).trim();
    let title = if clean_desc.is_empty() {
        format!("PR {pr_ref}")
    } else {
        format!("PR {pr_ref}: {clean_desc}")
    };

    Some(QuickAddParsed {
        title,
        pr_ref,
        branch: String::new(),
        matched_repo_id: match_repo_from_text(input, repos),
    })
}

fn try_parse_branch_lead(input: &str, repos: &[RepoProfile]) -> Option<QuickAddParsed> {
    let first_token = input.split_whitespace().next()?;
    let looks_like_branch = first_token.contains('/')
        && !first_token.starts_with('/')
        && !first_token.contains("://")
        && first_token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));

    if !looks_like_branch {
        return None;
    }

    Some(QuickAddParsed {
        title: input.to_string(),
        pr_ref: String::new(),
        branch: first_token.to_string(),
        matched_repo_id: match_repo_from_text(input, repos),
    })
}

fn match_repo_by_name_or_url(
    repo_segment: &str,
    full_url: &str,
    repos: &[RepoProfile],
) -> Option<Uuid> {
    let seg_lower = repo_segment.to_ascii_lowercase();
    let url_lower = full_url.to_ascii_lowercase();

    for repo in repos {
        let slug_lower = repo.slug.to_ascii_lowercase();
        let name_lower = repo.name.to_ascii_lowercase();
        if (!slug_lower.is_empty() && slug_lower == seg_lower)
            || (!name_lower.is_empty() && name_lower == seg_lower)
        {
            return Some(repo.id);
        }
        if !repo.remote_url.is_empty() {
            let remote_clean = repo
                .remote_url
                .trim_end_matches('/')
                .trim_end_matches(".git")
                .to_ascii_lowercase();
            if !remote_clean.is_empty() && url_lower.starts_with(&remote_clean) {
                return Some(repo.id);
            }
        }
    }
    None
}

fn match_repo_from_text(text: &str, repos: &[RepoProfile]) -> Option<Uuid> {
    let lower = text.to_ascii_lowercase();
    for repo in repos {
        let slug_lower = repo.slug.to_ascii_lowercase();
        let name_lower = repo.name.to_ascii_lowercase();
        if (!slug_lower.is_empty() && lower.contains(&slug_lower))
            || (!name_lower.is_empty() && lower.contains(&name_lower))
        {
            return Some(repo.id);
        }
    }
    None
}
