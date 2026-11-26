# SquadDeck

**SquadDeck** is a 100% pure-Rust, calm, step-by-step native desktop app (`eframe`/`egui` 0.37) that helps you set up and copy tailored AI agent prompts for Pull Request reviews in under 30 seconds.

## How It Works — 4 Simple Steps

Open SquadDeck and follow the calm 2-pane guided workflow:

1. **Step 1 — Pick Repo**: Choose one of your repositories (or click `+ Add a New Repo` to add one in 10 seconds with optional local folder & plain-English verification notes).
2. **Step 2 — PR & Branch**: Paste a GitHub/GitLab PR URL or `#number` (with 1-click `Auto-fill from URL`), pick an auto-discovered git worktree (or enter/detect your branch & worktree folder), and add a short title.
3. **Step 3 — What to Check**: Pick a review template, optionally mute individual subagents for this PR, tap extra focus areas (`+ Security Scan`, `+ Write Tests`, `+ Edge Cases`, etc.), and jot down PR-specific checks.
4. **Step 4 — Copy & Send**: Choose how much freedom the agent gets (`Autonomous`, `Guided`, `Strict`), preview the prompt (`Short Copy-Paste`, `Via MCP`, `Full Prompt`, or `Full .md File`), and click **Copy Prompt for My Agent** to save the `.md` playbook and copy the prompt to your clipboard.

Use the bottom of the left sidebar anytime to open **My Repos** (repo settings, plain-English verification guidance, `AGENTS.md` export), **My Templates** (reorder waves, edit agent instructions, add preset or custom agents), or **MCP Server** (background daemon controls, client setup snippets, and live server logs).

## Highlights

- **Calm 2-Pane Layout**: Minimal 48px top bar (Daily Momentum pill, Focus Sprint timer, Dark/Light toggle), clean 250px PR list sidebar (`Active` / `Done` / `All`), and a centered single-focus canvas (`max_width = 760px`).
- **Smart Prompt Compiler**:
  - **Short Copy-Paste (Recommended)**: Writes a deterministic `YYYY-MM-DD-<repo>-<slug>.md` playbook and copies a crisp 1-liner pointing your CLI agent (Claude Code, Codex, Cursor, Windsurf) to it.
  - **Via MCP**: Copies a compact instruction telling your MCP-connected agent to pull the mission via `get_mission` and push findings back via `submit_report`.
  - **Full Prompt**: Self-contained prompt for web/desktop chats with zero local file dependencies.
  - **Full .md File**: Inspect the complete compiled markdown playbook directly.
- **Plain-English Repo Setup**: No mandatory shell-command forms — write what to verify in plain English (or leave blank so your agent auto-detects tests, lint, and typechecks).
- **Keyboard-First Power Tools**: Press `Cmd+K` / `Ctrl+K` anytime to open the fuzzy Command Palette and jump to any PR, repo, template, or action.

## Background MCP Server

SquadDeck ships a built-in **Model Context Protocol (MCP)** server that runs as a lightweight detached background daemon on `http://127.0.0.1:7457/mcp` (so agents stay connected even when the desktop window is closed).

- **Tools Exposed**: `list_missions`, `get_mission`, `get_repo_context`, `submit_report`, and `set_mission_status`. Reports submitted by agents appear automatically in the **Agent Reports** card on Step 4.
- **In-App Controls & Live Logs**: Open **MCP Server** in the left sidebar (with live status dot) to Start / Stop / Restart the daemon, change the port, toggle auto-start, copy setup snippets, and tail/filter/clear live server logs.
- **Client Setup**:
  - **Claude Code**: `claude mcp add --transport http squaddeck http://127.0.0.1:7457/mcp`
  - **Cursor / Windsurf / JSON**: `{ "mcpServers": { "squaddeck": { "url": "http://127.0.0.1:7457/mcp" } } }`
  - **stdio fallback**: `squaddeck mcp stdio`
- **CLI Subcommands**:
  - `squaddeck mcp start | stop | restart | status [--port <PORT>] [--data-dir <PATH>]`
  - `squaddeck mcp serve [--port <PORT>] [--data-dir <PATH>]` (foreground HTTP server)
  - `squaddeck mcp stdio [--data-dir <PATH>]` (stdio transport)

## Quickstart

### Run Directly (macOS / Linux / Windows)
```bash
cargo run --release
```

### Build a Native macOS `.app` Bundle
```bash
./scripts/bundle-macos.sh
open dist/SquadDeck.app
```
On macOS, `bundle-macos.sh` builds the release binary, exports a 512×512 vector-rasterized icon via `--export-icon`, converts it to `AppIcon.icns` using `sips` + `iconutil`, writes `Info.plist`, and ad-hoc signs `dist/SquadDeck.app`.

## Keyboard Shortcuts

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Command Palette | `Cmd+K` | `Ctrl+K` |
| New PR Review (Step 1) | `Cmd+N` | `Ctrl+N` |
| Copy Prompt & Write `.md` | `Cmd+Enter` | `Ctrl+Enter` |
| Copy Full Prompt | `Shift+Cmd+Enter` | `Shift+Ctrl+Enter` |
| Mark PR Done / Reopen | `Cmd+D` | `Ctrl+D` |

## Persistence & Output Paths

All state is stored atomically in versioned TOML files (`settings.toml`, `stats.toml`, `repos.toml`, `templates.toml`, `blueprints.toml`, `missions.toml`) under the platform data directory (`directories::ProjectDirs::from("dev", "o101k", "SquadDeck")`):
- **macOS**: `~/Library/Application Support/dev.o101k.SquadDeck/`
- **Linux**: `~/.local/share/squaddeck/`
- **Compiled Mission Briefs**: `<data_dir>/missions/YYYY-MM-DD-<repo-slug>-<pr-or-title-slug>.md`

## Testing & Verification

```bash
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test
```

To render headless `1360x860` visual screenshots of all wizard steps and manager views into `/tmp/squaddeck_v2_shots/`:
```bash
cargo test --test visual_audit render_all_views_screenshots -- --ignored
```