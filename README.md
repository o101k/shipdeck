# ShipDeck

**ShipDeck** is a pure-Rust (`eframe` / `egui` 0.37) desktop developer workbench for writing clear mission briefs, tracking multi-pass engineering work, and unblocking local development.

## Built-in Apps

- **Missions** — A guided three-step workbench for repository context, requirements, focus areas, reusable playbooks, prompt preview, and multi-pass tracking.
- **PortsConfig** — Inspect and terminate local processes listening on TCP ports.

## Mission Workflow

1. **Repo** — Select a saved repository, attach a local workspace or worktree, or use Fast Mode to enter repo context inline.
2. **Plan** — Start with requirements and checks, then add carried checks, focus areas, an optional playbook, scope boundaries, starting files, and execution preferences.
3. **Prompt** — Review the concise one-liner, complete prompt, or generated Markdown brief. Copy the prompt, save the brief, and optionally include ShipDeck report-back instructions.

**Playbooks** are opt-in reusable methodologies and checklists, not agent roles or execution plans. The four starter playbooks are Feature Build, Root-Cause Bugfix, Adversarial PR Review, and Safe Refactor. A playbook can default missions to one independent fresh-context review pass; that preference can be changed per mission.

Use the sidebar to switch between **Repos** and **Playbooks**. Repository exports always produce lean, evergreen `AGENTS.md` or Cursor rule files; task-specific playbooks can be exported as Claude Skills.

## Highlights

- **High-signal mission compiler** — Prioritizes task context, requirements, focus, repository guidance, and verification. It avoids role routing, model policy, waves, and orchestration filler.
- **Multi-pass tracking** — Carry requirements and notes forward, mark fixes for explicit verification, and keep related passes grouped.
- **Structured agent reports** — Record findings in ShipDeck, drop a TOML file into `report-inbox`, or submit them with `shipdeck report --mission <id> ...`.
- **Keyboard-first navigation** — Open the fuzzy Command Palette with `Cmd+K` / `Ctrl+K`.
- **Storage safety** — Atomic TOML writes, daily backups, dirty-store saves, a mission lock, and report-inbox ingestion.

## Quickstart

### Run directly

```bash
cargo run --release
```

To clear local development data and start fresh:

```bash
cargo run -- --fresh
```

### Build & install a native macOS app bundle

```bash
./scripts/bundle-macos.sh --install
open /Applications/ShipDeck.app
```

When you rebuild later with `./scripts/bundle-macos.sh`, a running ShipDeck app detects the new build/version and shows an **Update** button in the top bar (and Command Palette) to replace `/Applications/ShipDeck.app` and restart.

## Keyboard Shortcuts

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Command Palette | `Cmd+K` | `Ctrl+K` |
| New Mission | `Cmd+N` | `Ctrl+N` |
| Copy Prompt & Write Markdown | `Cmd+Enter` | `Ctrl+Enter` |
| Copy Full Prompt | `Shift+Cmd+Enter` | `Shift+Ctrl+Enter` |
| Mark Mission Done / Reopen | `Cmd+D` | `Ctrl+D` |

## Persistence

ShipDeck stores state in four versioned TOML files: `settings.toml`, `repos.toml`, `playbooks.toml`, and `missions.toml`. Debug and release builds use separate application data directories.

- **Custom data directory:** `--data-dir <PATH>` / `-d <PATH>`, then `SHIPDECK_DATA_DIR`, then the legacy `SQUADDECK_DATA_DIR`, then the platform default.
- **Legacy directory migration:** Existing `SquadDeck` / `SquadDeck-dev` data directories are copied non-destructively when the new target has no store files.
- **Mission briefs:** `<data_dir>/missions/YYYY-MM-DD-<repo-slug>-<task-slug>.md`
- **Daily backups:** `<data_dir>/backups/YYYY-MM-DD/`, retaining the newest 10 dated snapshots.
- **Concurrency:** Only changed stores are written. Mission index updates use `<data_dir>/.missions.lock` and merge external reports before saving.
- **Old files:** `templates.toml`, `blueprints.toml`, and `stats.toml` are no longer loaded and are removed by `--fresh`.

## Releases

ShipDeck uses pre-1.0 semantic versioning (`0.x.y`) until `1.0.0`. Prebuilt macOS (`arm64` `.app` zip), Linux (`x86_64` tarball), and `SHA256SUMS.txt` assets are published on [GitHub Releases](https://github.com/o101k/shipdeck/releases).

To cut and announce a new release from `master`:

```bash
# Tag the current version (e.g. initial v0.1.0), or bump patch/minor:
./scripts/release.sh 0.1.0 --push
./scripts/release.sh patch --push   # 0.1.0 -> 0.1.1
./scripts/release.sh minor --push   # 0.1.1 -> 0.2.0
```

Pushing a `v*` tag triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which verifies that the tag matches `Cargo.toml`, runs clippy and tests, builds `--profile dist` release archives for macOS and Linux, and creates the GitHub Release with auto-generated release notes (pre-release tags like `v0.2.0-rc.1` are marked as prereleases automatically).

## Verification

CI runs:

```bash
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```
