# ShipDeck

**ShipDeck** is a 100% pure-Rust, calm, native desktop developer workbench (`eframe`/`egui` 0.37) built to help you ship engineering work, run AI agent squads, and clear local dev bottlenecks fast.

## Built-in Apps

From the **Apps** launcher (and top bar switcher), ShipDeck hosts:

- **SquadDeck** — A guided 3-step (plus inline Fast Mode) AI agent squad & mission prompt compiler for building features, fixing bugs, refactoring, investigating issues, and reviewing PRs. It writes tailored `.md` playbooks and copies ready-to-paste prompts without wasting time re-typing branch names, repo conventions, or paths your coding agent already discovers from the workspace.
- **PortsConfig** — Inspect and terminate local processes listening on any TCP port with one click or common port chips.

## How SquadDeck Works — 3 Simple Steps

Open **SquadDeck** inside ShipDeck (it starts cleanly with zero boilerplate sample repos, templates, or missions) and follow the calm 2-pane guided workflow (or pick **Fast Mode** for an inline, self-contained mission):

1. **Step 1 — Pick Repo**: Click one of your saved repositories to jump straight to planning, click `+ Add Repo` with just a name and optional plain-English verification notes, or use **Manage Repos** to configure full repository defaults.
2. **Step 2 — Squad & Plan**: Pick a **Reusable Template** (or click `+ New Reusable Template` to build one in **Templates**), create a **Mission-Only Squad** (`+ Custom Squad for This Mission` / `+ New Mission Squad`), customize or fork agents for the current mission (`Save as Template` promotes a mission squad anytime), tap focus chips (`+ Write Tests`, `+ Security Scan`, `+ Edge Cases`, etc.), and add requirements or checks. Your agent auto-detects the active branch, repo context, and any changes directly from the workspace.
3. **Step 3 — Copy & Send**: Choose how much freedom the agent gets (`Autonomous`, `Guided`, `Strict`), preview the prompt (`Short`, `Full`, or `.md File`), and click **Copy Prompt** to save the `.md` playbook and copy the prompt to your clipboard.

Use the bottom of the left sidebar (or header/empty-state links) anytime to open **Repos** (repo settings, plain-English verification guidance, `AGENTS.md` export) or **Templates** (reorder waves, edit directives and agent instructions, add custom agents).

## Highlights

- **Calm 2-Pane Layout**: Minimal 48px top bar (Daily Momentum pill, Focus Sprint timer, Dark/Light toggle), clean 250px mission list sidebar (`Active` / `Done` / `All`), and a centered single-focus canvas (`max_width = 760px`).
- **Smart Prompt Compiler**:
  - **Short (Recommended)**: Writes a deterministic `YYYY-MM-DD-<repo>-<slug>.md` playbook and copies a crisp 1-liner pointing your CLI agent (Claude Code, Codex, Cursor, Windsurf) to it.
  - **Full**: Self-contained prompt for web/desktop chats with zero local file dependencies.
  - **.md File**: Inspect the complete compiled markdown playbook directly.
- **Plain-English Repo Setup**: No mandatory shell-command forms — write what to verify in plain English (or leave blank so your agent auto-detects tests, lint, and typechecks).
- **Keyboard-First Power Tools**: Press `Cmd+K` / `Ctrl+K` anytime to open the fuzzy Command Palette and jump to any mission, repo, template, or action.

## Quickstart

### Run Directly (macOS / Linux / Windows)
```bash
cargo run --release
```

To clear all local ShipDeck dev data (`ShipDeck-dev`) and start completely fresh while developing:
```bash
cargo run -- --fresh
```

### Build a Native macOS `.app` Bundle
```bash
./scripts/bundle-macos.sh
open dist/ShipDeck.app
```
On macOS, `bundle-macos.sh` builds the release binary, exports a 512×512 vector-rasterized icon via `--export-icon`, converts it to `AppIcon.icns` using `sips` + `iconutil`, writes `Info.plist`, and ad-hoc signs `dist/ShipDeck.app`.

## Keyboard Shortcuts

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Command Palette | `Cmd+K` | `Ctrl+K` |
| New Mission (Step 1) | `Cmd+N` | `Ctrl+N` |
| Copy Prompt & Write `.md` | `Cmd+Enter` | `Ctrl+Enter` |
| Copy Full Prompt | `Shift+Cmd+Enter` | `Shift+Ctrl+Enter` |
| Mark Mission Done / Reopen | `Cmd+D` | `Ctrl+D` |

## Persistence & Output Paths

All state is stored atomically in versioned TOML files (`settings.toml`, `stats.toml`, `repos.toml`, `templates.toml`, `blueprints.toml`, `missions.toml`) under the platform data directory (`directories::ProjectDirs::from("dev", "o101k", ...)`). Debug (`cargo run`) and release (`cargo run --release` / `ShipDeck.app`) builds use separate directories so development never overwrites your release data:
- **macOS**: `~/Library/Application Support/dev.o101k.ShipDeck/` (debug: `.../dev.o101k.ShipDeck-dev/`)
- **Linux**: `~/.local/share/shipdeck/` (debug: `~/.local/share/shipdeck-dev/`)
- **Windows**: `%LOCALAPPDATA%\o101k\ShipDeck\data\` (debug: `...\ShipDeck-dev\data\`)
- **Custom Data Directory**: Pass `--data-dir <PATH>` / `-d <PATH>` or set `SHIPDECK_DATA_DIR` (CLI takes precedence; `SQUADDECK_DATA_DIR` is supported as a legacy fallback when `SHIPDECK_DATA_DIR` is unset).
- **Legacy Data Migration**: On first launch without existing ShipDeck stores, ShipDeck non-destructively copies existing stores, `missions/`, and `backups/` from the legacy `SquadDeck` / `SquadDeck-dev` data directory if present.
- **Compiled Mission Briefs**: `<data_dir>/missions/YYYY-MM-DD-<repo-slug>-<task-or-title-slug>.md`
- **Automatic Daily Backups**: `<data_dir>/backups/YYYY-MM-DD/` (snapshots existing TOML stores once per day on load, retaining the latest 10 dated backups).
- **Concurrency Safety**: Only modified TOML files are rewritten on save, and `missions.toml` / `stats.toml` updates coordinate via `<data_dir>/.missions.lock` while merging external mission reports before saving.

## Testing & Verification

```bash
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test
```

To render headless `1360x860` visual screenshots of all wizard steps and manager views into `/tmp/shipdeck_v2_shots/`:
```bash
cargo test --test visual_audit render_all_views_screenshots -- --ignored
```