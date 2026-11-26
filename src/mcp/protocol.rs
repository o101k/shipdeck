//! Transport-agnostic MCP JSON-RPC 2.0 handling.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde_json::{Value, json};

use super::log::ServerLog;
use super::tools::{ToolContext, call_tool, tool_definitions};
use super::{SERVER_NAME, VERSION};
use crate::storage::StorageManager;

/// Protocol revisions we can speak, newest first.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] =
    &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "SquadDeck stores PR review missions prepared by the user. \
Typical flow: get_mission(mission_id) -> do the review following the playbook -> \
submit_report(mission_id, summary, verdict, findings, mark_done=true). \
Use list_missions if you don't know the mission id.";

pub struct McpServer {
    pub tools: ToolContext,
    pub log: Arc<ServerLog>,
    pub requests_served: AtomicU64,
}

impl McpServer {
    pub fn new(storage: StorageManager, log: Arc<ServerLog>) -> Self {
        Self {
            tools: ToolContext::new(storage),
            log,
            requests_served: AtomicU64::new(0),
        }
    }

    /// Handles a raw body. Returns `None` if nothing must be sent back (only notifications/responses).
    pub fn handle_text(&self, body: &str) -> Option<Value> {
        match serde_json::from_str::<Value>(body) {
            Ok(v) => self.handle_value(&v),
            Err(e) => {
                self.log.warn(format!("Parse error: {e}"));
                Some(error_response(Value::Null, -32700, &format!("Parse error: {e}")))
            }
        }
    }

    /// Handles a single message or a batch array.
    pub fn handle_value(&self, msg: &Value) -> Option<Value> {
        if let Some(batch) = msg.as_array() {
            if batch.is_empty() {
                return Some(error_response(Value::Null, -32600, "Empty batch"));
            }
            let responses: Vec<Value> = batch.iter().filter_map(|m| self.handle_single(m)).collect();
            return if responses.is_empty() {
                None
            } else {
                Some(Value::Array(responses))
            };
        }
        self.handle_single(msg)
    }

    fn handle_single(&self, msg: &Value) -> Option<Value> {
        let Some(obj) = msg.as_object() else {
            return Some(error_response(Value::Null, -32600, "Invalid Request"));
        };
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            // A response from the client (we never send requests) — nothing to do.
            if id.is_some() && (obj.contains_key("result") || obj.contains_key("error")) {
                return None;
            }
            return Some(error_response(id.unwrap_or(Value::Null), -32600, "Invalid Request"));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        let Some(id) = id else {
            // Notification.
            if method != "notifications/initialized" && !method.starts_with("notifications/") {
                self.log.info(format!("notification {method}"));
            }
            return None;
        };

        self.requests_served.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let result = self.dispatch(method, &params);
        let elapsed = started.elapsed().as_millis();
        Some(match result {
            Ok(value) => json!({ "jsonrpc": "2.0", "id": id, "result": value }),
            Err((code, message)) => {
                self.log
                    .warn(format!("{method} failed ({code}): {message} [{elapsed} ms]"));
                error_response(id, code, &message)
            }
        })
    }

    fn dispatch(&self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(SUPPORTED_PROTOCOL_VERSIONS[0]);
                let version = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
                    requested
                } else {
                    SUPPORTED_PROTOCOL_VERSIONS[0]
                };
                let client = params
                    .get("clientInfo")
                    .map(|c| {
                        format!(
                            "{} {}",
                            c.get("name").and_then(Value::as_str).unwrap_or("unknown"),
                            c.get("version").and_then(Value::as_str).unwrap_or("")
                        )
                    })
                    .unwrap_or_else(|| "unknown client".to_string());
                self.log.info(format!(
                    "Client connected: {} (protocol {version})",
                    client.trim()
                ));
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": SERVER_NAME, "title": "SquadDeck", "version": VERSION },
                    "instructions": INSTRUCTIONS
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "resources/list" => Ok(json!({ "resources": [] })),
            "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            "logging/setLevel" => Ok(json!({})),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or((-32602, "Missing tool name".to_string()))?;
                let empty = json!({});
                let args = params.get("arguments").unwrap_or(&empty);
                let started = Instant::now();
                let outcome = call_tool(&self.tools, name, args);
                let ms = started.elapsed().as_millis();
                let hint = args
                    .get("mission_id")
                    .and_then(Value::as_str)
                    .map(|m| format!(" mission={}", m.chars().take(8).collect::<String>()))
                    .unwrap_or_default();
                match outcome {
                    Ok(text) => {
                        self.log.info(format!("tool {name}{hint} -> ok [{ms} ms]"));
                        Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": false }))
                    }
                    Err(err) => {
                        self.log
                            .warn(format!("tool {name}{hint} -> error: {err} [{ms} ms]"));
                        Ok(json!({ "content": [{ "type": "text", "text": err }], "isError": true }))
                    }
                }
            }
            other => Err((-32601, format!("Method not found: {other}"))),
        }
    }
}

pub fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
