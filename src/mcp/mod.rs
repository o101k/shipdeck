//! SquadDeck MCP (Model Context Protocol) server.
//!
//! Exposes missions, repo context and a two-way reporting channel to CLI/IDE agents
//! (Claude Code, Cursor, Codex, Windsurf, ...).
//!
//! - [`http`]: Streamable HTTP transport on `127.0.0.1:<port>/mcp`. This is what the long-lived
//!   background daemon runs (`squaddeck mcp serve`), so it keeps working when the app is closed.
//! - [`stdio`]: stdio transport (`squaddeck mcp stdio`) for clients that prefer spawning a process.
//! - [`daemon`]: start / stop / restart / probe helpers used by the desktop app and the CLI.
//! - [`protocol`] + [`tools`]: transport-agnostic JSON-RPC handling and tool implementations.

pub mod daemon;
pub mod http;
pub mod log;
pub mod monitor;
pub mod protocol;
pub mod stdio;
pub mod tools;

/// Default localhost port for the background MCP server.
pub const DEFAULT_PORT: u16 = 7457;

/// Server name advertised to MCP clients (and used in setup snippets).
pub const SERVER_NAME: &str = "squaddeck";

/// Crate version, reported by `/health` and `initialize`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// URL of the Streamable HTTP endpoint for `port`.
pub fn endpoint_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/mcp")
}
