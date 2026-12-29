# ShipDeck

**ShipDeck** is a pure-Rust (`eframe` / `egui` 0.37) desktop developer workbench for writing clear task briefs, tracking multi-pass engineering work, and unblocking local development.

## Built-in Apps

- **Tasks** — A guided three-step workbench for repository context, requirements, focus areas, reusable playbooks, prompt preview, and multi-pass tracking.
- **PortsConfig** — Inspect and terminate local processes listening on TCP ports.

## Task Workflow

In the Command Palette, type a repo name followed by part of a task title to narrow the results.

1. **Repo** — Select a saved repository, attach a local workspace or worktree, or use Fast Mode to enter repo context inline.
2. **Plan** — Start with requirements and checks, then add carried checks, focus areas, an optional playbook, scope boundaries, starting files, and execution preferences.
3. **Prompt** — Review the concise one-liner, complete prompt, or generated Markdown brief. Copy the prompt, save the brief, and optionally include ShipDeck report-back instructions.

Press **Enter** to add a single-line requirement. Use **Shift+Enter** for a new line and **Add** to save a multiline requirement. When switching tasks, ShipDeck keeps unfinished requirements and manual report drafts with their task for the current session. Add or clear a pending requirement before previewing or copying a prompt.

Paste a screenshot or copied image directly into a requirement editor (Cmd/Ctrl+V). Preview or remove it there, then add/save the requirement as usual. ShipDeck stores a local PNG copy and includes its path in the prompt; the image stays with that requirement in later passes and duplicates. Attach images separately to an agent that cannot access your local filesystem. Removing an image from a requirement does not delete the shared file, so other tasks and backups keep working. Clear All Data removes the managed image folder.

Write requirements as observable outcomes, such as “After reopening a task, its checklist still shows completed items.” The brief asks for evidence and any verification gaps. Checks are scoped to risk, and passing checks need not be repeated without a reason. The UI/UX and performance focus areas ask for direct interaction/visual comparison and measured before-and-after evidence, respectively. Configure permissions, sandboxing, hooks, and required CI checks in your tools and repository.

**Playbooks** are opt-in reusable methodologies and checklists, not agent roles or execution plans. The four starter playbooks are Feature Build, Root-Cause Bugfix, Adversarial PR Review, and Safe Refactor. A playbook can default tasks to one independent fresh-context review pass; that preference can be changed per task.

Use the sidebar to switch between **Repos** and **Playbooks**. Repository exports always produce lean, evergreen `AGENTS.md` or Cursor rule files; task-specific playbooks can be exported as Claude Skills.

## Highlights

- **High-signal task compiler** — Prioritizes task context, requirements, focus, repository guidance, and verification. It avoids role routing, model policy, waves, and orchestration filler.
- **Multi-pass tracking** — Carry requirements and notes forward, mark fixes for explicit verification, and keep related passes grouped.
- **Repository verification** — Repos and Prompt use the same sortable list and rich-text editor as the task plan. Type a check and press Enter or click **Add**. Drag to reorder, copy, edit, remove or undo a removal. Repo checks stay separate from task requirements. With **Include report-back** enabled, an agent can include a `[[suggested_verifications]]` table for each useful check in its TOML report. Each table has a `check` string and an optional `replaces` string with the exact previous check. Prompt shows suggestions from the selected pass first. Expand **Suggestions from previous passes** to review pending suggestions by pass. Its count excludes duplicates and saved checks. Expand **Saved repo checks** to manage shared guidance. Edit, approve or dismiss each suggestion independently. Only approved changes enter verification guidance for future briefs and instruction exports. Fast Mode keeps checks with the inline repo.
- **Structured agent reports** — Record findings in ShipDeck, drop a TOML file into `report-inbox`, or submit them with `shipdeck report --task <id> ...` (`--mission` is also accepted as an alias).
- **Keyboard-first navigation** — Open the fuzzy Command Palette with `Cmd+K` / `Ctrl+K`.
- **Storage safety** — Atomic TOML writes, daily backups, dirty-store saves, a task store lock (`.missions.lock`), and report-inbox ingestion.

## Connect an agent via MCP

Install ShipDeck once on the computer where your agent runs. Open **Apps → Connect an agent via MCP**. Choose **Read only**, **Read and submit reports**, or **Edit and submit reports**. Copy the command for your client or merge the JSON into its existing private configuration. The app fills in its executable and current data directory, including paths with spaces. Restart the client and ask for **ShipDeck overview**. The desktop window can stay closed.

Only connect a trusted client. It can read the entire selected ShipDeck workspace, including reports and images across repositories. Its model provider may receive this content. The copy buttons do not install anything or grant access themselves. Codex’s add command registers a user-wide server. Use a private workspace config for narrower scope. Never commit generated paths or transfer them to a different computer.

For a release binary on your PATH, these are alternative one-time commands for editing. Remove `--write` for read-only access or substitute `--reports` for report submission without editing.

```sh
# Codex, user scope
codex mcp add shipdeck -- shipdeck mcp --write
codex mcp get shipdeck

# Claude Code, local to this project
claude mcp add --scope local --transport stdio shipdeck -- shipdeck mcp --write
claude mcp get shipdeck
```

For Grok Build / Cursor use `.cursor/mcp.json`. For Antigravity use `.agents/mcp_config.json`. Merge the `shipdeck` entry from Apps into `mcpServers` in a trusted workspace. See the official guides for [Codex](https://developers.openai.com/codex/mcp/), [Claude Code](https://code.claude.com/docs/en/mcp), [Grok Build / Cursor](https://docs.grok.com/build/agents-window/mcp) and [Antigravity](https://antigravity.google/docs/mcp/).

Try asking your agent to do any of the following.

- “Use ShipDeck to find my active checkout tasks, read the most recent pass and summarize outstanding findings.”
- “Create a task for the API repo with a regression test requirement. Show me the generated brief before dispatch.”
- “Add the failure case to the requirements, submit the verification report to this exact pass and start a follow-up for its major finding.”

A client calls `task_list`, then `task_get` with the exact `task_id`. For an edit, pass the last `revision` as `expected_revision`, for example `task_update` with `{"task_id":"<UUID>","expected_revision":"<revision>","fields":{"notes":"Verify restart"}}`. Refresh and reconsider after a conflict. To report, generate one UUID, preserve the payload across retries and call `report_submit` directly.

```json
{
  "task_id": "e80f785b-92cd-4db2-a191-d8c0c8929121",
  "pass_number": 2,
  "report_id": "a43e054a-6d9c-4bb9-9370-78492d0a6eb8",
  "agent": "Codex",
  "verdict": "complete",
  "summary": "The restart regression test now passes."
}
```

Replace the example IDs and pass number. ShipDeck uses local stdio and requires no token or background server. See the [43-tool coverage matrix, safety limits and protocol guide](docs/mcp.md).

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

### Check for updates

ShipDeck checks [GitHub Releases](https://github.com/o101k/shipdeck/releases) on launch and every six hours while running. On macOS, choose **ShipDeck → Check for Updates…** below **About**. On any platform, open the Command Palette with **Cmd/Ctrl+K** and search for **Check for Updates**.

When a newer stable version is available, select **Update v…** in the top bar. The button shows the download percentage, then **Installing…**, then **Restart**. Restart when you're ready. ShipDeck verifies the archive against the SHA-256 digest from GitHub before replacing the app. Right-click the update button to see release notes or download manually.

In-app updates support Apple Silicon macOS app bundles and Linux x86_64 GNU release binaries in writable locations. Other builds and releases without a matching verified archive show **View v…** to open the GitHub release instead. Automatic checks never install an update. Local rebuilds keep their existing restart action.

### macOS notifications

Open **ShipDeck.app** to receive alerts with the ShipDeck icon. The first report, snooze wake or completed focus sprint requests permission. Change your choice in **System Settings → Notifications → ShipDeck**. The standalone executable (including `cargo run`) skips macOS alerts because it lacks the app bundle identity.

Keep ShipDeck running to detect new reports and expired snoozes, even while minimized. Click a report alert to open the matching pass and scroll to that report. A snooze alert opens the latest awake pass. Clicking a previously delivered alert after quitting can reopen the app. A normal relaunch uses the default data directory, so alerts for a custom `--data-dir` need that workspace open.

## Keyboard Shortcuts

| Action | macOS | Linux / Windows |
| --- | --- | --- |
| Command Palette | `Cmd+K` | `Ctrl+K` |
| New Task | `Cmd+N` | `Ctrl+N` |
| Copy Prompt & Write Markdown | `Cmd+Enter` | `Ctrl+Enter` |
| Copy Full Prompt | `Shift+Cmd+Enter` | `Shift+Ctrl+Enter` |
| Mark Task Done / Reopen | `Cmd+D` | `Ctrl+D` |

## Persistence

ShipDeck stores state in four versioned TOML files: `settings.toml`, `repos.toml`, `playbooks.toml`, and `missions.toml`. Debug and release builds use separate application data directories.

- **Custom data directory:** `--data-dir <PATH>` / `-d <PATH>`, then `SHIPDECK_DATA_DIR`, then the legacy `SQUADDECK_DATA_DIR`, then the platform default.
- **Legacy directory migration:** Existing `SquadDeck` / `SquadDeck-dev` data directories are copied non-destructively when the new target has no store files.
- **Task briefs:** `<data_dir>/missions/YYYY-MM-DD-<repo-slug>-<task-slug>.md`
- **Daily backups:** `<data_dir>/backups/YYYY-MM-DD/`, retaining the newest 10 dated snapshots.
- **Concurrency:** Only changed stores are written. The desktop, MCP and report CLI coordinate through `.missions.lock` with a persistent OS lock guard. Unrelated edits merge by record and field. Conflicting GUI edits can be saved separately for recovery.
- **Old files:** `templates.toml`, `blueprints.toml`, and `stats.toml` are no longer loaded and are removed by `--fresh`.

## Releases

ShipDeck uses pre-1.0 semantic versioning (`0.x.y`) until `1.0.0`. Every merge to `master` automatically triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which:

- Computes the next `0.x.y` version from the latest `v*` tag (`feat` PRs bump minor `0.(x+1).0`, all other PRs bump patch `0.x.(y+1)`, starting at `v0.1.0`)
- Uses the merged PR's description as the release notes
- Builds `--profile dist` release archives for macOS (`arm64` `.app` zip) and Linux (`x86_64` tarball) plus `SHA256SUMS.txt`
- Creates the tag and publishes the release on [GitHub Releases](https://github.com/o101k/shipdeck/releases)

## Verification

CI runs:

```bash
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```
