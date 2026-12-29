//! Process-level client fixture against the same executable configured in agents.
use base64::prelude::*;
use image::ImageEncoder;
use serde_json::{Value, json};
use shipdeck::{
    ShipDeckApp,
    model::*,
    notify::{DesktopNotifier, Destination},
    storage::{AppData, StorageManager},
    ui::theme::ThemeTokens,
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, Barrier, Mutex},
};
use uuid::Uuid;

struct Client {
    child: Child,
    out: BufReader<ChildStdout>,
    id: u32,
}
impl Drop for Client {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}
impl Client {
    fn connect(root: &Path, flags: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_shipdeck"))
            .args(["mcp", "--data-dir"])
            .arg(root)
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self { child, out, id: 0 };
        let hello=client.rpc("initialize",json!({"protocolVersion":"2025-11-25","clientInfo":{"name":"fixture","version":"1"},"capabilities":{}}));
        assert_eq!(hello["protocolVersion"], "2025-11-25");
        assert!(hello["capabilities"]["tools"].is_object());
        client.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string());
        client
    }
    fn send(&mut self, s: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{s}").unwrap();
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.out.read_line(&mut line).unwrap() > 0);
        serde_json::from_str(&line).unwrap()
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(
            &json!({"jsonrpc":"2.0","method":method,"params":params,"id":self.id}).to_string(),
        );
        let res = self.read();
        assert_eq!(res["id"], self.id);
        assert_eq!(res["jsonrpc"], "2.0");
        assert!(res.get("error").is_none(), "{res}");
        res["result"].clone()
    }
    fn call(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":args}))
    }
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let result = self.call(name, args);
        assert_eq!(result["isError"], false, "{name}: {result}");
        assert!(result["structuredContent"]["revision"].is_string());
        result["structuredContent"]["data"].clone()
    }
    fn change(&mut self, name: &str, mut args: Value) -> Value {
        args["expected_revision"] = self.rev();
        self.ok(name, args)
    }
    fn rev(&mut self) -> Value {
        self.call("overview", json!({}))["structuredContent"]["revision"].clone()
    }
    fn denied(&mut self, name: &str, args: Value) {
        let before = self.rev();
        let result = self.call(name, args);
        assert_eq!(result["isError"], true, "{name}: {result}");
        assert_eq!(self.rev(), before);
    }
}
fn report(task: &Value) -> Value {
    json!({"task_id":task,"pass_number":1,"report_id":Uuid::new_v4(),"agent":"Fixture",
        "verdict":"needs_follow_up","summary":"Verified restart",
        "findings":[{"title":"Check the version","file":"src/main.rs","line":1,"severity":"major"}],
        "suggested_verifications":[{"check":"Test upgrades"}]})
}
#[test]
fn discovery_permissions_and_malformed_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let mut reader = Client::connect(tmp.path(), &[]);
    reader.send("{");
    assert_eq!(reader.read()["error"]["code"], -32700);
    reader.send(r#"{"jsonrpc":"2.0","id":"test","method":"unknown"}"#);
    assert_eq!(reader.read()["error"]["code"], -32601);
    reader.send(
        r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"task_create","arguments":{}}}"#,
    );
    reader.rpc("ping", json!({}));
    let list = reader.rpc("tools/list", json!({}));
    for t in list["tools"].as_array().unwrap() {
        assert_eq!(t["annotations"]["readOnlyHint"], true);
    }
    let rev = reader.rev();
    reader.denied("task_create", json!({"expected_revision":rev,"fields":{}}));
    reader.denied("task_get", json!({"task_id":"../etc/passwd"}));
    reader.denied("task_list", json!({"extra":true}));
    reader.denied("ports_list", json!({}));
    reader.denied("shell", json!({}));
    assert!(!tmp.path().join("missions.toml").exists());
    assert_eq!(
        reader.rpc("resources/list", json!({}))["resources"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        reader.rpc("resources/templates/list", json!({}))["resourceTemplates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let mut writer = Client::connect(tmp.path(), &["--write", "--allow-delete", "--local"]);
    let all = writer.rpc("tools/list", json!({}));
    let tools = all["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 43);
    let mut names = std::collections::HashSet::new();
    for tool in tools {
        assert!(names.insert(tool["name"].as_str().unwrap()));
        assert!(tool["description"].as_str().unwrap().len() > 15);
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
}

#[test]
fn workflow_reports_pass_targeting_and_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::connect(tmp.path(), &["--write"]);
    let repo = c.change("repo_save", json!({"fields":{"name":"Example"}}))["repo_id"].clone();
    let templates = c.ok("playbook_list", json!({}));
    let playbook = c.change(
        "playbook_install",
        json!({"slug":templates["starters"][0]["slug"]}),
    )["playbook_id"]
        .clone();
    let id=c.change("task_create",json!({"fields":{"repo_id":repo,"playbook_id":playbook,"requirements":["**persist**\nreport"],"reference_files":["src/lib.rs"]}}))["task_id"].clone();
    let rev = c.rev();
    let mut wrong = report(&id);
    wrong["pass_number"] = json!(2);
    c.denied("report_submit", wrong);
    c.denied(
        "task_delete",
        json!({"task_id":id,"confirm_delete":id,"whole_series":true,"expected_revision":rev}),
    );
    c.denied(
        "task_update",
        json!({"task_id":id,"fields":{"reference_files":["../../bad"]},"expected_revision":rev}),
    );
    c.denied(
        "task_update",
        json!({"task_id":id,"fields":{"repo_id":Uuid::new_v4()},"expected_revision":rev}),
    );
    for kind in ["tasks", "briefs"] {
        let resource = c.rpc(
            "resources/read",
            json!({"uri":format!("shipdeck://{kind}/{}",id.as_str().unwrap())}),
        );
        assert!(
            resource["contents"][0]["text"]
                .as_str()
                .unwrap()
                .contains("persist")
        );
    }
    let brief = c.ok("brief_get", json!({"task_id":id}));
    assert!(
        brief["markdown"]
            .as_str()
            .unwrap()
            .contains("report_submit")
    );
    assert!(!brief.to_string().contains(tmp.path().to_str().unwrap()));
    let file = c.change("brief_save", json!({"task_id":id}));
    assert!(
        fs::read_to_string(
            tmp.path()
                .join("missions")
                .join(file["filename"].as_str().unwrap())
        )
        .unwrap()
        .contains("report-inbox")
    );
    let payload = report(&id);
    assert_eq!(c.ok("report_submit", payload.clone())["added"], true);
    drop(c);
    let mut c = Client::connect(tmp.path(), &["--write", "--allow-delete"]);
    let post = c.rev();
    assert_eq!(c.ok("report_submit", payload.clone())["added"], false);
    assert_eq!(post, c.rev());
    let mut conflict = payload.clone();
    conflict["summary"] = json!("changed");
    c.denied("report_submit", conflict);
    let search = c.ok(
        "task_list",
        json!({"query":"example restart","unread":true}),
    );
    assert_eq!(search["tasks"][0]["status"], "Reviewing");
    let report_id = &payload["report_id"];
    c.change(
        "verification_review",
        json!({"task_id":id,"report_id":report_id,"index":0,"approve":true,"confirm":true}),
    );
    assert_eq!(
        c.ok("repo_get", json!({"repo_id":repo}))["verification_notes"],
        "- Test upgrades"
    );
    c.change("report_mark", json!({"task_id":id,"unread":false}));
    let next = c.change(
        "pass_create",
        json!({"task_id":id,"report_id":report_id,"finding_indices":[0]}),
    );
    assert_eq!(next["pass_number"], 2);
    let next_id = &next["task_id"];
    let rev = c.rev();
    c.denied("pass_create", json!({"task_id":id,"expected_revision":rev}));
    c.denied(
        "pass_create",
        json!({"task_id":next_id,"report_id":report_id,"expected_revision":rev}),
    );
    c.denied("task_delete",json!({"task_id":next_id,"whole_series":true,"confirm_delete":next_id,"expected_revision":rev}));
    c.change(
        "carried_update",
        json!({"task_id":next_id,"index":0,"disposition":"VerifyFix"}),
    );
    c.change("snooze_set", json!({"task_id":id,"until":"indefinite"}));
    c.change(
        "status_set",
        json!({"task_id":id,"status":"Done","whole_series":true}),
    );
    assert_eq!(c.ok("task_list", json!({"done":true}))["total"], 2);
    c.change(
        "task_delete",
        json!({"task_id":next_id,"whole_series":true,"confirm_delete":id}),
    );
    assert_eq!(c.ok("task_list", json!({}))["total"], 0);
}

struct Notices(Arc<Mutex<Vec<Destination>>>);
impl DesktopNotifier for Notices {
    fn notify(&self, _: &str, _: &str) {}
    fn notify_to(&self, _: &str, _: &str, d: Destination) {
        self.0.lock().unwrap().push(d);
    }
}

#[test]
fn concurrent_clients_gui_and_cli_keep_edits_and_notify_once() {
    let tmp = tempfile::tempdir().unwrap();
    let store = StorageManager::with_root(tmp.path());
    let task = Mission::default();
    let id = task.id;
    store
        .save_all(&AppData {
            missions: vec![task],
            ..Default::default()
        })
        .unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut gui =
        ShipDeckApp::new(store.clone()).with_desktop_notifier(Box::new(Notices(events.clone())));
    gui.data.missions[0].notes = "GUI edit".into();
    let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
    let mut first = Client::connect(tmp.path(), &["--write"]);
    let rev = first.rev();
    let barrier = Arc::new(Barrier::new(3));
    let results = std::thread::scope(|scope| {
        let mut handles = vec![];
        for title in ["first", "second"] {
            let barrier = barrier.clone();
            let rev = rev.clone();
            let root = tmp.path();
            handles.push(scope.spawn(move || {
                let mut c = Client::connect(root, &["--write"]);
                barrier.wait();
                c.call(
                    "task_update",
                    json!({"task_id":id,"expected_revision":rev,"fields":{"title":title}}),
                )["isError"]
                    .as_bool()
                    .unwrap()
            }));
        }
        barrier.wait();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_ne!(results[0], results[1]);
    let payload = report(&json!(id));
    let mut second = Client::connect(tmp.path(), &["--write"]);
    std::thread::scope(|scope| {
        scope.spawn(|| first.ok("report_submit", payload.clone()));
        scope.spawn(|| second.ok("report_submit", report(&json!(id))));
        gui.poll_external_mission_changes_now(&tokens);
    });
    assert!(
        Command::new(env!("CARGO_BIN_EXE_shipdeck"))
            .arg("--data-dir")
            .arg(tmp.path())
            .args(["report", "--task", &id.to_string(), "--summary", "CLI"])
            .status()
            .unwrap()
            .success()
    );
    first.ok("report_submit", payload.clone());
    gui.poll_external_mission_changes_now(&tokens);
    gui.poll_external_mission_changes_now(&tokens);
    let on_disk = store.load_missions().unwrap();
    assert_eq!(on_disk, gui.data.missions);
    assert_eq!(on_disk[0].reports.len(), 3);
    assert!(on_disk[0].has_unread_reports);
    assert!(!on_disk[0].title.is_empty());
    assert_eq!(on_disk[0].notes, "GUI edit");
    assert_eq!(events.lock().unwrap().len(), 3);
    assert!(events.lock().unwrap().contains(&Destination::Report(
        id,
        serde_json::from_value(payload["report_id"].clone()).unwrap()
    )));
    gui.data.missions[0].title = "local edit".into();
    second.change(
        "task_update",
        json!({"task_id":id,"fields":{"title":"concurrent edit"}}),
    );
    gui.poll_external_mission_changes_now(&tokens);
    assert_eq!(gui.data.missions[0].title, "local edit");
    assert_eq!(store.load_missions().unwrap()[0].title, "concurrent edit");
}

#[test]
fn images_round_trip_without_disclosing_paths_or_other_passes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = Client::connect(tmp.path(), &["--write"]);
    let id =
        c.change("task_create", json!({"fields":{"requirements":["before"]}}))["task_id"].clone();
    let other = c.change("task_create", json!({"fields":{}}))["task_id"].clone();
    let rev = c.rev();
    c.denied(
        "image_add",
        json!({"task_id":id,"requirement_index":0,"png_base64":"AAAA","expected_revision":rev}),
    );
    c.denied("image_get", json!({"task_id":id,"image_id":"../../secret"}));
    c.denied("task_update",json!({"task_id":id,"fields":{"requirements":["![Reference image](</etc/passwd>)"]},"expected_revision":rev}));
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[10, 20, 30, 255], 1, 1, image::ExtendedColorType::Rgba8)
        .unwrap();
    let image = c.change(
        "image_add",
        json!({"task_id":id,"requirement_index":0,"png_base64":BASE64_STANDARD.encode(png)}),
    )["image_id"]
        .clone();
    let got = c.ok("task_get", json!({"task_id":id}));
    assert_eq!(got["image_ids"][0], image);
    assert!(!got.to_string().contains(tmp.path().to_str().unwrap()));
    c.change(
        "task_update",
        json!({"task_id":id,"fields":{"requirements":got["requirements"]}}),
    );
    c.denied("image_get", json!({"task_id":other,"image_id":image}));
    let get = json!({"task_id":id,"image_id":image});
    assert_eq!(
        c.call("image_get", get.clone())["content"][0]["type"],
        "image"
    );
    let next = c.change("pass_create", json!({"task_id":id}));
    let path = tmp
        .path()
        .join("reference-images")
        .join(format!("{}.png", image.as_str().unwrap()));
    c.change(
        "image_remove",
        json!({"task_id":id,"requirement_index":0,"image_id":image}),
    );
    assert!(path.exists());
    c.denied("image_get", get);
    let pass_get = json!({"task_id":next["task_id"],"image_id":image});
    c.ok("image_get", pass_get.clone());
    #[cfg(unix)]
    {
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("missions.toml"), &path).unwrap();
        c.denied("image_get", pass_get);
    }
}

#[test]
fn secrets_inbox_and_unsafe_store() {
    let tmp = tempfile::tempdir().unwrap();
    let store = StorageManager::with_root(tmp.path());
    let repo = RepoProfile {
        remote_url: "https://token:PRIVATE@example.org".into(),
        local_path: Some(tmp.path().into()),
        name: "Profile".into(),
        custom_vars: vec![RepoVar {
            key: "TOKEN".into(),
            value: "PRIVATE".into(),
        }],
        commands: RepoCommands {
            test: "PRIVATE".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let repo_id = repo.id;
    let m = Mission {
        repo_id: Some(repo_id),
        notes: "{{TOKEN}} {{TEST_CMD}}".into(),
        reference_files: vec!["/PRIVATE/document".into()],
        ..Default::default()
    };
    let id = m.id;
    store
        .save_all(&AppData {
            missions: vec![m],
            repos: vec![repo],
            ..Default::default()
        })
        .unwrap();
    let mut c = Client::connect(tmp.path(), &["--write"]);
    for (tool, args) in [
        ("task_get", json!({"task_id":id})),
        ("brief_get", json!({"task_id":id})),
        ("repo_get", json!({"repo_id":repo_id})),
        ("repo_export", json!({"repo_id":repo_id})),
    ] {
        let output = c.ok(tool, args).to_string();
        assert!(
            !output.contains("PRIVATE") && !output.contains(tmp.path().to_str().unwrap()),
            "{tool}"
        );
    }
    let dir = store.report_inbox_dir();
    fs::create_dir(&dir).unwrap();
    let item = dir.join("one.toml");
    let body = format!("task_id = \"{id}\"\nsummary = \"Ingest me\"");
    fs::write(&item, &body).unwrap();
    fs::write(dir.join("invalid.toml"), "PRIVATE").unwrap();
    assert_eq!(c.ok("inbox_status", json!({}))["new"], 1);
    assert!(item.exists());
    assert_eq!(c.change("inbox_ingest", json!({}))["added"], 1);
    assert!(!item.exists());
    fs::write(&item, &body).unwrap();
    assert_eq!(c.change("inbox_ingest", json!({}))["added"], 0);
    assert!(dir.join("invalid.toml").exists());
    let rev = c.rev();
    fs::write(store.repos_path(), "PRIVATE").unwrap();
    let error = c.call(
        "task_update",
        json!({"task_id":id,"fields":{"title":"lost"},"expected_revision":rev}),
    );
    assert_eq!(error["isError"], true);
    assert!(!error.to_string().contains("PRIVATE"));
    assert_eq!(fs::read_to_string(store.repos_path()).unwrap(), "PRIVATE");
}

#[test]
fn report_permission_and_replay_after_suggestion_review() {
    let tmp = tempfile::tempdir().unwrap();
    let mut editor = Client::connect(tmp.path(), &["--write"]);
    let mut reporter = Client::connect(tmp.path(), &["--reports"]);
    let id = editor.change(
        "task_create",
        json!({"fields":{"inline_repo":{"name":"Inline"}}}),
    )["task_id"]
        .clone();
    let rev = reporter.rev();
    reporter.denied(
        "task_update",
        json!({"expected_revision":rev,"task_id":id,"fields":{"title":"unauthorized"}}),
    );
    let payload = report(&id);
    reporter.ok("report_submit", payload.clone());
    let report_id = &payload["report_id"];
    let data = reporter.ok("report_get", json!({"task_id":id,"report_id":report_id}));
    assert_eq!(data["summary"], "Verified restart");
    let mut review = json!({"task_id":id,"report_id":report_id,"approve":false,"index":0,"confirm":false,"expected_revision":reporter.rev()});
    editor.denied("verification_review", review.clone());
    review["confirm"] = json!(true);
    editor.ok("verification_review", review);
    assert_eq!(
        reporter.ok("report_submit", payload.clone())["added"],
        false
    );
    let mut bad = payload.clone();
    bad["suggested_verifications"] = json!([]);
    reporter.denied("report_submit", bad);
    let wrong = editor.change("task_duplicate", json!({"task_id":id}));
    let mut other = payload.clone();
    other["task_id"] = wrong["task_id"].clone();
    reporter.denied("report_submit", other);
    let saved = reporter.ok("report_get", json!({"task_id":id,"report_id":report_id}));
    assert_eq!(saved["suggested_verifications"], json!([]));
}

#[test]
fn linked_checkout_and_profile_workflow() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("checkout");
    fs::create_dir_all(dir.join(".git/refs/heads")).unwrap();
    fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"fixture\"").unwrap();
    fs::write(dir.join("AGENTS.md"), "PRIVATE FILE BODY").unwrap();
    let store = StorageManager::with_root(tmp.path());
    let repo = RepoProfile {
        name: "Linked".into(),
        local_path: Some(dir),
        ..Default::default()
    };
    let r = repo.id;
    store
        .save_all(&AppData {
            repos: vec![repo],
            ..Default::default()
        })
        .unwrap();
    let mut c = Client::connect(tmp.path(), &["--write", "--local", "--allow-delete"]);
    let list = c.ok("repo_list", json!({}));
    assert_eq!(list[0]["repo_id"], json!(r));
    let detected = c.change("repo_detect", json!({"repo_id":r}));
    assert_eq!(detected["has_agents_md"], true);
    let w = c.ok("worktree_list", json!({"repo_id":r}));
    assert!(!w.to_string().contains(tmp.path().to_str().unwrap()));
    let first = &w["checkouts"][0];
    assert_eq!(first["branch"], "main");
    let p = c.change(
        "playbook_save",
        json!({"fields":{"name":"Custom","instructions":"Do the work"}}),
    )["playbook_id"]
        .clone();
    let id = c.change(
        "task_create",
        json!({"fields":{"repo_id":r,"playbook_id":p,"requirements":["Check"]}}),
    )["task_id"]
        .clone();
    assert_eq!(
        c.ok("playbook_get", json!({"playbook_id":p}))["name"],
        "Custom"
    );
    assert!(
        c.ok("playbook_export", json!({"playbook_id":p,"repo_id":r}))["skill"]
            .as_str()
            .unwrap()
            .contains("Do the work")
    );
    let rev = c.rev();
    c.denied(
        "repo_delete",
        json!({"repo_id":r,"confirm_delete":r,"expected_revision":rev}),
    );
    c.denied(
        "worktree_attach",
        json!({"task_id":id,"repo_id":r,"checkout_id":"../","expected_revision":rev}),
    );
    c.change(
        "worktree_attach",
        json!({"task_id":id,"repo_id":r,"checkout_id":first["checkout_id"]}),
    );
    let attached = c.ok("task_get", json!({"task_id":id}));
    assert_eq!(attached["has_checkout"], true);
    assert!(!attached.to_string().contains("PRIVATE FILE BODY"));
    c.change("worktree_detach", json!({"task_id":id}));
    let next = c.change("pass_create", json!({"task_id":id}));
    c.change("carried_remove",json!({"task_id":next["task_id"],"kind":"check","index":0,"confirm_delete":next["task_id"]}));
    let blank = c.change("task_create", json!({"fields":{"title":"Blank"}}));
    c.change(
        "task_move",
        json!({"task_id":blank["task_id"],"target_task_id":id,"insert_after":true}),
    );
    c.change(
        "task_delete",
        json!({"task_id":id,"whole_series":true,"confirm_delete":id}),
    );
    c.change("repo_delete", json!({"repo_id":r,"confirm_delete":r}));
    c.change(
        "playbook_delete",
        json!({"playbook_id":p,"confirm_delete":p}),
    );
    let settings = c.ok("settings_get", json!({}));
    c.change(
        "integration_set",
        json!({"target_id":settings["open_targets"][0]["target_id"],"enabled":false}),
    );
    c.change(
        "settings_update",
        json!({"theme":"Light","default_sprint_minutes":35}),
    );
    let saved = c.ok("settings_get", json!({}));
    assert_eq!(saved["theme"], "Light");
    assert_eq!(saved["open_targets"][0]["enabled"], false);
}
