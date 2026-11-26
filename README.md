# SquadDeck

**SquadDeck** is a 100% pure-Rust, ADHD-friendly native desktop app (`eframe`/`egui` 0.37) for orchestrating multi-repo PR review missions and multi-wave AI agent squads.

## Highlights

- **Zero-Friction PR Queue**: Capture PR URLs (`https://github.com/org/repo/pull/418`), `#418 Summary`, or `feat/branch-name` in one keystroke (`Cmd+N` / `Ctrl+N`).
- **Live 3-Mode Prompt Compiler**:
  - **One-Liner** (embeds the generated mission `.md` path for Claude Code / Codex / Cursor / Windsurf)
  - **Full Prompt** (self-contained dispatch for web/desktop chats)
  - **Mission `.md`** (deterministic `YYYY-MM-DD-<repo>-<slug>.md` saved atomically)
- **ADHD Focus Chips & PR Extra Checks**: 1-click toggles (`+ Write Tests`, `+ Security Scan`, `+ Edge Cases`, `+ Migration Safety`, etc.) plus rapid-fire PR-specific verification bullets injected straight into the Final Gate Verifier wave.
- **Interactive Squad & Blueprint Remixing**: Visual multi-wave pipeline (`PARALLEL`, `SEQUENTIAL`, `VERIFIER LOOP`), 1-click per-PR step muting, `Save as New Squad`, and 8 reusable `SubagentBlueprint`s.
- **Repo Profiles & `AGENTS.md` Export**: Store stack tags, optional plain-English Verification Guidance (agents auto-detect exact commands from the repo), sensitive paths, custom `{{VAR}}` substitutions, and live git branch/dirty probing.
- **Dopamine Momentum UX**: Daily PR goal progress bar, streak tracker, ADHD Focus Sprint countdown (`5m / 15m / 25m`), celebratory particle bursts, Dark & Light themes, and a Raycast-style Command Palette (`Cmd+K` / `Ctrl+K`).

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
| Copy One-Liner & Write `.md` | `Cmd+Enter` | `Ctrl+Enter` |
| Copy Full Prompt | `Shift+Cmd+Enter` | `Shift+Ctrl+Enter` |
| Mark PR Done / Reopen | `Cmd+D` | `Ctrl+D` |
| Focus Quick Add PR | `Cmd+N` | `Ctrl+N` |
| Switch Tabs (`Missions`..`Blueprints`) | `Cmd+1`..`Cmd+4` | `Ctrl+1`..`Ctrl+4` |

## Persistence & Output Paths

All state is stored atomically in versioned TOML files (`settings.toml`, `stats.toml`, `repos.toml`, `templates.toml`, `blueprints.toml`, `missions.toml`) under the platform data directory (`directories::ProjectDirs::from("dev", "o101k", "SquadDeck")`):
- **macOS**: `~/Library/Application Support/dev.o101k.SquadDeck/`
- **Linux**: `~/.local/share/squaddeck/`
- **Compiled Mission Briefs**: `<data_dir>/missions/YYYY-MM-DD-<repo-slug>-<pr-or-title-slug>.md` (overridable in settings)

## Testing & Verification

```bash
cargo check --all-targets
cargo clippy --all-targets -- -D warnings
cargo test
```

To render headless `1360x860` visual screenshots of all views into `/tmp/squaddeck_shots/`:
```bash
cargo test --test visual_audit -- --ignored
```