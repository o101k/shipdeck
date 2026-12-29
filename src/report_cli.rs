use std::fs;
use std::path::PathBuf;

use jiff::Timestamp;
use serde::Deserialize;
use uuid::Uuid;

use crate::model::{
    AgentReport, FindingSeverity, Mission, MissionStatus, ReportFinding, ReportVerdict,
    VerificationSuggestion,
};
use crate::storage::StorageManager;

/// Flexible TOML payload accepted by both `shipdeck report --file <path>` and
/// `<data_dir>/report-inbox/*.toml`.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct InboxReportPayload {
    pub id: Option<Uuid>,
    #[serde(alias = "task_id")]
    pub mission_id: String,
    pub agent: String,
    pub verdict: String,
    pub summary: String,
    #[serde(
        default,
        alias = "suggested_verification",
        deserialize_with = "crate::model::mission::read_suggestions"
    )]
    pub suggested_verifications: Vec<VerificationSuggestion>,
    pub findings: Vec<InboxFindingPayload>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct InboxFindingPayload {
    pub severity: String,
    pub title: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub details: String,
}

/// Parses a flexible TOML report file into `(mission_query, AgentReport)`.
pub fn parse_inbox_report_toml(raw: &str) -> Result<(String, AgentReport), String> {
    let payload: InboxReportPayload =
        toml::from_str(raw).map_err(|e| format!("Invalid report TOML: {e}"))?;

    let verdict = if payload.verdict.trim().is_empty() {
        ReportVerdict::Comment
    } else {
        ReportVerdict::parse(&payload.verdict).ok_or_else(|| {
            format!(
                "Invalid verdict '{}'; expected complete, needs_follow_up, note, or blocked (also accepts approve, request_changes, comment)",
                payload.verdict.trim()
            )
        })?
    };

    let mut findings = Vec::with_capacity(payload.findings.len());
    for f in payload.findings {
        let severity = if f.severity.trim().is_empty() {
            FindingSeverity::Info
        } else {
            FindingSeverity::parse(&f.severity).ok_or_else(|| {
                format!(
                    "Invalid finding severity '{}'; expected blocker, major, minor, nit, or info",
                    f.severity.trim()
                )
            })?
        };
        let (file, line) = match (f.file, f.line) {
            (Some(raw_file), None) => parse_file_and_line(&raw_file),
            (raw_file, line) => (
                raw_file
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
                line,
            ),
        };
        findings.push(ReportFinding {
            severity,
            title: f.title.trim().to_string(),
            file,
            line,
            details: f.details.trim().to_string(),
        });
    }

    let report = AgentReport {
        // A crash between commit and inbox acknowledgement must be replay-safe.
        id: payload.id.unwrap_or_else(|| {
            let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,raw.as_bytes());
            Uuid::from_slice(&hash.as_ref()[..16]).expect("16 byte digest prefix")
        }),
        created_at: Timestamp::now(),
        agent: if payload.agent.trim().is_empty() {
            "Agent".to_string()
        } else {
            payload.agent.trim().to_string()
        },
        verdict,
        submitted_checks_digest: None,
        suggested_verifications: payload.suggested_verifications.into_iter().filter(|s| {
            let single_line = |text: &str| !text.trim().is_empty() && !text.contains(['\r', '\n']);
            single_line(&s.check) && s.replaces.as_deref().is_none_or(single_line)
        }).collect(),
        summary: payload.summary.trim().to_string(),
        findings,
    };

    Ok((payload.mission_id.trim().to_string(), report))
}

/// Parses a CLI `--finding` spec formatted as:
/// - `"severity|title|file[:line]|details"` (4 parts)
/// - `"severity|title|details"` (3 parts)
/// - `"severity|title"` (2 parts)
pub fn parse_finding_spec(raw: &str) -> Result<ReportFinding, String> {
    let parts: Vec<&str> = raw.splitn(4, '|').map(str::trim).collect();
    if parts.len() < 2 {
        return Err(format!(
            "Invalid --finding '{raw}'; expected 'severity|title[|[file[:line]|]details]'"
        ));
    }

    let severity = FindingSeverity::parse(parts[0]).ok_or_else(|| {
        format!(
            "Invalid finding severity '{}'; expected blocker, major, minor, nit, or info",
            parts[0]
        )
    })?;
    let title = parts[1].to_string();
    if title.is_empty() {
        return Err("Finding title must not be empty".to_string());
    }

    let (file, line, details) = match parts.len() {
        2 => (None, None, String::new()),
        3 => (None, None, parts[2].to_string()),
        _ => {
            let (file, line) = parse_file_and_line(parts[2]);
            (file, line, parts[3].to_string())
        }
    };

    Ok(ReportFinding {
        severity,
        title,
        file,
        line,
        details,
    })
}

fn parse_file_and_line(spec: &str) -> (Option<String>, Option<u32>) {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if let Some((path_part, line_part)) = trimmed.rsplit_once(':')
        && let Ok(line_num) = line_part.trim().parse::<u32>()
    {
        let file = path_part.trim();
        return (
            (!file.is_empty()).then(|| file.to_string()),
            Some(line_num),
        );
    }
    (Some(trimmed.to_string()), None)
}

/// Resolves `mission_query` (exact UUID or unambiguous lowercase UUID prefix) within `missions`.
pub fn find_mission_index(missions: &[Mission], mission_query: &str) -> Result<usize, String> {
    let query = mission_query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return Err("Task ID is required (pass --task <uuid>)".to_string());
    }

    if let Ok(exact_id) = Uuid::parse_str(&query) {
        return missions
            .iter()
            .position(|m| m.id == exact_id)
            .ok_or_else(|| format!("Task {exact_id} not found"));
    }

    let matches: Vec<usize> = missions
        .iter()
        .enumerate()
        .filter(|(_, m)| m.id.to_string().starts_with(&query))
        .map(|(idx, _)| idx)
        .collect();

    match matches.len() {
        0 => Err(format!("No task matching ID prefix '{query}'")),
        1 => Ok(matches[0]),
        n => Err(format!(
            "Task ID prefix '{query}' is ambiguous ({n} matches); provide more characters"
        )),
    }
}

/// Attaches `report` to the matching mission in `missions` (deduplicating by `report.id`).
/// Advances `Queued` / `Dispatched` missions to `Reviewing`.
pub fn attach_report_in_memory(
    missions: &mut [Mission],
    mission_query: &str,
    report: AgentReport,
) -> Result<(Uuid, bool), String> {
    let idx = find_mission_index(missions, mission_query)?;
    let mission_id = missions[idx].id;
    let mut report = report;
    if !report.suggested_verifications.is_empty() {
        let bytes=serde_json::to_vec(&report.suggested_verifications).map_err(|_|"Invalid suggestions")?;
        let digest=aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256,&bytes);
        report.submitted_checks_digest = Some(digest.as_ref().iter().map(|b|format!("{b:02x}")).collect());
    }
    for task in missions.iter() {
        if let Some(old) = task.reports.iter().find(|r| r.id == report.id) {
            let mut retry = report;
            retry.created_at = old.created_at;
            if old.submitted_checks_digest.is_some() {
                retry.suggested_verifications.clone_from(&old.suggested_verifications);
            } else {
                retry.submitted_checks_digest=None;
            }
            if task.id != mission_id || *old != retry {
                return Err("Report ID already used for another target or payload".into());
            }
            return Ok((mission_id, false));
        }
    }
    let mission = &mut missions[idx];
    mission.has_unread_reports = true;

    mission.reports.push(report);
    if matches!(
        mission.status,
        MissionStatus::Queued | MissionStatus::Dispatched
    ) {
        mission.status = MissionStatus::Reviewing;
    }
    Ok((mission_id, true))
}

/// Atomically attaches an `AgentReport` to `missions.toml` while holding `.missions.lock`.
pub fn attach_report_to_storage(
    storage: &StorageManager,
    mission_query: &str,
    report: AgentReport,
) -> Result<Uuid, String> {
    storage.with_missions_lock(|| {
        let mut missions = storage.load_missions()?;
        let (mission_id, added) = attach_report_in_memory(&mut missions, mission_query, report)?;
        if added {
            storage.save_missions(&missions)?;
        }
        Ok(mission_id)
    })
}

/// Executes `shipdeck report [options]` against `storage`.
pub fn run_report_command(storage: &StorageManager, args: &[String]) -> Result<String, String> {
    let mut mission_query = String::new();
    let mut agent = String::new();
    let mut verdict_raw = String::new();
    let mut summary = String::new();
    let mut findings = Vec::new();
    let mut file_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let next_val = |flag: &str, idx: usize| -> Result<String, String> {
            args.get(idx + 1)
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };

        if matches!(arg, "-h" | "--help") {
            return Ok(report_usage());
        } else if matches!(arg, "--task" | "-t" | "--mission" | "-m") {
            mission_query = next_val(arg, i)?;
            i += 2;
        } else if let Some(val) = arg
            .strip_prefix("--task=")
            .or_else(|| arg.strip_prefix("--mission="))
        {
            mission_query = val.to_string();
            i += 1;
        } else if matches!(arg, "--agent" | "-a") {
            agent = next_val(arg, i)?;
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--agent=") {
            agent = val.to_string();
            i += 1;
        } else if matches!(arg, "--verdict" | "-v") {
            verdict_raw = next_val(arg, i)?;
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--verdict=") {
            verdict_raw = val.to_string();
            i += 1;
        } else if matches!(arg, "--summary" | "-s") {
            summary = next_val(arg, i)?;
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--summary=") {
            summary = val.to_string();
            i += 1;
        } else if matches!(arg, "--finding" | "-f") {
            let raw = next_val(arg, i)?;
            findings.push(parse_finding_spec(&raw)?);
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--finding=") {
            findings.push(parse_finding_spec(val)?);
            i += 1;
        } else if arg == "--file" {
            file_path = Some(PathBuf::from(next_val(arg, i)?));
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--file=") {
            file_path = Some(PathBuf::from(val));
            i += 1;
        } else {
            return Err(format!("Unknown report option: {arg}\n\n{}", report_usage()));
        }
    }

    let (resolved_mission, mut report) = if let Some(path) = file_path {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read report file {}: {e}", path.display()))?;
        let (file_mission, file_report) = parse_inbox_report_toml(&raw)?;
        let m = if mission_query.trim().is_empty() {
            file_mission
        } else {
            mission_query
        };
        (m, file_report)
    } else {
        let verdict = if verdict_raw.trim().is_empty() {
            ReportVerdict::Comment
        } else {
            ReportVerdict::parse(&verdict_raw).ok_or_else(|| {
                format!(
                    "Invalid --verdict '{}'; expected complete, needs_follow_up, note, or blocked (also accepts approve, request_changes, comment)",
                    verdict_raw.trim()
                )
            })?
        };
        (
            mission_query,
            AgentReport {
                id: Uuid::new_v4(),
                created_at: Timestamp::now(),
                agent: if agent.trim().is_empty() {
                    "Agent".to_string()
                } else {
                    agent.trim().to_string()
                },
                verdict,
                submitted_checks_digest: None,
                suggested_verifications: Vec::new(),
                summary: summary.trim().to_string(),
                findings: Vec::new(),
            },
        )
    };

    // Allow CLI flags to supplement/override `--file` fields
    if !agent.trim().is_empty() {
        report.agent = agent.trim().to_string();
    }
    if !verdict_raw.trim().is_empty() {
        report.verdict = ReportVerdict::parse(&verdict_raw).ok_or_else(|| {
            format!(
                "Invalid --verdict '{}'; expected approve, request_changes, comment, or blocked",
                verdict_raw.trim()
            )
        })?;
    }
    if !summary.trim().is_empty() {
        report.summary = summary.trim().to_string();
    }
    report.findings.extend(findings);

    if report.summary.trim().is_empty() && report.findings.is_empty() {
        return Err(
            "Report must include --summary or at least one --finding (or --file)".to_string(),
        );
    }

    let verdict_label = report.verdict.label();
    let finding_count = report.findings.len();
    let mission_id = attach_report_to_storage(storage, &resolved_mission, report)?;
    Ok(format!(
        "Attached {verdict_label} report ({finding_count} finding(s)) to task {mission_id}"
    ))
}

pub fn report_usage() -> String {
    "Usage: shipdeck [--data-dir <PATH>] report [options]\n\
     \n\
     Options:\n\
     \x20 -t, --task <UUID>          Target task UUID (or unique prefix; alias: --mission)\n\
     \x20 -a, --agent <NAME>         Agent or role name (default: Agent)\n\
     \x20 -v, --verdict <OUTCOME>    complete | needs_follow_up | note | blocked\n\
     \x20 -s, --summary <TEXT>       Concise report summary\n\
     \x20 -f, --finding <SPEC>       Repeatable: severity|title|[file[:line]|]details\n\
     \x20     --file <PATH.toml>     Load report payload from a TOML file\n\
     \x20 -h, --help                 Show this help message"
        .to_string()
}
