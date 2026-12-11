# AGENTS.md — ShipDeck

Guidelines for coding agents working in this repository.

## Architecture

ShipDeck is a pure-Rust `eframe` / `egui` desktop workbench. Its primary work area is the **Missions** workbench, which compiles concise, requirements-first prompts and tracks follow-up passes.

Reusable task guidance is stored as **Playbooks**. A playbook has plain-English instructions, a checklist, an optional expected summary format, and a `fresh_review` default. Do not reintroduce role/persona routing, subagent squads, execution waves, model hints, autonomy levels, or dispatch-style knobs.

## Persisted Data

The four active TOML stores are:

- `settings.toml`
- `repos.toml`
- `playbooks.toml`
- `missions.toml`

Models and storage live under `src/model/` and `src/storage/`. The current envelope schema version is 2. Old `templates.toml` and `blueprints.toml` files are not active stores; `clear_all_data` removes them along with `stats.toml`.

### Storage safety invariants

- Debug and release builds resolve to `ShipDeck-dev` and `ShipDeck`, respectively.
- Data directory precedence is `--data-dir` > `SHIPDECK_DATA_DIR` > `SQUADDECK_DATA_DIR` > platform default.
- Existing legacy `SquadDeck` directories are migrated non-destructively when the new target contains no stores.
- TOML and mission Markdown writes use the atomic storage helpers.
- Existing stores are snapshotted once per day under `backups/YYYY-MM-DD/`; keep the newest dated folders without deleting non-date folders.
- `persist_now` writes only stores changed by `DirtyStores::diff`.
- `missions.toml` mutations use `.missions.lock`, merge external `AgentReport`s, and ingest valid report-inbox files.

## Prompt Compiler

Keep generated prompts focused on task context, requirements, scope, repository conventions, and verification. `AGENTS.md` and Cursor rule exports are evergreen repo profiles only; Claude Skill exports are playbook-specific. Preserve supported `{{...}}` repository and mission substitutions.

## Verification and Conventions

CI enforces:

- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo test --locked`

Tests must be hermetic and use `StorageManager::with_root(<temp_dir>)`; never call `StorageManager::new()` in tests. Keep `Cargo.lock` synchronized with dependency changes.
