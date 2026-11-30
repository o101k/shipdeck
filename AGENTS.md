# AGENTS.md — SquadDeck

Guidelines for coding agents working in this repository.

## Watch Out for Breaking Changes (Persisted Data & Contracts)

SquadDeck stores real user data outside the repository in 6 versioned TOML files (`settings.toml`, `stats.toml`, `repos.toml`, `templates.toml`, `blueprints.toml`, `missions.toml`) managed by `src/storage/mod.rs` and `src/storage/toml_store.rs`. If a TOML file fails to deserialize, `load_toml_safe` backs it up to `<file>.bak.<timestamp>` and resets that store to seed defaults — so **schema breaks directly disrupt users' live data**.

Whenever a task touches persisted models, storage, MCP tools, or CLI flags, actively check for breaking changes and follow these rules:

### 1. TOML Schema & Model Evolution (`src/model/`)
Any change to serialized structs or enums (`AppSettings`, `DailyStats`, `RepoProfile`, `OrchestrationTemplate`, `SubagentStep`, `SubagentBlueprint`, `Mission`, `TemplateCustomization`, `AgentReport`, `ReportFinding`, `MissionStatus`, `AutonomyLevel`, `DispatchStyle`, `ThemeMode`, `StageKind`, `ModelHint`, `ReportVerdict`, `FindingSeverity`, etc.) must remain backwards-compatible with existing TOML files:
- **Adding fields:** Always ensure `#[serde(default)]` (at the struct or field level) provides a safe default when the field is absent from older TOML files.
- **Renaming fields or enum variants:** Never rename without keeping `#[serde(alias = "<old_name>")]` so existing files still parse.
- **Removing fields or enum variants / changing field types:** Treat this as a **breaking change**:
  1. Call it out explicitly to the user before making the change.
  2. Provide a backwards-compatible migration path (custom deserializer, legacy fallback, or bumping `CURRENT_SCHEMA_VERSION` with an explicit migration in `src/storage/toml_store.rs`).
  3. Add a backwards-compatibility deserialization test in `tests/core_tests.rs` using a raw legacy TOML fixture (matching existing tests like `autonomy_levels_compile_modes_and_toml_backwards_compat` and `verification_guidance_auto_detect_and_legacy_commands_compat`).
- **Template variables:** Keep legacy `{{...}}` placeholders (e.g. `{{TEST_CMD}}`, `{{PR_REF}}`, `{{WORKTREE_PATH}}`) working cleanly in `src/compiler/` so older user templates do not emit raw placeholders.

### 2. Storage Safety Invariants (`src/storage/`, `src/app.rs`, `src/mcp/tools.rs`)
Do not regress these data-protection guarantees:
- **Dev vs. release isolation:** Debug builds (`cfg!(debug_assertions)`) resolve to `SquadDeck-dev`, release builds to `SquadDeck`, with override precedence `--data-dir` > `SQUADDECK_DATA_DIR` > platform default.
- **Atomic writes & rolling backups:** All TOML and mission `.md` writes go through `write_toml_atomic` / `write_bytes_atomic`; `load_or_seed` snapshots existing stores once per day into `<data_dir>/backups/YYYY-MM-DD/` (retaining the newest `MAX_DAILY_BACKUPS` dated folders without deleting non-date folders).
- **Per-file dirty saves & locking:** `SquadDeckApp::persist_now` writes only stores that actually changed (`DirtyStores::diff`). Mutations to `missions.toml` / `stats.toml` in both the GUI and MCP tools coordinate via `StorageManager::with_missions_lock` (`<data_dir>/.missions.lock`), and the GUI merges external `AgentReport`s before saving `missions.toml`.

### 3. External Interfaces (MCP & CLI)
Flag any breaking changes to:
- MCP tool names, required parameters, verdict/status wire strings, or HTTP endpoint paths (`src/mcp/tools.rs`, `src/mcp/http.rs`, default port `7457`).
- CLI subcommands and flags (`squaddeck [--data-dir <PATH>]`, `squaddeck mcp <serve|stdio|start|stop|restart|status>`, `SQUADDECK_DATA_DIR`) in `src/main.rs`.

## Verification & Repo Conventions
- CI (`.github/workflows/ci.yml`) enforces:
  - `cargo clippy --all-targets --locked -- -D warnings`
  - `cargo test --locked`
- Keep tests completely hermetic: always use `StorageManager::with_root(<temp_dir>)` — never call `StorageManager::new()` in tests.
- Keep `Cargo.toml` pure Rust where possible, and keep `Cargo.lock` in sync when dependencies change.
