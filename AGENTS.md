# AGENTS.md — ShipDeck

Guidelines for coding agents working in this repository.

## Watch Out for Breaking Changes (Persisted Data & Contracts)

ShipDeck stores real user data outside the repository in 6 versioned TOML files (`settings.toml`, `stats.toml`, `repos.toml`, `templates.toml`, `blueprints.toml`, `missions.toml`) managed by `src/storage/mod.rs` and `src/storage/toml_store.rs`. If a TOML file fails to deserialize, `load_toml_safe` backs it up to `<file>.bak.<timestamp>` and resets that store to seed defaults — so **schema breaks directly disrupt users' live data**.

Whenever a task touches persisted models, storage, or CLI flags, actively check for breaking changes and follow these rules:

### 1. TOML Schema & Model Evolution (`src/model/`)
Any change to serialized structs or enums (`AppSettings`, `DailyStats`, `RepoProfile`, `OrchestrationTemplate`, `SubagentStep`, `SubagentBlueprint`, `Mission`, `TemplateCustomization`, `AgentReport`, `ReportFinding`, `MissionStatus`, `AutonomyLevel`, `DispatchStyle`, `ThemeMode`, `StageKind`, `ModelHint`, `ReportVerdict`, `FindingSeverity`, etc.) must remain backwards-compatible with existing TOML files:
- **Adding fields:** Always ensure `#[serde(default)]` (at the struct or field level) provides a safe default when the field is absent from older TOML files.
- **Renaming fields or enum variants:** Never rename without keeping `#[serde(alias = "<old_name>")]` so existing files still parse.
- **Removing fields or enum variants / changing field types:** Treat this as a **breaking change**:
  1. Call it out explicitly to the user before making the change.
  2. Provide a backwards-compatible migration path (custom deserializer, legacy fallback, or bumping `CURRENT_SCHEMA_VERSION` with an explicit migration in `src/storage/toml_store.rs`).
  3. Add a backwards-compatibility deserialization test in `tests/core_tests.rs` using a raw legacy TOML fixture (matching existing test `legacy_settings_toml_with_removed_mcp_fields_loads_cleanly`).
- **Template variables:** Keep legacy `{{...}}` placeholders (e.g. `{{TEST_CMD}}`, `{{PR_REF}}`, `{{WORKTREE_PATH}}`) working cleanly in `src/compiler/` so older user templates do not emit raw placeholders.

### 2. Storage Safety Invariants (`src/storage/`, `src/app.rs`)
Do not regress these data-protection guarantees:
- **Dev vs. release isolation & legacy migration:** Debug builds (`cfg!(debug_assertions)`) resolve to `ShipDeck-dev`, release builds to `ShipDeck`, with override precedence `--data-dir` > `SHIPDECK_DATA_DIR` > `SQUADDECK_DATA_DIR` > platform default, and automatic non-destructive migration from legacy `SquadDeck` / `SquadDeck-dev` directories when the target store has no files yet.
- **Atomic writes & rolling backups:** All TOML and mission `.md` writes go through `write_toml_atomic` / `write_bytes_atomic`; `load_or_seed` snapshots existing stores once per day into `<data_dir>/backups/YYYY-MM-DD/` (retaining the newest `MAX_DAILY_BACKUPS` dated folders without deleting non-date folders).
- **Per-file dirty saves & locking:** `ShipDeckApp::persist_now` writes only stores that actually changed (`DirtyStores::diff`). Mutations to `missions.toml` / `stats.toml` coordinate via `StorageManager::with_missions_lock` (`<data_dir>/.missions.lock`), and the GUI merges external `AgentReport`s before saving `missions.toml`.

### 3. External Interfaces (CLI)
Flag any breaking changes to:
- CLI subcommands and flags (`shipdeck [--data-dir <PATH>]`, `SHIPDECK_DATA_DIR`, legacy `SQUADDECK_DATA_DIR` fallback) in `src/main.rs`.

## Verification & Repo Conventions
- CI (`.github/workflows/ci.yml`) enforces:
  - `cargo clippy --all-targets --locked -- -D warnings`
  - `cargo test --locked`
- Keep tests completely hermetic: always use `StorageManager::with_root(<temp_dir>)` — never call `StorageManager::new()` in tests.
- Keep `Cargo.toml` pure Rust where possible, and keep `Cargo.lock` in sync when dependencies change.
