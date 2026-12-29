use super::{
    catalog::{Catalog, Context, Empty, Mode::*, Result},
    tasks::relative,
};
use crate::{model::*, report_cli, ui::verification};
use serde_json::json;
use uuid::Uuid;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    Complete,
    NeedsFollowUp,
    Blocked,
    Note,
}
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Severity {
    Blocker,
    Major,
    Minor,
    Nit,
    Info,
}
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Finding {
    severity: Severity,
    title: String,
    file: Option<String>,
    line: Option<u32>,
    details: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Suggestion {
    check: String,
    replaces: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SubmitReport {
    task_id: Uuid,
    pass_number: u16,
    /// A fresh UUID per report. Retain for all retries of this report.
    report_id: Uuid,
    agent: String,
    verdict: Verdict,
    summary: String,
    findings: Option<Vec<Finding>>,
    suggested_verifications: Option<Vec<Suggestion>>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    task_id: Uuid,
    report_id: Uuid,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Mark {
    task_id: Uuid,
    unread: bool,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Review {
    task_id: Uuid,
    report_id: Uuid,
    index: usize,
    approve: bool,
    edited_check: Option<String>,
    confirm: bool,
}

pub(super) fn hide_paths(report: &mut AgentReport) {
    report.submitted_checks_digest = None;
    for finding in &mut report.findings {
        if finding.file.as_ref().is_some_and(|file| !relative(file)) {
            finding.file = None;
        }
    }
}
fn submit(c: &mut Context, a: SubmitReport) -> Result {
    if c.task(a.task_id)?.effective_pass_number() != a.pass_number {
        return Err("Wrong pass_number for task_id");
    }
    let single = |s: &str| !s.trim().is_empty() && !s.contains(['\n', '\r']);
    if a.report_id.is_nil() || !single(&a.agent) || a.summary.trim().is_empty() {
        return Err("Supply a report UUID, agent and nonempty summary");
    }
    let mut report = AgentReport {
        id: a.report_id,
        agent: a.agent,
        summary: a.summary,
        verdict: match a.verdict {
            Verdict::Complete => ReportVerdict::Approve,
            Verdict::NeedsFollowUp => ReportVerdict::RequestChanges,
            Verdict::Note => ReportVerdict::Comment,
            Verdict::Blocked => ReportVerdict::Blocked,
        },
        ..Default::default()
    };
    for f in a.findings.unwrap_or_default() {
        if !single(&f.title)
            || f.file.as_deref().is_some_and(|s| !relative(s))
            || f.line == Some(0)
            || (f.line.is_some() && f.file.is_none())
        {
            return Err("Supply finding title, optional repo-relative file and positive line");
        }
        let severity = match f.severity {
            Severity::Blocker => FindingSeverity::Blocker,
            Severity::Major => FindingSeverity::Major,
            Severity::Minor => FindingSeverity::Minor,
            Severity::Nit => FindingSeverity::Nit,
            Severity::Info => FindingSeverity::Info,
        };
        report.findings.push(ReportFinding {
            title: f.title,
            severity,
            file: f.file,
            line: f.line,
            details: f.details.unwrap_or_default(),
        });
    }
    for s in a.suggested_verifications.unwrap_or_default() {
        if !single(&s.check) || s.replaces.as_deref().is_some_and(|old| !single(old)) {
            return Err("Use single-line verification suggestions");
        }
        report.suggested_verifications.push(VerificationSuggestion {
            check: s.check,
            replaces: s.replaces,
        });
    }
    let (task_id, added) =
        report_cli::attach_report_in_memory(&mut c.data.missions, &a.task_id.to_string(), report)
            .map_err(|_| "Conflicting report_id or target")?;
    Ok(json!({"task_id":task_id,"pass_number":a.pass_number,"report_id":a.report_id,"added":added}))
}
fn review(c: &mut Context, a: Review) -> Result {
    if !a.confirm {
        return Err("Obtain user approval and pass confirm=true");
    }
    let i = c.index(a.task_id)?;
    let m = &mut c.data.missions[i];
    let report = m
        .reports
        .iter()
        .position(|r| r.id == a.report_id)
        .ok_or("Report not found")?;
    let suggestion = m.reports[report]
        .suggested_verifications
        .get(a.index)
        .cloned()
        .ok_or("Invalid suggestion index")?;
    if a.approve {
        let repo = if m.is_fast_mode() {
            m.inline_repo.as_mut()
        } else {
            c.data.repos.iter_mut().find(|r| Some(r.id) == m.repo_id)
        }
        .ok_or("No linked repository")?;
        verification::approve(
            &mut repo.verification_notes,
            &suggestion,
            a.edited_check.as_deref().unwrap_or(&suggestion.check),
        )?;
        // Existing checks are filtered by the GUI. Keep the original report
        // as evidence and commit only the single affected guidance store.
    } else {
        m.reports[report].suggested_verifications.remove(a.index);
    }
    Ok(json!({"approved":a.approve}))
}
pub(super) fn register(t: &mut Catalog) {
    t.add("report_submit", Submit, "Append a report to one exact task_id and pass_number. Generate one UUID report_id and retry unchanged. No revision needed. Advances queued/dispatched to Reviewing.", submit);
    t.add("report_get", Read, "Read a report on its exact pass without changing unread status. Use task_get for all report IDs.", |c, a: Report| {
        let mut r = c
            .task(a.task_id)?
            .reports
            .iter()
            .find(|r| r.id == a.report_id)
            .ok_or("Unknown report on this pass")?
            .clone();
        hide_paths(&mut r);
        Ok(json!(r))
    });
    t.add(
        "report_mark",
        Write,
        "Mark the reports on this exact pass read or unread.",
        |c, a: Mark| {
            let i = c.index(a.task_id)?;
            let m = &mut c.data.missions[i];
            if a.unread && m.reports.is_empty() {
                return Err("No reports to mark");
            }
            m.has_unread_reports = a.unread;
            Ok(json!({"unread":a.unread}))
        },
    );
    t.add("verification_review", Write, "With explicit user approval, approve or dismiss a zero-based report suggestion. Approval updates shared or inline guidance.", review);
    t.add("inbox_status", Read, "Count pending local fallback reports and skipped entries, without exposing filenames or consuming files.", |c, _: Empty| {
        let mut preview = c.data.missions.clone();
        let batch = c.store.stage_inbox(&mut preview);
        Ok(json!({"new":batch.added,"skipped":batch.skipped}))
    });
    t.add(
        "inbox_ingest",
        Write,
        "Attach valid local fallback reports, leaving invalid files for local review.",
        |c, _: Empty| {
            c.inbox = c.store.stage_inbox(&mut c.data.missions);
            Ok(json!({"added":c.inbox.added,"skipped":c.inbox.skipped}))
        },
    );
}
