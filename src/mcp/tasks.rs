use super::{
    attachments,
    catalog::{Catalog, Context, Mode::*, Result},
    profiles,
};
use crate::{compiler, model::*, storage::mission_writer};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskId {
    pub task_id: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Filter {
    query: Option<String>,
    repo_id: Option<Uuid>,
    series_id: Option<Uuid>,
    status: Option<MissionStatus>,
    unread: Option<bool>,
    done: Option<bool>,
    snoozed: Option<bool>,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Fields {
    title: Option<String>,
    branch: Option<String>,
    base_branch: Option<String>,
    pr_ref: Option<String>,
    mode: Option<MissionMode>,
    repo_id: Option<Uuid>,
    clear_repo: Option<bool>,
    inline_repo: Option<profiles::RepoFields>,
    playbook_id: Option<Uuid>,
    clear_playbook: Option<bool>,
    /// Ordered Markdown. Replace to edit, remove or reorder. Keep image markers from task_get.
    requirements: Option<Vec<String>>,
    notes: Option<String>,
    active_chip_ids: Option<Vec<String>>,
    non_goals: Option<Vec<String>>,
    reference_files: Option<Vec<String>>,
    resource_budget: Option<String>,
    plan_before_editing: Option<bool>,
    fresh_review: Option<bool>,
    include_report_instructions: Option<bool>,
    pass_handoff_note: Option<String>,
    since_ref: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    fields: Fields,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    task_id: Uuid,
    fields: Fields,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Move {
    task_id: Uuid,
    target_task_id: Uuid,
    insert_after: bool,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Next {
    task_id: Uuid,
    report_id: Option<Uuid>,
    finding_indices: Option<Vec<usize>>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Carry {
    task_id: Uuid,
    index: usize,
    disposition: CarriedDisposition,
    text: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Status {
    task_id: Uuid,
    status: MissionStatus,
    whole_series: bool,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Snooze {
    task_id: Uuid,
    until: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct DeleteTask {
    task_id: Uuid,
    whole_series: bool,
    confirm_delete: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CarriedKind {
    Check,
    Note,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveCarried {
    task_id: Uuid,
    kind: CarriedKind,
    index: usize,
    confirm_delete: Uuid,
}

pub(super) fn relative(file: &str) -> bool {
    !file.trim().is_empty()
        && !file.starts_with(['/', '~'])
        && !file.contains(['\\', ':', '\0', '\n', '\r'])
        && !file.split('/').any(|seg| seg == ".." || seg.is_empty())
}

fn edit(c: &Context, m: &mut Mission, f: Fields) -> Result<()> {
    if let Some(id) = f.repo_id {
        c.repo(id)?;
        if m.repo_id != Some(id) && m.has_attached_local_repo() {
            return Err("Detach the checkout first");
        }
        m.repo_id = Some(id);
        m.mode = MissionMode::Normal;
    }
    if f.clear_repo == Some(true) {
        m.repo_id = None;
    }
    if let Some(fields) = f.inline_repo {
        let r = m.inline_repo.get_or_insert_with(RepoProfile::default);
        profiles::edit_repo(c, r, fields)?;
        m.mode = MissionMode::Fast;
    }
    if let Some(id) = f.playbook_id {
        m.fresh_review = c.playbook(id)?.fresh_review;
        m.playbook_id = Some(id);
    }
    if f.clear_playbook == Some(true) {
        m.playbook_id = None;
    }
    if let Some(mut checks) = f.requirements {
        attachments::restore(c.store.root_dir(), m, &mut checks)?;
        m.extra_checks = checks;
    }
    if f.reference_files
        .as_ref()
        .is_some_and(|v| v.iter().any(|s| !relative(s)))
    {
        return Err("Use repository-relative starting files without traversal");
    }
    let chips = crate::presets::focus_chips_catalog();
    if f.active_chip_ids
        .as_ref()
        .is_some_and(|v| v.iter().any(|s| !chips.iter().any(|chip| chip.id == *s)))
    {
        return Err("Unknown focus ID. See overview.");
    }
    patch!(
        m,
        f,
        title,
        branch,
        base_branch,
        pr_ref,
        mode,
        notes,
        active_chip_ids,
        non_goals,
        reference_files,
        resource_budget,
        plan_before_editing,
        fresh_review,
        include_report_instructions,
        pass_handoff_note,
        since_ref
    );
    Ok(())
}

fn identity(m: &Mission) -> Value {
    json!({"task_id":m.id,"series_id":m.group_key(),"pass_number":m.effective_pass_number()})
}
fn public_task(c: &Context, m: &Mission) -> (Mission, Vec<Uuid>) {
    let mut copy = m.clone();
    copy.worktree_path = None;
    copy.attached_repo_path = None;
    copy.last_mission_file = None;
    copy.inline_repo = m.inline_repo.as_ref().map(profiles::public_repo);
    copy.reference_files.retain(|file| relative(file));
    for r in &mut copy.reports {
        super::reports::hide_paths(r);
    }
    let images = attachments::expose(c.store.root_dir(), &mut copy);
    (copy, images)
}

fn get(c: &mut Context, a: TaskId) -> Result {
    let m = c.task(a.task_id)?;
    let (copy, images) = public_task(c, m);
    let mut out = json!(copy);
    let obj = out.as_object_mut().unwrap();
    let requirements = obj.remove("extra_checks").unwrap_or(json!([]));
    obj.insert("requirements".into(), requirements);
    obj.insert("image_ids".into(), json!(images));
    obj.insert(
        "has_checkout".into(),
        json!(
            m.effective_working_dir(m.resolve_repo(&c.data.repos))
                .is_some()
        ),
    );
    obj.extend(identity(m).as_object().unwrap().clone());
    Ok(out)
}

fn list(c: &mut Context, a: Filter) -> Result {
    let mut rows = Vec::new();
    let query = a.query.unwrap_or_default().to_lowercase();
    if query.len() > 256 {
        return Err("Search query too long");
    }
    let now = Timestamp::now();
    for m in &c.data.missions {
        let group = m.group_key();
        let done = is_mission_group_done_in(&c.data.missions, group);
        let snoozed = is_mission_group_snoozed_at(&c.data.missions, group, now);
        if a.repo_id.is_some_and(|id| m.repo_id != Some(id))
            || a.series_id.is_some_and(|id| id != group)
            || a.status.is_some_and(|s| s != m.status)
            || a.unread.is_some_and(|u| u != m.has_unread_reports)
            || a.done.is_some_and(|d| d != done)
            || a.snoozed.is_some_and(|s| s != snoozed)
        {
            continue;
        }
        let repo = m.resolve_repo(&c.data.repos).map(|r| &r.name);
        let label = m.display_label(&c.data.playbooks, "Task");
        if !query.is_empty() {
            let (copy, _) = public_task(c, m);
            let text = json!([
                repo,
                label,
                copy.title,
                copy.pr_ref,
                copy.branch,
                copy.extra_checks,
                copy.notes,
                copy.carried_checks,
                copy.reference_files,
                copy.reports
            ])
            .to_string()
            .to_lowercase();
            if !query.split_whitespace().all(|q| text.contains(q)) {
                continue;
            }
        }
        let mut row = identity(m);
        row.as_object_mut().unwrap().extend(json!({"label":label,"repo":repo,"repo_id":m.repo_id,"status":m.status,
            "done":done,"snoozed":snoozed,"unread":m.has_unread_reports,"reports":m.reports.len(),"branch":m.branch,"pr_ref":m.pr_ref}).as_object().unwrap().clone());
        rows.push(row);
    }
    Ok(
        json!({"total":rows.len(),"tasks":rows.into_iter().skip(a.offset.unwrap_or(0)).take(a.limit.unwrap_or(100).clamp(1,500)).collect::<Vec<_>>()}),
    )
}

fn next(c: &mut Context, a: Next) -> Result {
    let i = c.index(a.task_id)?;
    let m = &c.data.missions[i];
    let key = m.group_key();
    let pass = m.effective_pass_number();
    if c.data.missions.iter().any(|other| {
        other.id != m.id && other.group_key() == key && other.effective_pass_number() >= pass
    }) {
        return Err("Start from the latest pass");
    }
    let number = pass.checked_add(1).ok_or("Pass limit reached")?;
    let new = if let Some(id) = a.report_id {
        let report = m
            .reports
            .iter()
            .find(|r| r.id == id)
            .ok_or("Unknown report on this pass")?;
        if let Some(indices) = a.finding_indices {
            if indices.iter().any(|&i| i >= report.findings.len()) {
                return Err("Invalid finding index");
            }
            m.next_pass_from_report_selection(report, &indices, number, key)
        } else {
            m.next_pass_from_report(report, number, key)
        }
    } else {
        if a.finding_indices.is_some() {
            return Err("Specify report_id");
        }
        m.create_next_pass(number, key)
    };
    for prior in c.data.missions.iter_mut().filter(|m| m.group_key() == key) {
        prior.series_id = Some(key);
        prior.mission_done = Some(false);
    }
    let old = &mut c.data.missions[i];
    old.status = MissionStatus::Done;
    old.completed_at.get_or_insert_with(Timestamp::now);
    old.snoozed_until = None;
    let position = c
        .data
        .missions
        .iter()
        .rposition(|m| m.group_key() == key)
        .unwrap()
        + 1;
    let result = identity(&new);
    c.data.missions.insert(position, new);
    Ok(result)
}

fn set_status(c: &mut Context, a: Status) -> Result {
    let key = c.task(a.task_id)?.group_key();
    let latest = c
        .data
        .missions
        .iter()
        .filter(|m| m.group_key() == key)
        .max_by_key(|m| m.effective_pass_number())
        .unwrap()
        .id;
    let now = Timestamp::now();
    for m in c.data.missions.iter_mut().filter(|m| m.group_key() == key) {
        let done = a.status == MissionStatus::Done;
        if a.whole_series || !done {
            m.mission_done = Some(done);
        }
        let target = if a.whole_series {
            done || m.id == latest
        } else {
            m.id == a.task_id
        };
        if !target {
            continue;
        }
        m.status = a.status;
        m.completed_at = done.then_some(now);
        if done {
            m.snoozed_until = None;
        }
        if a.status == MissionStatus::Dispatched {
            m.dispatched_at.get_or_insert(now);
        }
    }
    Ok(json!({"series_id":key,"done":is_mission_group_done_in(&c.data.missions,key)}))
}

fn brief(c: &mut Context, a: TaskId) -> Result {
    let (m, _) = public_task(c, c.task(a.task_id)?);
    let repo = m.resolve_repo(&c.data.repos).map(profiles::public_repo);
    let compiled = compiler::compile_mission(
        &m,
        repo.as_ref(),
        m.resolve_playbook(&c.data.playbooks),
        &[],
        Path::new(""),
        Path::new(""),
        Timestamp::now(),
    );
    let uri = format!("shipdeck://briefs/{}", m.id);
    let path = compiled.mission_file_path.to_string_lossy();
    Ok(
        json!({"markdown":compiled.mission_md,"one_liner":compiled.one_liner.replace(path.as_ref(),&uri),
       "full_prompt":compiled.full_prompt.replace(path.as_ref(),&uri),"resource":uri}),
    )
}
fn save_brief(c: &mut Context, a: TaskId) -> Result {
    let i = c.index(a.task_id)?;
    let m = &c.data.missions[i];
    let dir = c.store.missions_dir(&c.data.settings);
    if c.data.settings.missions_dir_override.is_some()
        || std::fs::symlink_metadata(&dir).is_ok_and(|m| !m.is_dir())
    {
        return Err("Use the GUI for custom brief directories");
    }
    let repo = m.resolve_repo(&c.data.repos).map(profiles::public_repo);
    let compiled = compiler::compile_mission(
        m,
        repo.as_ref(),
        m.resolve_playbook(&c.data.playbooks),
        &[],
        &dir,
        &c.store.report_inbox_dir(),
        Timestamp::now(),
    );
    // Immutable export avoids overwriting another task's same-title file.
    let filename = format!("{}-{}.md", m.id, Uuid::new_v4());
    let path = mission_writer::write_mission_file(&dir, &filename, &compiled.mission_md)
        .map_err(|_| "Could not write brief")?;
    c.data.missions[i].last_mission_file = Some(path);
    Ok(json!({"filename":filename}))
}

pub(super) fn register(t: &mut Catalog) {
    t.add("task_list", Read, "Search across repo, title, branch, PR, requirements and reports. Filter by series, status or unread. Offset pagination, default 100, max 500.", list);
    t.add("task_get", Read, "Read one exact task/pass UUID, requirements, managed image IDs, reports and handoff. Never marks read.", get);
    t.add("task_create", Write, "Create a queued first pass. Use repo_id for a saved repo or inline_repo for Fast mode. Report-back defaults on.", |c, a: Create| {
        let mut m = Mission {
            include_report_instructions: true,
            ..Default::default()
        };
        edit(c, &mut m, a.fields)?;
        let id = identity(&m);
        c.data.missions.insert(0, m);
        Ok(id)
    });
    t.add("task_update", Write, "Patch supplied task fields only. Replace ordered Markdown requirements, references, notes, scope, focus chips or handoff. Empty arrays clear lists.", |c, a: Update| {
        let i = c.index(a.task_id)?;
        let mut m = c.data.missions[i].clone();
        edit(c, &mut m, a.fields)?;
        c.data.missions[i] = m;
        Ok(identity(&c.data.missions[i]))
    });
    t.add("task_duplicate", Write, "Duplicate the series into a standalone queued task with the combined plan and independent ID.", |c, a: TaskId| {
        let m = Mission::duplicate_task(&c.data.missions, a.task_id, &c.data.playbooks)
            .ok_or("Unknown task")?;
        let result = identity(&m);
        c.data.missions.insert(0, m);
        Ok(result)
    });
    t.add(
        "task_move",
        Write,
        "Move the entire series before or after another task's series in the sidebar.",
        |c, a: Move| {
            let from = c.task(a.task_id)?.group_key();
            let to = c.task(a.target_task_id)?.group_key();
            if !crate::app::reorder_mission_group_in_vec(
                &mut c.data.missions,
                from,
                to,
                a.insert_after,
            ) {
                return Err("Invalid move");
            }
            Ok(json!({"series_id":from}))
        },
    );
    t.add("pass_create", Write, "Close the latest pass and carry its checks into a new pass. Optionally turn a report's findings into requirements, with zero-based finding_indices.", next);
    t.add(
        "carried_update",
        Write,
        "Set one zero-based carried check disposition or revise its Markdown text.",
        |c, a: Carry| {
            let i = c.index(a.task_id)?;
            let m = &mut c.data.missions[i];
            let mut text = a.text;
            if let Some(value) = &mut text {
                attachments::restore(c.store.root_dir(), m, std::slice::from_mut(value))?;
            }
            let check = m
                .carried_checks
                .get_mut(a.index)
                .ok_or("Unknown carried check")?;
            check.disposition = a.disposition;
            if let Some(value) = text {
                check.text = value;
            }
            Ok(identity(m))
        },
    );
    t.add("carried_remove", Delete, "Remove a carried note or check from this pass only after explicit approval. Confirm with task_id and a zero-based index.", |c, a: RemoveCarried| {
        let i = c.index(a.task_id)?;
        if a.confirm_delete != a.task_id {
            return Err("Repeat task_id in confirm_delete");
        }
        let m = &mut c.data.missions[i];
        match a.kind {
            CarriedKind::Check if a.index < m.carried_checks.len() => {
                m.carried_checks.remove(a.index);
            }
            CarriedKind::Note if a.index < m.carried_notes.len() => {
                m.carried_notes.remove(a.index);
            }
            _ => return Err("Invalid carried item index"),
        }
        Ok(identity(m))
    });
    t.add("status_set", Write, "Set pass status. For whole_series, Done closes all passes. Other statuses reopen the latest pass. No worktrees are removed.", set_status);
    t.add(
        "snooze_set",
        Write,
        "Snooze the series until an RFC3339 timestamp, 'indefinite', or 'wake' to clear.",
        |c, a: Snooze| {
            let key = c.task(a.task_id)?.group_key();
            let until = match a.until.as_str() {
                "wake" => None,
                "indefinite" => Some(crate::snooze::indefinite_snooze_until()),
                s => Some(s.parse::<Timestamp>().map_err(|_| "Invalid timestamp")?),
            };
            if until.is_some()
                && (until <= Some(Timestamp::now())
                    || is_mission_group_done_in(&c.data.missions, key))
            {
                return Err("Choose an active series and future time");
            }
            for m in c.data.missions.iter_mut().filter(|m| m.group_key() == key) {
                m.snoozed_until = until;
            }
            Ok(json!({"series_id":key,"until":until}))
        },
    );
    t.add("task_delete", Delete, "Delete a pass and its reports with explicit user approval. Repeat task_id in confirm_delete, or series_id for whole_series. Keeps files.", |c, a: DeleteTask| {
        let key = c.task(a.task_id)?.group_key();
        if a.confirm_delete != if a.whole_series { key } else { a.task_id } {
            return Err("Missing matching confirmation UUID");
        }
        c.data.missions.retain(|m| {
            if a.whole_series {
                m.group_key() != key
            } else {
                m.id != a.task_id
            }
        });
        Ok(json!({"deleted":a.confirm_delete}))
    });
    t.add("brief_get", Read, "Compile Markdown, full prompt and one-liner for this pass with managed image IDs and no machine paths.", brief);
    t.add(
        "brief_save",
        Write,
        "Save a new local Markdown snapshot in the managed briefs folder without dispatching.",
        save_brief,
    );
}
