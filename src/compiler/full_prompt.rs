use std::path::Path;

use crate::model::{Mission, RepoProfile};

use super::substitute_vars;

/// Renders the standalone copy-pasteable Full Prompt (for web/desktop agents without filesystem access)
/// starting directly with the mission brief (no booster banner or duplicated directives).
pub fn render_full_prompt(
    mission: &Mission,
    repo: Option<&RepoProfile>,
    mission_md: &str,
    mission_file_path: &Path,
) -> String {
    let mut out = String::with_capacity(mission_md.len() + 128);

    out.push_str(mission_md.trim_end());
    out.push_str(&format!(
        "\n\n---\n_Reference file (if local filesystem available): `{}`_\n",
        mission_file_path.display()
    ));

    substitute_vars(&out, mission, repo)
}
