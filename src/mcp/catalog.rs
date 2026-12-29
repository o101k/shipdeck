use super::{Access, attachments, profiles, reports, tasks};
use crate::model::{Mission, Playbook, RepoProfile};
use crate::storage::{AppData, DirtyStores, StorageManager, transaction::Inbox};
use aws_lc_rs::digest::{SHA256, digest};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) type Result<T = Value> = std::result::Result<T, &'static str>;
pub(super) struct Context<'a> {
    pub store: &'a StorageManager,
    pub data: &'a mut AppData,
    pub access: Access,
    pub inbox: Inbox,
}

impl Context<'_> {
    pub fn index(&self, id: Uuid) -> Result<usize> {
        let mut matches = self
            .data
            .missions
            .iter()
            .enumerate()
            .filter(|(_, m)| m.id == id);
        let (idx, _) = matches.next().ok_or("Unknown task_id. Use task_list.")?;
        if matches.next().is_some() {
            return Err("Ambiguous task_id");
        }
        Ok(idx)
    }
    pub fn task(&self, id: Uuid) -> Result<&Mission> {
        Ok(&self.data.missions[self.index(id)?])
    }
    pub fn repo(&self, id: Uuid) -> Result<&RepoProfile> {
        self.data
            .repos
            .iter()
            .find(|r| r.id == id)
            .ok_or("Unknown repo_id")
    }
    pub fn playbook(&self, id: Uuid) -> Result<&Playbook> {
        self.data
            .playbooks
            .iter()
            .find(|p| p.id == id)
            .ok_or("Unknown playbook_id")
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Read,
    Write,
    Submit,
    Delete,
    LocalRead,
    LocalWrite,
}
use Mode::*;
impl Mode {
    fn read(self) -> bool {
        matches!(self, Read | LocalRead)
    }
    fn enabled(self, a: Access) -> bool {
        (self.read() || a.write || (self == Submit && a.reports))
            && (self != Delete || a.delete)
            && (!matches!(self, LocalRead | LocalWrite) || a.local)
    }
    fn checked(self) -> bool {
        !self.read() && self != Submit
    }
}

type Handler = dyn Fn(&mut Context, Value) -> Result;
struct Tool {
    schema: Value,
    mode: Mode,
    call: Box<Handler>,
}

#[derive(Default)]
pub(super) struct Catalog(Vec<Tool>);

#[derive(serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Empty {}

pub(super) fn fingerprint(v: &impl Serialize) -> String {
    let bytes = serde_json::to_vec(v).expect("serializable ShipDeck model");
    digest(&SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Catalog {
    pub fn new() -> Self {
        let mut tools = Self::default();
        tools.add(
            "overview",
            Read,
            "Start here. Get permissions, counts, focus IDs and the revision for updates.",
            |c, _: Empty| {
                Ok(json!({
                    "permissions":{
                        "write":c.access.write,"reports":c.access.write || c.access.reports,
                        "delete":c.access.delete,"local":c.access.local
                    },
                    "tasks":c.data.missions.len(),"repositories":c.data.repos.len(),
                    "playbooks":c.data.playbooks.len(),
                    "unread_tasks":c.data.missions.iter().filter(|m|m.has_unread_reports).count(),
                    "focus":crate::presets::focus_chips_catalog()
                }))
            },
        );
        tasks::register(&mut tools);
        profiles::register(&mut tools);
        reports::register(&mut tools);
        attachments::register(&mut tools);
        tools
    }

    pub fn add<T: DeserializeOwned + JsonSchema + 'static>(
        &mut self,
        name: &'static str,
        mode: Mode,
        description: &str,
        call: fn(&mut Context, T) -> Result,
    ) {
        let generator = SchemaSettings::draft2020_12()
            .with(|s| s.inline_subschemas = true)
            .into_generator();
        let mut input = json!(generator.into_root_schema_for::<T>());
        if mode.checked() {
            input["properties"]["expected_revision"] = json!({"type":"string","description":"Workspace revision returned by the last read. On conflict refresh and reapply."});
            if input["required"].is_null() {
                input["required"] = json!([]);
            }
            input["required"]
                .as_array_mut()
                .unwrap()
                .push(json!("expected_revision"));
        }
        let schema = json!({"name":name,"description":description,"inputSchema":input,
            "outputSchema":{"type":"object","required":["revision","data"],"properties":{"revision":{"type":"string"},"data":{}}},
            "annotations":{"readOnlyHint":mode.read(),"destructiveHint":!mode.read() && mode!=Submit,
                "idempotentHint":mode.read()||mode==Submit,"openWorldHint":false}});
        self.0.push(Tool {
            schema,
            mode,
            call: Box::new(move |ctx, v| {
                let args = serde_json::from_value(v).map_err(|_| {
                    "Invalid arguments. Check tools/list for types, required keys and full UUIDs."
                })?;
                call(ctx, args)
            }),
        });
    }

    pub fn list(&self, a: Access) -> Value {
        json!({"tools":self.0.iter().filter(|t|t.mode.enabled(a)).map(|t|&t.schema).collect::<Vec<_>>()})
    }
    pub fn invoke(
        &self,
        store: &StorageManager,
        access: Access,
        name: &str,
        mut args: Value,
    ) -> Result {
        let tool = self
            .0
            .iter()
            .find(|t| t.schema["name"] == name)
            .ok_or("Unknown tool")?;
        if !tool.mode.enabled(access) {
            return Err("Permission denied by ShipDeck startup options");
        }
        if !args.is_object() {
            return Err("Arguments must be an object");
        }
        // Tool errors are safe static messages. Filesystem/TOML errors may contain
        // local paths, credentials or input fragments and never leave the process.
        store
            .with_missions_lock(|| {
                let original = store.snapshot()?;
                let rev = fingerprint(&original);
                if tool.mode.checked()
                    && args.as_object_mut().unwrap().remove("expected_revision") != Some(json!(rev))
                {
                    return Ok(Err(
                        "Revision conflict. Read the current state and reapply your change.",
                    ));
                }
                let mut data = original.clone();
                let mut ctx = Context {
                    store,
                    access,
                    data: &mut data,
                    inbox: Inbox::default(),
                };
                let result = match (tool.call)(&mut ctx, args) {
                    Ok(v) => v,
                    Err(e) => return Ok(Err(e)),
                };
                let inbox = ctx.inbox;
                let dirty = DirtyStores::diff(&data, &original);
                if dirty.any() {
                    // Every tool commits to at most one atomic TOML store.
                    if tool.mode.read()
                        || [dirty.settings, dirty.missions, dirty.repos, dirty.playbooks]
                            .into_iter()
                            .filter(|v| *v)
                            .count()
                            != 1
                    {
                        return Ok(Err("Invalid transaction"));
                    }
                    store.create_daily_backup_if_needed(jiff::ZonedDateTime::now().date())?;
                    store.save_dirty(&data, dirty)?;
                }
                inbox.acknowledge();
                Ok(Ok(
                    json!({"revision":if dirty.any(){fingerprint(&data)}else{rev},"data":result}),
                ))
            })
            .map_err(
                |_| "Workspace locked, unavailable or invalid. Retry or check ShipDeck locally.",
            )?
    }
}
