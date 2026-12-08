use std::path::Path;

use crate::model::{Mission, RepoProfile};

use super::substitute_vars;

/// Renders the standalone copy-pasteable Full Prompt (for web/desktop agents without filesystem access)
/// without duplicating the directive, focus chips, or model policy already present in `mission_md`.
pub fn render_full_prompt(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    mission_md: &str,
    mission_file_path: &Path,
) -> String {
    let mut out = String::with_capacity(mission_md.len() + 256);

    out.push_str("# SQUADDECK ORCHESTRATION DISPATCH\n\n");
    out.push_str(&format!(
        "_Self-contained mission brief (reference file if local filesystem available: `{}`)._\n\n---\n\n",
        mission_file_path.display()
    ));
    out.push_str(mission_md);

    substitute_vars(&out, mission, repo)
}
