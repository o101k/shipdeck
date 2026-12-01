use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use squaddeck::mcp::daemon::{self, McpPaths, ServerStatus};
use squaddeck::mcp::http::HttpServer;
use squaddeck::mcp::log::{ServerLog, clear, tail_lines};
use squaddeck::mcp::protocol::McpServer;
use squaddeck::mcp::tools::{ToolContext, call_tool};
use squaddeck::model::{FindingSeverity, MissionStatus, ReportVerdict};
use squaddeck::presets::{MISSION_SAMPLE_MODAL, MISSION_SAMPLE_STRIPE};
use squaddeck::storage::StorageManager;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("squaddeck_mcp_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct DaemonGuard {
    paths: McpPaths,
    port: u16,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = daemon::stop(&self.paths, self.port);
    }
}

fn free_ephemeral_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn make_server(dir: &Path) -> McpServer {
    let storage = StorageManager::with_root(dir);
    storage.load_or_seed().expect("seed storage");
    let log = Arc::new(ServerLog::open(&storage.mcp_dir().join("server.log"), "", false));
    McpServer::new(storage, log)
}

#[test]
fn protocol_initialize_ping_tools_errors_notifications_and_batches() {
    let tmp = TempDir::new("protocol");
    let server = make_server(&tmp.path);

    // 1. initialize
    let init_resp = server
        .handle_value(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "clientInfo": { "name": "test-client", "version": "1.0" }
            }
        }))
        .expect("initialize response");
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "squaddeck");
    assert!(init_resp["result"]["instructions"].as_str().unwrap().contains("get_mission"));

    // 2. ping
    let ping_resp = server
        .handle_value(&json!({ "jsonrpc": "2.0", "id": "p1", "method": "ping" }))
        .expect("ping response");
    assert_eq!(ping_resp["id"], "p1");
    assert_eq!(ping_resp["result"], json!({}));

    // 3. tools/list
    let list_resp = server
        .handle_value(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .expect("tools/list response");
    let tools = list_resp["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "list_missions",
            "get_mission",
            "get_repo_context",
            "submit_report",
            "set_mission_status",
        ]
    );

    // 4. unknown method error
    let unknown_resp = server
        .handle_value(&json!({ "jsonrpc": "2.0", "id": 3, "method": "nope/unknown" }))
        .expect("unknown method error");
    assert_eq!(unknown_resp["error"]["code"], -32601);

    // 5. parse error
    let parse_err = server
        .handle_text("{not valid json")
        .expect("parse error response");
    assert_eq!(parse_err["error"]["code"], -32700);

    // 6. notification returns None
    let notif = server.handle_value(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }));
    assert!(notif.is_none());

    // 7. batch request (2 requests + 1 notification -> 2 responses)
    let batch_resp = server
        .handle_value(&json!([
            { "jsonrpc": "2.0", "id": 10, "method": "ping" },
            { "jsonrpc": "2.0", "method": "notifications/initialized" },
            { "jsonrpc": "2.0", "id": 11, "method": "unknown/method" }
        ]))
        .expect("batch response");
    let arr = batch_resp.as_array().expect("batch array");
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["id"], 10);
    assert_eq!(arr[0]["result"], json!({}));
    assert_eq!(arr[1]["id"], 11);
    assert_eq!(arr[1]["error"]["code"], -32601);

    // Empty batch -> invalid request
    let empty_batch = server
        .handle_value(&json!([]))
        .expect("empty batch error");
    assert_eq!(empty_batch["error"]["code"], -32600);
}

#[test]
fn tools_end_to_end_missions_repos_reports_and_status() {
    let tmp = TempDir::new("tools");
    let storage = StorageManager::with_root(&tmp.path);
    storage.load_or_seed().expect("seed");
    let ctx = ToolContext::new(storage.clone());

    // 1. list_missions (active / done / all + repo filter)
    let active = call_tool(&ctx, "list_missions", &json!({ "status": "active" })).unwrap();
    assert!(active.contains("3 mission(s) (active)"));
    assert!(active.contains("Stripe webhook"));

    let done_empty = call_tool(&ctx, "list_missions", &json!({ "status": "done" })).unwrap();
    assert!(done_empty.contains("No done missions found"));

    let filtered = call_tool(&ctx, "list_missions", &json!({ "repo": "acme-api-rust" })).unwrap();
    assert!(filtered.contains("1 mission(s)"));
    assert!(filtered.contains("Stripe webhook"));

    // 2. get_mission by full UUID, prefix, and legacy PR ref (#999) + status transition to Reviewing
    let by_uuid = call_tool(
        &ctx,
        "get_mission",
        &json!({ "mission_id": MISSION_SAMPLE_STRIPE.to_string() }),
    )
    .unwrap();
    assert!(by_uuid.contains("status set to Reviewing"));
    assert!(by_uuid.contains("Stripe webhook"));

    let (missions_after_get, _) = storage.load_missions_and_stats().unwrap();
    let stripe = missions_after_get
        .iter()
        .find(|m| m.id == MISSION_SAMPLE_STRIPE)
        .unwrap();
    assert_eq!(stripe.status, MissionStatus::Reviewing);

    // Lookup by UUID with mark_reviewing=false preserves Queued status
    let by_modal_uuid = call_tool(
        &ctx,
        "get_mission",
        &json!({ "mission_id": MISSION_SAMPLE_MODAL.to_string(), "mark_reviewing": false }),
    )
    .unwrap();
    assert!(by_modal_uuid.contains(&MISSION_SAMPLE_MODAL.to_string()));
    let (missions_after_modal, _) = storage.load_missions_and_stats().unwrap();
    let modal = missions_after_modal
        .iter()
        .find(|m| m.id == MISSION_SAMPLE_MODAL)
        .unwrap();
    assert_eq!(modal.status, MissionStatus::Queued);

    // Lookup by ambiguous UUID prefix returns a clear error
    let ambig = call_tool(&ctx, "get_mission", &json!({ "mission_id": "00000005" })).unwrap_err();
    assert!(ambig.contains("ambiguous"));

    // Lookup by unique UUID prefix (>= 4 chars) and legacy PR ref using a mission with a distinct UUID
    let distinct_id = Uuid::from_u128(0xdead_beef_1234_4000_8000_0000_0000_0001);
    {
        let (mut missions, _) = storage.load_missions_and_stats().unwrap();
        missions.push(squaddeck::model::Mission {
            id: distinct_id,
            title: "Distinct prefix test PR".to_string(),
            pr_ref: "#999".to_string(),
            ..Default::default()
        });
        storage.save_missions(&missions).unwrap();
    }
    let by_prefix = call_tool(
        &ctx,
        "get_mission",
        &json!({ "mission_id": "deadbeef", "mark_reviewing": false }),
    )
    .unwrap();
    assert!(by_prefix.contains(&distinct_id.to_string()));
    let by_legacy_pr = call_tool(
        &ctx,
        "get_mission",
        &json!({ "mission_id": "#999", "mark_reviewing": false }),
    )
    .unwrap();
    assert!(by_legacy_pr.contains(&distinct_id.to_string()));

    // 3. get_repo_context (list & single)
    let repo_list = call_tool(&ctx, "get_repo_context", &json!({})).unwrap();
    assert!(repo_list.contains("acme-api-rust"));
    assert!(repo_list.contains("pulse-web-app"));

    let repo_one = call_tool(&ctx, "get_repo_context", &json!({ "repo": "acme-api-rust" })).unwrap();
    assert!(repo_one.contains("acme-api-rust"));

    // 4. submit_report with findings + verdict + mark_done=true
    let submit = call_tool(
        &ctx,
        "submit_report",
        &json!({
            "mission_id": MISSION_SAMPLE_STRIPE.to_string(),
            "agent": "Claude Code",
            "verdict": "request_changes",
            "summary": "Found missing replay timestamp window check.",
            "findings": [
                {
                    "severity": "blocker",
                    "title": "No timestamp tolerance check",
                    "file": "src/webhooks/stripe.rs",
                    "line": 84,
                    "details": "Reject events older than 5 minutes."
                }
            ],
            "mark_done": true
        }),
    )
    .unwrap();
    assert!(submit.contains("Request Changes"));
    assert!(submit.contains("1 finding(s)"));
    assert!(submit.contains("Mission status: done"));

    let (missions_after_report, stats_after_report) = storage.load_missions_and_stats().unwrap();
    let stripe_done = missions_after_report
        .iter()
        .find(|m| m.id == MISSION_SAMPLE_STRIPE)
        .unwrap();
    assert_eq!(stripe_done.status, MissionStatus::Done);
    assert_eq!(stripe_done.reports.len(), 1);
    assert_eq!(stripe_done.reports[0].agent, "Claude Code");
    assert_eq!(stripe_done.reports[0].verdict, ReportVerdict::RequestChanges);
    assert_eq!(stripe_done.reports[0].findings.len(), 1);
    assert_eq!(
        stripe_done.reports[0].findings[0].severity,
        FindingSeverity::Blocker
    );
    assert_eq!(stripe_done.reports[0].findings[0].line, Some(84));
    assert_eq!(stats_after_report.cleared_today, 1);

    // Verify list_missions with done/all reflects the completed mission
    let done_list = call_tool(&ctx, "list_missions", &json!({ "status": "done" })).unwrap();
    assert!(done_list.contains("1 mission(s) (done)"));
    let all_list = call_tool(&ctx, "list_missions", &json!({ "status": "all" })).unwrap();
    assert!(all_list.contains("4 mission(s) (all)"));

    // 5. set_mission_status
    let set_st = call_tool(
        &ctx,
        "set_mission_status",
        &json!({ "mission_id": MISSION_SAMPLE_MODAL.to_string(), "status": "reviewing" }),
    )
    .unwrap();
    assert!(set_st.contains("is now reviewing"));
    let (missions_final, _) = storage.load_missions_and_stats().unwrap();
    let modal_final = missions_final
        .iter()
        .find(|m| m.id == MISSION_SAMPLE_MODAL)
        .unwrap();
    assert_eq!(modal_final.status, MissionStatus::Reviewing);
}

#[test]
fn http_transport_health_mcp_origin_and_shutdown_auth() {
    let tmp = TempDir::new("http");
    let storage = StorageManager::with_root(&tmp.path);
    storage.load_or_seed().expect("seed");
    let log = Arc::new(ServerLog::open(&storage.mcp_dir().join("server.log"), "", false));

    let server = HttpServer::bind(storage, 0, log, false).expect("bind http server");
    let port = server.port();
    std::thread::spawn(move || server.run());

    let timeout = Duration::from_secs(2);

    // 1. GET /health
    let (status, body) = daemon::http_request(port, "GET", "/health", &[], "", timeout).unwrap();
    assert_eq!(status, 200);
    let health: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(health["name"], "squaddeck");
    assert_eq!(health["port"], port);

    // 2. POST /mcp (initialize)
    let init_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-11-25" }
    })
    .to_string();
    let (status, body) = daemon::http_request(
        port,
        "POST",
        "/mcp",
        &[("Content-Type", "application/json")],
        &init_body,
        timeout,
    )
    .unwrap();
    assert_eq!(status, 200);
    let resp: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(resp["result"]["serverInfo"]["name"], "squaddeck");

    // 3. POST /mcp (tools/call -> list_missions)
    let call_body = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": "list_missions", "arguments": { "status": "active" } }
    })
    .to_string();
    let (status, body) = daemon::http_request(
        port,
        "POST",
        "/mcp",
        &[("Content-Type", "application/json")],
        &call_body,
        timeout,
    )
    .unwrap();
    assert_eq!(status, 200);
    let resp: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(resp["result"]["isError"], false);
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Stripe webhook"));

    // 4. GET /mcp -> 405
    let (status, _) = daemon::http_request(port, "GET", "/mcp", &[], "", timeout).unwrap();
    assert_eq!(status, 405);

    // 5. Bad Origin -> 403
    let (status, _) = daemon::http_request(
        port,
        "POST",
        "/mcp",
        &[("Origin", "https://evil.example")],
        &init_body,
        timeout,
    )
    .unwrap();
    assert_eq!(status, 403);

    // 6. POST /control/shutdown with bad token -> 401
    let (status, _) = daemon::http_request(
        port,
        "POST",
        "/control/shutdown",
        &[("X-SquadDeck-Token", "wrong-token")],
        "",
        timeout,
    )
    .unwrap();
    assert_eq!(status, 401);
}

#[test]
fn server_log_open_write_tail_and_clear() {
    let tmp = TempDir::new("log");
    let log_path = tmp.path.join("mcp").join("server.log");
    let log = ServerLog::open(&log_path, "[test]", false);

    log.info("first info line");
    log.warn("second warn line");
    log.error("third error line");

    let all = tail_lines(&log_path, 100);
    assert_eq!(all.len(), 3);
    assert!(all[0].contains("INFO ") && all[0].contains("[test] first info line"));
    assert!(all[1].contains("WARN ") && all[1].contains("second warn line"));
    assert!(all[2].contains("ERROR") && all[2].contains("third error line"));

    let last_two = tail_lines(&log_path, 2);
    assert_eq!(last_two.len(), 2);
    assert!(last_two[0].contains("second warn line"));
    assert!(last_two[1].contains("third error line"));

    clear(&log_path).expect("clear log");
    let after_clear = tail_lines(&log_path, 100);
    assert!(after_clear.is_empty());
}

#[test]
fn daemon_start_probe_mcp_request_and_stop_lifecycle() {
    let tmp = TempDir::new("daemon");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_squaddeck"));
    let port = free_ephemeral_port();
    let paths = McpPaths::new(&tmp.path.join("mcp"));

    // Guard guarantees the spawned daemon is always stopped even if an assertion fails.
    let _guard = DaemonGuard {
        paths: paths.clone(),
        port,
    };

    let info = daemon::start(&exe, &tmp.path, port).expect("start daemon");
    assert_eq!(info.port, port);
    assert_ne!(info.pid, 0);

    match daemon::probe(&paths, port) {
        ServerStatus::Running(probed) => {
            assert_eq!(probed.port, port);
            assert_eq!(probed.pid, info.pid);
            assert_eq!(probed.data_dir, tmp.path.display().to_string());
        }
        other => panic!("expected Running status, got {other:?}"),
    }

    // Exercise POST /mcp against the live detached daemon
    let req_body = json!({
        "jsonrpc": "2.0",
        "id": 42,
        "method": "tools/list"
    })
    .to_string();
    let (status, body) = daemon::http_request(
        port,
        "POST",
        "/mcp",
        &[("Content-Type", "application/json")],
        &req_body,
        Duration::from_secs(2),
    )
    .expect("POST /mcp to daemon");
    assert_eq!(status, 200);
    let resp: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(resp["id"], 42);
    assert_eq!(resp["result"]["tools"].as_array().unwrap().len(), 5);

    // Graceful shutdown via daemon::stop
    daemon::stop(&paths, port).expect("stop daemon");
    assert_eq!(daemon::probe(&paths, port), ServerStatus::Stopped);
}

#[test]
fn mcp_get_mission_and_list_missions_serve_pr_local_squad() {
    use squaddeck::model::{Mission, SubagentStep};

    let tmp = TempDir::new("mcp_pr_local_squad");
    let storage = StorageManager::with_root(&tmp.path);
    let (mut data, _) = storage.load_or_seed().expect("seed");

    let mut mission = Mission {
        id: Uuid::new_v4(),
        repo_id: data.repos.first().map(|r| r.id),
        ..Default::default()
    };
    let local_id = mission.add_new_local_template(
        "One-Off Cache Audit Squad".to_string(),
        "PR-only squad for Redis TTL changes".to_string(),
    );
    mission
        .local_template_mut(local_id)
        .unwrap()
        .steps
        .push(SubagentStep {
            id: Uuid::new_v4(),
            name: "TTL Invalidation Scout".to_string(),
            role: "Cache Auditor".to_string(),
            badge_code: "CACH".to_string(),
            wave: 1,
            model_name: "Claude Sonnet 4.6".to_string(),
            effort: "high".to_string(),
            objective: "Verify cache keys invalidate atomically on write.".to_string(),
            output_contract: "List every cache key and TTL path.".to_string(),
            ..Default::default()
        });
    let mission_id = mission.id;
    data.missions.insert(0, mission);
    storage.save_missions(&data.missions).expect("save missions");

    let ctx = ToolContext::new(storage);
    let listed = call_tool(&ctx, "list_missions", &json!({ "status": "active" })).unwrap();
    assert!(listed.contains("One-Off Cache Audit Squad"));

    let playbook = call_tool(
        &ctx,
        "get_mission",
        &json!({ "mission_id": mission_id.to_string(), "mark_reviewing": false }),
    )
    .unwrap();
    assert!(playbook.contains("One-Off Cache Audit Squad"));
    assert!(playbook.contains("TTL Invalidation Scout"));
    assert!(playbook.contains("Verify cache keys invalidate atomically on write."));
    assert!(playbook.contains("`Claude Sonnet 4.6`"));
}

