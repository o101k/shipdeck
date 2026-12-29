use super::catalog::{Catalog, Context, Empty, Mode::*, Result, fingerprint};
use crate::{
    compiler,
    model::{Playbook, RepoProfile, ThemeMode},
    presets, repo_inspect,
};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RepoId {
    repo_id: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PlaybookId {
    playbook_id: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RepoFields {
    name: Option<String>,
    slug: Option<String>,
    default_base_branch: Option<String>,
    tech_stack: Option<Vec<String>>,
    conventions: Option<String>,
    architecture_notes: Option<String>,
    sensitive_paths: Option<Vec<String>>,
    verification_notes: Option<String>,
    environment_constraints: Option<String>,
    has_agents_md: Option<bool>,
    default_playbook_id: Option<Uuid>,
    clear_default_playbook: Option<bool>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveRepo {
    repo_id: Option<Uuid>,
    fields: RepoFields,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PlaybookFields {
    name: Option<String>,
    slug: Option<String>,
    description: Option<String>,
    category: Option<String>,
    instructions: Option<String>,
    checklist: Option<Vec<String>>,
    fresh_review: Option<bool>,
    output_notes: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SavePlaybook {
    playbook_id: Option<Uuid>,
    fields: PlaybookFields,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Starter {
    slug: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Skill {
    playbook_id: Uuid,
    repo_id: Option<Uuid>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct DeleteRepo {
    repo_id: Uuid,
    confirm_delete: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct DeletePlaybook {
    playbook_id: Uuid,
    confirm_delete: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    theme: Option<ThemeMode>,
    auto_copy_on_dispatch: Option<bool>,
    auto_mark_dispatched_on_copy: Option<bool>,
    default_sprint_minutes: Option<u16>,
    hide_done_in_queue: Option<bool>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Target {
    target_id: String,
    enabled: bool,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Attach {
    repo_id: Uuid,
    task_id: Uuid,
    checkout_id: String,
}

pub(super) fn public_repo(r: &RepoProfile) -> RepoProfile {
    RepoProfile {
        sensitive_paths: r
            .sensitive_paths
            .iter()
            .filter(|p| super::tasks::relative(p))
            .cloned()
            .collect(),
        local_path: None,
        remote_url: String::new(),
        commands: Default::default(),
        custom_vars: Vec::new(),
        ..r.clone()
    }
}

pub(super) fn edit_repo(c: &Context, r: &mut RepoProfile, f: RepoFields) -> Result<()> {
    if let Some(id) = f.default_playbook_id {
        c.playbook(id)?;
        r.default_playbook_id = Some(id);
    }
    if f.clear_default_playbook == Some(true) {
        r.default_playbook_id = None
    }
    patch!(
        r,
        f,
        name,
        slug,
        default_base_branch,
        tech_stack,
        conventions,
        architecture_notes,
        sensitive_paths,
        verification_notes,
        environment_constraints,
        has_agents_md
    );
    Ok(())
}

fn settings(c: &Context) -> Value {
    let s = &c.data.settings;
    json!({"theme":s.theme,"auto_copy_on_dispatch":s.auto_copy_on_dispatch,
        "auto_mark_dispatched_on_copy":s.auto_mark_dispatched_on_copy,"default_sprint_minutes":s.default_sprint_minutes,
        "hide_done_in_queue":s.hide_done_in_queue,
        "open_targets":s.open_targets.iter().filter(|t|t.is_builtin()).map(|t|json!({"target_id":t.id,"label":t.label,"enabled":t.enabled})).collect::<Vec<_>>()})
}

fn workspace(c: &Context, id: Uuid) -> Result<repo_inspect::GitWorkspaceInfo> {
    let dir = c
        .repo(id)?
        .local_path
        .as_deref()
        .filter(|p| p.is_absolute())
        .ok_or("Link a trusted checkout in ShipDeck first")?;
    repo_inspect::inspect_git_workspace(dir).map_err(|_| "Checkout unavailable")
}

pub(super) fn register(t: &mut Catalog) {
    t.add(
        "repo_list",
        Read,
        "List repository IDs, names and whether a local folder is linked.",
        |c, _: Empty| {
            let profiles = c
                .data
                .repos
                .iter()
                .map(|r| {
                    json!({
                        "repo_id":r.id,"name":r.name,"slug":r.slug,"linked":r.local_path.is_some()
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!(profiles))
        },
    );
    t.add("repo_get", Read, "Read a repository profile, verification guidance and default playbook. Private fields are withheld.", |c, a: RepoId| {
        Ok(json!(public_repo(c.repo(a.repo_id)?)))
    });
    t.add("repo_save", Write, "Create a named profile, or patch supplied fields on an existing repo_id. Verification notes are Markdown.", |c, a: SaveRepo| {
        let mut r = match a.repo_id {
            Some(id) => c.repo(id)?.clone(),
            None => RepoProfile::default(),
        };
        edit_repo(c, &mut r, a.fields)?;
        if r.name.trim().is_empty() {
            return Err("Repository name required");
        }
        if r.slug.is_empty() {
            r.slug = crate::storage::mission_writer::sanitize_slug_segment(&r.name)
        }
        let id = r.id;
        if let Some(saved) = c.data.repos.iter_mut().find(|p| p.id == id) {
            *saved = r
        } else {
            c.data.repos.push(r)
        }
        Ok(json!({"repo_id":id}))
    });
    t.add("repo_delete", Delete, "Delete an unused profile only after explicit user approval. Repeat repo_id in confirm_delete. Leaves files intact.", |c, a: DeleteRepo| {
        c.repo(a.repo_id)?;
        if a.repo_id != a.confirm_delete
            || c.data.missions.iter().any(|m| m.repo_id == Some(a.repo_id))
        {
            return Err("Confirmation missing or repository still referenced");
        }
        c.data.repos.retain(|r| r.id != a.repo_id);
        Ok(json!({"deleted":a.repo_id}))
    });
    t.add(
        "repo_export",
        Read,
        "Render evergreen AGENTS.md and Cursor rules as text, without writing repository files.",
        |c, a: RepoId| {
        let r=public_repo(c.repo(a.repo_id)?);
        Ok(json!({"agents_md":compiler::render_agents_md(&r),"cursor_rule":compiler::render_cursor_rule(&r).1}))
    });
    t.add(
        "playbook_list",
        Read,
        "List saved playbooks and available starter templates by slug.",
        |c, _: Empty| {
            let mut starters = presets::starter_playbooks_catalog()
                .into_iter()
                .map(|p| json!(p))
                .collect::<Vec<_>>();
            for s in &mut starters {
                s.as_object_mut().unwrap().remove("id");
            }
            Ok(json!({"saved":c.data.playbooks,"starters":starters}))
        },
    );
    t.add(
        "playbook_get",
        Read,
        "Read one playbook with its checklist and output format.",
        |c, a: PlaybookId| Ok(json!(c.playbook(a.playbook_id)?)),
    );
    t.add(
        "playbook_install",
        Write,
        "Add one starter template from playbook_list by slug.",
        |c, a: Starter| {
            let p = presets::starter_playbooks_catalog()
                .into_iter()
                .find(|p| p.slug == a.slug)
                .ok_or("Unknown starter slug")?;
            if c.data.playbooks.iter().any(|s| s.slug == a.slug) {
                return Err("Slug already installed");
            }
            let id = p.id;
            c.data.playbooks.push(p);
            Ok(json!({"playbook_id":id}))
        },
    );
    t.add("playbook_save", Write, "Create a named playbook or patch an existing playbook_id. Replace checklist in desired order.", |c, a: SavePlaybook| {
        let mut p = match a.playbook_id {
            Some(id) => c.playbook(id)?.clone(),
            None => Playbook {
                id: Uuid::new_v4(),
                ..Default::default()
            },
        };
        patch!(
            p,
            a.fields,
            name,
            slug,
            description,
            category,
            instructions,
            checklist,
            fresh_review,
            output_notes
        );
        if p.name.trim().is_empty() {
            return Err("Playbook name required");
        }
        if p.slug.is_empty() {
            p.slug = crate::storage::mission_writer::sanitize_slug_segment(&p.name)
        }
        let id = p.id;
        if let Some(saved) = c.data.playbooks.iter_mut().find(|item| item.id == id) {
            *saved = p
        } else {
            c.data.playbooks.push(p)
        }
        Ok(json!({"playbook_id":id}))
    });
    t.add(
        "playbook_export",
        Read,
        "Render a Claude Skill as text, optionally for a repository.",
        |c, a: Skill| {
        let r=a.repo_id.map(|id|c.repo(id).map(public_repo)).transpose()?;
        Ok(json!({"skill":compiler::render_claude_skill(c.playbook(a.playbook_id)?,r.as_ref()).1}))
    });
    t.add(
        "playbook_delete",
        Delete,
        "Delete an unused playbook with explicit user approval. Repeat its UUID in confirm_delete.",
        |c, a: DeletePlaybook| {
            let id = a.playbook_id;
            c.playbook(id)?;
            if id != a.confirm_delete
                || c.data.missions.iter().any(|m| {
                    m.playbook_id == Some(id)
                        || m.inline_repo
                            .as_ref()
                            .is_some_and(|r| r.default_playbook_id == Some(id))
                })
                || c.data
                    .repos
                    .iter()
                    .any(|r| r.default_playbook_id == Some(id))
            {
                return Err("Confirmation missing or playbook in use");
            }
            c.data.playbooks.retain(|p| p.id != id);
            Ok(json!({"deleted":id}))
        },
    );
    t.add(
        "settings_get",
        Read,
        "Read preferences and built-in app integrations. Excludes paths and custom commands.",
        |c, _: Empty| Ok(settings(c)),
    );
    t.add(
        "settings_update",
        Write,
        "Change display, queue, dispatch preferences or the default focus duration in minutes.",
        |c, a: Settings| {
            if a.default_sprint_minutes == Some(0) {
                return Err("Duration must be positive");
            }
            patch!(
                c.data.settings,
                a,
                theme,
                auto_copy_on_dispatch,
                auto_mark_dispatched_on_copy,
                default_sprint_minutes,
                hide_done_in_queue
            );
            Ok(settings(c))
        },
    );
    t.add(
        "integration_set",
        Write,
        "Show or hide a built-in Open In target by ID. Never launches apps.",
        |c, a: Target| {
            let t = c
                .data
                .settings
                .open_targets
                .iter_mut()
                .find(|t| t.is_builtin() && t.id == a.target_id)
                .ok_or("Unknown built-in target")?;
            t.enabled = a.enabled;
            Ok(settings(c))
        },
    );
    t.add(
        "worktree_list",
        LocalRead,
        "Inspect the trusted folder linked in ShipDeck. Returns checkout IDs, branches and detected project metadata without local paths.",
        |c, a: RepoId| {
        let w=workspace(c,a.repo_id)?;
        Ok(json!({"checkouts":w.worktrees.iter().map(|wt|json!({"checkout_id":fingerprint(&wt.path),"branch":wt.branch_label(),"main":wt.is_main,"detached":wt.is_detached()})).collect::<Vec<_>>(),
            "tech_stack":w.repo_inspection.tech_stack,"agents_files":w.repo_inspection.agents_files,"workflows":w.repo_inspection.ci_workflows}))
    });
    t.add("repo_detect", LocalWrite, "Fill missing profile fields from the trusted local folder linked in ShipDeck, preserving configured fields.", |c, a: RepoId| {
        let w = workspace(c, a.repo_id)?;
        let repo = c
            .data
            .repos
            .iter_mut()
            .find(|r| r.id == a.repo_id)
            .ok_or("Unknown repo_id")?;
        w.repo_inspection.apply_to_repo(repo);
        Ok(json!(public_repo(repo)))
    });
    t.add("worktree_attach", LocalWrite, "Attach an existing checkout returned by worktree_list to a task in the same saved repository.", |c, a: Attach| {
        let w = workspace(c, a.repo_id)?;
        let idx = w
            .worktrees
            .iter()
            .position(|wt| fingerprint(&wt.path) == a.checkout_id)
            .ok_or("Checkout unavailable")?;
        let i = c.index(a.task_id)?;
        let dir = c
            .repo(a.repo_id)?
            .local_path
            .clone()
            .ok_or("Repository not linked")?;
        let m = &mut c.data.missions[i];
        if m.repo_id != Some(a.repo_id) || m.is_fast_mode() {
            return Err("Task repository mismatch");
        }
        w.apply_to_mission(m, &dir, Some(idx));
        Ok(json!({"task_id":m.id,"branch":m.branch}))
    });
    t.add(
        "worktree_detach",
        Write,
        "Unlink a task checkout without deleting it. Clears detected branch and folder metadata.",
        |c, a: super::tasks::TaskId| {
            let i = c.index(a.task_id)?;
            c.data.missions[i].clear_attached_local_repo();
            Ok(json!({"task_id":a.task_id}))
        },
    );
    t.add("ports_list", LocalRead, "List listening TCP port numbers only. Never exposes process details or terminates listeners.", |_, _: Empty| {
        let ports =
            crate::ports::list_listening_ports().map_err(|_| "Port discovery unavailable")?;
        Ok(json!(
            ports
                .iter()
                .map(|p| p.port)
                .collect::<std::collections::BTreeSet<_>>()
        ))
    });
}
