//! MCP tool definitions and implementations.
//!
//! Every call re-reads state from disk so the server always sees the app's latest edits, and
//! mutations only rewrite `missions.toml` / `stats.toml` (never settings, repos or templates).

use std::sync::Mutex;

use chrono::{Local, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::compiler::{compile_mission, render_agents_md};
use crate::model::{
    AgentReport, FindingSeverity, Mission, MissionStatus, ReportFinding, ReportVerdict,
};
use crate::presets::focus_chips_catalog;
use crate::storage::{AppData, StorageManager};

/// Result of a tool call: `Ok(text)` or `Err(message)` (surfaced to the agent with `isError: true`).
pub type ToolResult = Result<String, String>;

pub struct ToolContext {
    pub storage: StorageManager,
    /// Serialises load-modify-save cycles inside this server process.
    write_lock: Mutex<()>,
}

impl ToolContext {
    pub fn new(storage: StorageManager) -> Self {
        Self {
            storage,
            write_lock: Mutex::new(()),
        }
    }

    fn load(&self) -> Result<AppData, String> {
        self.storage.load_or_seed().map(|(data, _warnings)| data)
    }
}

/// JSON descriptors returned by `tools/list`.
pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_missions",
            "title": "List PR review missions",
            "description": "List SquadDeck review missions (id, status, repo, template/focus). Use this to find the mission_id when the user didn't give you one.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["active", "done", "all"],
                        "description": "Filter by status (default: active = not done)."
                    },
                    "repo": { "type": "string", "description": "Optional repo name/slug filter." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "description": "Max results (default 20)." }
                }
            },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "get_mission",
            "title": "Get mission playbook",
            "description": "Load the full review playbook (markdown) for a mission: repo context, verification guidance, subagent waves, focus areas and extra checks. Marks the mission as 'Reviewing' in SquadDeck unless mark_reviewing=false.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mission_id": { "type": "string", "description": "Mission UUID, a unique prefix of it (>= 4 chars), or a unique PR ref like '#418'." },
                    "mark_reviewing": { "type": "boolean", "description": "Set status to Reviewing (default true)." }
                },
                "required": ["mission_id"]
            }
        },
        {
            "name": "get_repo_context",
            "title": "Get repo context",
            "description": "Return AGENTS.md-style context for a repository configured in SquadDeck (conventions, verification guidance, default squad). Omit `repo` to list configured repos.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "repo": { "type": "string", "description": "Repo name, slug, or UUID." }
                }
            },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "submit_report",
            "title": "Submit review report",
            "description": "Send your review results back to SquadDeck so they show up in the app. Call this when the review is finished (or to post an interim update). Set mark_done=true to move the PR to Done.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mission_id": { "type": "string", "description": "Mission UUID (or unique prefix / PR ref)." },
                    "summary": { "type": "string", "description": "TL;DR of the review (markdown allowed)." },
                    "verdict": {
                        "type": "string",
                        "enum": ["approve", "request_changes", "comment", "blocked"],
                        "description": "Overall outcome (default: comment)."
                    },
                    "findings": {
                        "type": "array",
                        "description": "Individual findings, most severe first.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "severity": { "type": "string", "enum": ["blocker", "major", "minor", "nit", "info"] },
                                "title": { "type": "string" },
                                "file": { "type": "string" },
                                "line": { "type": "integer", "minimum": 1 },
                                "details": { "type": "string" }
                            },
                            "required": ["title"]
                        }
                    },
                    "agent": { "type": "string", "description": "Your agent/client name, e.g. 'Claude Code'." },
                    "mark_done": { "type": "boolean", "description": "Mark the PR review as Done (default false)." }
                },
                "required": ["mission_id", "summary"]
            }
        },
        {
            "name": "set_mission_status",
            "title": "Set mission status",
            "description": "Update a mission's status in SquadDeck.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mission_id": { "type": "string" },
                    "status": { "type": "string", "enum": ["queued", "dispatched", "reviewing", "done"] }
                },
                "required": ["mission_id", "status"]
            }
        }
    ])
}

/// Dispatches a `tools/call` by name.
pub fn call_tool(ctx: &ToolContext, name: &str, args: &Value) -> ToolResult {
    match name {
        "list_missions" => list_missions(ctx, args),
        "get_mission" => get_mission(ctx, args),
        "get_repo_context" => get_repo_context(ctx, args),
        "submit_report" => submit_report(ctx, args),
        "set_mission_status" => set_mission_status(ctx, args),
        other => Err(format!("Unknown tool: {other}")),
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn bool_arg(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn mission_label(data: &AppData, m: &Mission) -> String {
    m.display_label(&data.templates, "PR review")
}

fn repo_name(data: &AppData, m: &Mission) -> String {
    m.repo_id
        .and_then(|rid| data.repos.iter().find(|r| r.id == rid))
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "(no repo)".to_string())
}

/// Resolves a mission reference: full UUID, unique UUID prefix (>= 4 chars), or unique PR ref.
pub fn find_mission_index(data: &AppData, reference: &str) -> Result<usize, String> {
    let r = reference.trim().trim_matches('"');
    if r.is_empty() {
        return Err("mission_id is required".to_string());
    }
    if let Ok(id) = Uuid::parse_str(r) {
        return data
            .missions
            .iter()
            .position(|m| m.id == id)
            .ok_or_else(|| format!("No mission with id {id}. Call list_missions to see available ids."));
    }

    let lower = r.to_ascii_lowercase();
    let mut matches: Vec<usize> = Vec::new();
    if lower.len() >= 4 && lower.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        matches = data
            .missions
            .iter()
            .enumerate()
            .filter(|(_, m)| m.id.to_string().starts_with(&lower))
            .map(|(i, _)| i)
            .collect();
    }
    if matches.is_empty() {
        let norm = |s: &str| s.trim().trim_start_matches('#').to_ascii_lowercase();
        let wanted = norm(r);
        matches = data
            .missions
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.pr_ref.trim().is_empty() && norm(&m.pr_ref) == wanted)
            .map(|(i, _)| i)
            .collect();
        // Prefer active missions when the same PR ref was reviewed more than once.
        if matches.len() > 1 {
            let active: Vec<usize> = matches
                .iter()
                .copied()
                .filter(|&i| data.missions[i].status != MissionStatus::Done)
                .collect();
            if active.len() == 1 {
                matches = active;
            }
        }
    }

    match matches.as_slice() {
        [idx] => Ok(*idx),
        [] => Err(format!(
            "No mission matches \"{r}\". Call list_missions to see available ids."
        )),
        many => Err(format!(
            "\"{r}\" is ambiguous; it matches: {}",
            many.iter()
                .map(|&i| {
                    format!(
                        "{} ({})",
                        data.missions[i].id,
                        mission_label(data, &data.missions[i])
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn status_wire(s: MissionStatus) -> &'static str {
    match s {
        MissionStatus::Queued => "queued",
        MissionStatus::Dispatched => "dispatched",
        MissionStatus::Reviewing => "reviewing",
        MissionStatus::Done => "done",
    }
}

fn parse_status(raw: &str) -> Option<MissionStatus> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "queued" | "todo" | "to_do" => Some(MissionStatus::Queued),
        "dispatched" | "sent" => Some(MissionStatus::Dispatched),
        "reviewing" | "in_review" | "in_progress" => Some(MissionStatus::Reviewing),
        "done" | "complete" | "completed" => Some(MissionStatus::Done),
        _ => None,
    }
}

/// Applies a status change with the same side effects as the app (timestamps + daily stats).
/// Returns true if the mission newly became Done.
pub fn apply_status(data: &mut AppData, idx: usize, status: MissionStatus) -> bool {
    let was_done = data.missions[idx].status == MissionStatus::Done;
    let m = &mut data.missions[idx];
    m.status = status;
    match status {
        MissionStatus::Dispatched | MissionStatus::Reviewing => {
            if m.dispatched_at.is_none() {
                m.dispatched_at = Some(Utc::now());
            }
        }
        MissionStatus::Done => {
            m.completed_at = Some(Utc::now());
            if !was_done {
                data.stats.record_completion(Local::now().date_naive());
                return true;
            }
        }
        MissionStatus::Queued => {}
    }
    false
}

fn list_missions(ctx: &ToolContext, args: &Value) -> ToolResult {
    let data = ctx.load()?;
    let filter = str_arg(args, "status").unwrap_or("active").to_ascii_lowercase();
    let repo_filter = str_arg(args, "repo").map(str::to_ascii_lowercase);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 200) as usize;

    let rows: Vec<String> = data
        .missions
        .iter()
        .filter(|m| match filter.as_str() {
            "done" => m.status == MissionStatus::Done,
            "all" => true,
            _ => m.status != MissionStatus::Done,
        })
        .filter(|m| {
            let Some(rf) = &repo_filter else { return true };
            m.repo_id
                .and_then(|rid| data.repos.iter().find(|r| r.id == rid))
                .is_some_and(|r| {
                    r.name.to_ascii_lowercase().contains(rf) || r.slug.to_ascii_lowercase().contains(rf)
                })
        })
        .take(limit)
        .map(|m| {
            let mut parts = vec![
                format!("[{}]", status_wire(m.status)),
                mission_label(&data, m),
                format!("repo: {}", repo_name(&data, m)),
            ];
            if !m.pr_ref.trim().is_empty() {
                parts.push(format!("PR: {}", m.pr_ref.trim()));
            }
            if !m.branch.trim().is_empty() {
                parts.push(format!("branch: {}", m.branch.trim()));
            }
            if let Some(wt) = &m.worktree_path {
                parts.push(format!("worktree: {}", wt.display()));
            }
            if !m.reports.is_empty() {
                parts.push(format!("reports: {}", m.reports.len()));
            }
            format!("- {} · {}", m.id, parts.join(" · "))
        })
        .collect();

    if rows.is_empty() {
        return Ok(format!(
            "No {filter} missions found. Ask the user to create a PR review in the SquadDeck app."
        ));
    }
    Ok(format!(
        "{} mission(s) ({filter}):\n{}\n\nCall get_mission with one of these ids to load its playbook.",
        rows.len(),
        rows.join("\n")
    ))
}

fn get_mission(ctx: &ToolContext, args: &Value) -> ToolResult {
    let reference = str_arg(args, "mission_id").ok_or("mission_id is required")?;
    let mark = bool_arg(args, "mark_reviewing", true);

    let _guard = ctx.write_lock.lock().map_err(|_| "internal lock poisoned")?;
    let (data, idx, status_note) = if mark {
        ctx.storage.with_missions_lock(|| {
            let mut data = ctx.load()?;
            let idx = find_mission_index(&data, reference)?;
            let mut status_note = String::new();
            if matches!(
                data.missions[idx].status,
                MissionStatus::Queued | MissionStatus::Dispatched
            ) {
                apply_status(&mut data, idx, MissionStatus::Reviewing);
                ctx.storage.save_missions(&data.missions)?;
                status_note = " (status set to Reviewing in SquadDeck)".to_string();
            }
            Ok((data, idx, status_note))
        })?
    } else {
        let data = ctx.load()?;
        let idx = find_mission_index(&data, reference)?;
        (data, idx, String::new())
    };

    let mission = &data.missions[idx];
    let repo = mission
        .repo_id
        .and_then(|rid| data.repos.iter().find(|r| r.id == rid));
    let template = mission
        .template_id
        .and_then(|tid| data.templates.iter().find(|t| t.id == tid));
    let compiled = compile_mission(
        mission,
        repo,
        template,
        &focus_chips_catalog(),
        &ctx.storage.missions_dir(&data.settings),
        Utc::now(),
    );

    let mut out = format!(
        "SquadDeck mission {}{status_note}\nTitle: {} · Repo: {} · Status: {}\n\n",
        mission.id,
        mission_label(&data, mission),
        repo_name(&data, mission),
        status_wire(mission.status),
    );
    out.push_str(&compiled.mission_md);
    if !mission.reports.is_empty() {
        out.push_str(&format!(
            "\n\n---\nNote: {} earlier report(s) exist for this mission; the latest verdict was \"{}\".",
            mission.reports.len(),
            mission.reports.last().map(|r| r.verdict.label()).unwrap_or("-")
        ));
    }
    out.push_str(&format!(
        "\n\n---\nWhen you are done, call `submit_report` with mission_id \"{}\", a summary, a verdict (approve | request_changes | comment | blocked), your findings, and mark_done=true if the review is complete.",
        mission.id
    ));
    Ok(out)
}

fn get_repo_context(ctx: &ToolContext, args: &Value) -> ToolResult {
    let data = ctx.load()?;
    let Some(reference) = str_arg(args, "repo") else {
        if data.repos.is_empty() {
            return Ok("No repos configured in SquadDeck yet.".to_string());
        }
        let rows: Vec<String> = data
            .repos
            .iter()
            .map(|r| format!("- {} (slug: {}, id: {})", r.name, r.slug, r.id))
            .collect();
        return Ok(format!("Configured repos:\n{}", rows.join("\n")));
    };
    let lower = reference.to_ascii_lowercase();
    let repo = data
        .repos
        .iter()
        .find(|r| r.id.to_string() == lower)
        .or_else(|| {
            data.repos.iter().find(|r| {
                r.name.to_ascii_lowercase() == lower || r.slug.to_ascii_lowercase() == lower
            })
        })
        .or_else(|| {
            let mut partial = data.repos.iter().filter(|r| {
                r.name.to_ascii_lowercase().contains(&lower)
                    || r.slug.to_ascii_lowercase().contains(&lower)
            });
            match (partial.next(), partial.next()) {
                (Some(one), None) => Some(one),
                _ => None,
            }
        })
        .ok_or_else(|| {
            format!(
                "No repo matches \"{reference}\". Known repos: {}",
                data.repos
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
    let template = repo
        .default_template_id
        .and_then(|tid| data.templates.iter().find(|t| t.id == tid));
    Ok(render_agents_md(repo, template))
}

fn parse_findings(args: &Value) -> Result<Vec<ReportFinding>, String> {
    let Some(raw) = args.get("findings") else {
        return Ok(Vec::new());
    };
    let Some(items) = raw.as_array() else {
        return Err("findings must be an array".to_string());
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if let Some(text) = item.as_str() {
            out.push(ReportFinding {
                title: text.trim().to_string(),
                ..Default::default()
            });
            continue;
        }
        let title = str_arg(item, "title")
            .ok_or_else(|| format!("findings[{i}].title is required"))?
            .to_string();
        let severity = match str_arg(item, "severity") {
            Some(s) => FindingSeverity::parse(s)
                .ok_or_else(|| format!("findings[{i}].severity \"{s}\" is not one of blocker|major|minor|nit|info"))?,
            None => FindingSeverity::Info,
        };
        out.push(ReportFinding {
            severity,
            title,
            file: str_arg(item, "file").map(str::to_string),
            line: item
                .get("line")
                .and_then(Value::as_u64)
                .and_then(|l| u32::try_from(l).ok()),
            details: str_arg(item, "details").unwrap_or_default().to_string(),
        });
    }
    Ok(out)
}

fn submit_report(ctx: &ToolContext, args: &Value) -> ToolResult {
    let reference = str_arg(args, "mission_id").ok_or("mission_id is required")?;
    let summary = str_arg(args, "summary").ok_or("summary is required")?.to_string();
    let verdict = match str_arg(args, "verdict") {
        Some(v) => ReportVerdict::parse(v).ok_or_else(|| {
            format!("verdict \"{v}\" is not one of approve|request_changes|comment|blocked")
        })?,
        None => ReportVerdict::Comment,
    };
    let findings = parse_findings(args)?;
    let agent = str_arg(args, "agent").unwrap_or("Agent").to_string();
    let mark_done = bool_arg(args, "mark_done", false);

    let _guard = ctx.write_lock.lock().map_err(|_| "internal lock poisoned")?;
    let (data, idx, n_findings, newly_done) = ctx.storage.with_missions_lock(|| {
        let mut data = ctx.load()?;
        let idx = find_mission_index(&data, reference)?;

        let n_findings = findings.len();
        data.missions[idx].reports.push(AgentReport {
            id: Uuid::new_v4(),
            created_at: Utc::now(),
            agent,
            verdict,
            summary,
            findings,
        });

        let mut newly_done = false;
        if mark_done {
            newly_done = apply_status(&mut data, idx, MissionStatus::Done);
        } else if matches!(
            data.missions[idx].status,
            MissionStatus::Queued | MissionStatus::Dispatched
        ) {
            apply_status(&mut data, idx, MissionStatus::Reviewing);
        }

        ctx.storage.save_missions(&data.missions)?;
        if newly_done {
            ctx.storage.save_stats(&data.stats)?;
        }
        Ok((data, idx, n_findings, newly_done))
    })?;

    let m = &data.missions[idx];
    Ok(format!(
        "Report saved to SquadDeck for \"{}\" (verdict: {}, {} finding(s)). Mission status: {}.{}",
        mission_label(&data, m),
        verdict.label(),
        n_findings,
        status_wire(m.status),
        if newly_done {
            format!(
                " Daily progress: {}/{}.",
                data.stats.cleared_today,
                data.stats.daily_goal.max(1)
            )
        } else {
            String::new()
        }
    ))
}

fn set_mission_status(ctx: &ToolContext, args: &Value) -> ToolResult {
    let reference = str_arg(args, "mission_id").ok_or("mission_id is required")?;
    let raw = str_arg(args, "status").ok_or("status is required")?;
    let status = parse_status(raw)
        .ok_or_else(|| format!("status \"{raw}\" is not one of queued|dispatched|reviewing|done"))?;

    let _guard = ctx.write_lock.lock().map_err(|_| "internal lock poisoned")?;
    let label = ctx.storage.with_missions_lock(|| {
        let mut data = ctx.load()?;
        let idx = find_mission_index(&data, reference)?;
        let newly_done = apply_status(&mut data, idx, status);
        ctx.storage.save_missions(&data.missions)?;
        if newly_done {
            ctx.storage.save_stats(&data.stats)?;
        }
        Ok(mission_label(&data, &data.missions[idx]))
    })?;
    Ok(format!(
        "\"{label}\" is now {}.",
        status_wire(status)
    ))
}
