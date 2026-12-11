use crate::model::{Mission, Playbook, RepoProfile};

use super::agents_md::render_agents_md;
use super::substitute_vars;

pub fn render_claude_skill(
    playbook: &Playbook,
    repo: Option<&RepoProfile>,
) -> (String, String) {
    let slug = slugify(if playbook.slug.trim().is_empty() {
        &playbook.name
    } else {
        &playbook.slug
    });
    let name = if playbook.name.trim().is_empty() {
        "Playbook"
    } else {
        playbook.name.trim()
    };
    let description = if playbook.description.trim().is_empty() {
        format!("Reusable methodology for {name}.")
    } else {
        playbook.description.trim().to_string()
    };

    let mut content = format!(
        "---\nname: {}\ndescription: {}\n---\n\n# {name}\n\n",
        slug,
        yaml_quote(&description)
    );
    let mission = repo.map_or_else(Mission::default, |repo| Mission {
        repo_id: Some(repo.id),
        ..Default::default()
    });
    if !playbook.instructions.trim().is_empty() {
        content.push_str(&substitute_vars(
            playbook.instructions.trim(),
            &mission,
            repo,
        ));
        content.push_str("\n\n");
    }
    if !playbook.checklist.is_empty() {
        content.push_str("## Checklist\n\n");
        for item in playbook.checklist.iter().filter(|item| !item.trim().is_empty()) {
            content.push_str(&format!(
                "- [ ] {}\n",
                substitute_vars(item.trim(), &mission, repo)
            ));
        }
        content.push('\n');
    }
    if playbook.fresh_review {
        content.push_str(
            "## Fresh-Context Review\n\nAfter completing the work and verification, perform one independent read-only review of the final diff.\n\n",
        );
    }
    if !playbook.output_notes.trim().is_empty() {
        content.push_str("## Expected Summary\n\n");
        content.push_str(&substitute_vars(
            playbook.output_notes.trim(),
            &mission,
            repo,
        ));
        content.push('\n');
    }

    (format!(".claude/skills/{slug}/SKILL.md"), content)
}

pub fn render_cursor_rule(repo: &RepoProfile) -> (String, String) {
    let slug = slugify(if repo.slug.trim().is_empty() {
        &repo.name
    } else {
        &repo.slug
    });
    let repo_name = if repo.name.trim().is_empty() {
        "this repository"
    } else {
        repo.name.trim()
    };
    let content = format!(
        "---\ndescription: {}\nglobs: \"**/*\"\nalwaysApply: true\n---\n\n{}",
        yaml_quote(&format!("Repository guidance for {repo_name}")),
        render_agents_md(repo)
    );
    (format!(".cursor/rules/{slug}.mdc"), content)
}

fn slugify(value: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for character in value.trim().to_ascii_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "playbook".to_string()
    } else {
        slug
    }
}

fn yaml_quote(value: &str) -> String {
    let single_line = value.replace('\r', " ").replace('\n', " ");
    format!(
        "\"{}\"",
        single_line.replace('\\', "\\\\").replace('"', "\\\"")
    )
}
