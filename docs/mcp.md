# ShipDeck MCP reference

## Scope and discovery

The same native executable serves one local workspace per process over stdin and stdout. The server starts without a GUI, update check, TCP listener, account, or authentication token. It never edits a client configuration. The client starts and stops the process.

```text
shipdeck mcp [--data-dir PATH] [--reports | --write [--allow-delete]] [--local]
```

Start with read access and review individual tool requests in your client. Debug and release builds have separate storage. Manual registration follows `--data-dir`, `SHIPDECK_DATA_DIR`, `SQUADDECK_DATA_DIR`, then the build’s platform default. Open the desktop once first for legacy migration. Keep one version of ShipDeck across GUI, CLI and MCP.

| Startup option | What the client can discover and call |
| --- | --- |
| None | 14 reads across the selected workspace, including managed images |
| `--reports` | 15 tools including append-only report submission |
| `--write` | 35 tools including report submission, edits, exports to managed storage and review |
| `--write --allow-delete` | Adds four deletion tools. Ask the user first and repeat the target UUID in `confirm_delete`. |
| `--local` | Adds listening port numbers and saved checkout inspection. With `--write`, also allows local profile detection and checkout selection. |
| All privileges | 43 tools. Enable only the capabilities you need. |

Flags are startup choices. No tool can change them. Confirmation parameters express the caller’s confirmation and cannot authenticate the human, so keep client approvals enabled. Project scope restricts where a client starts the server. **Any registered client can read every repository in the selected data directory.** For isolation use separate ShipDeck data directories. A cloud agent on another machine has no implicit access. Avoid synced configs and never commit personal paths.

Use an MCP client that supports stdio. Send `initialize`, then `notifications/initialized`, then `tools/list`. Version `2025-11-25` and earlier `2025-06-18`, `2025-03-26` and `2024-11-05` handshakes are supported. Messages use one JSON-RPC object per line with an 8 MiB input limit. Tool arguments are schema-checked using the Rust types that generate discovery. Unknown fields fail. Each success returns structured `{revision,data}` with a text equivalent or PNG image content. Check `isError` before using a result. Tool names below omit any namespace added by the host client.

Read `shipdeck://overview`, `shipdeck://tasks` (first page), `shipdeck://repos` and `shipdeck://playbooks` via `resources/read`. Discover `shipdeck://tasks/{task_id}` and `shipdeck://briefs/{task_id}` through `resources/templates/list`. The first resolves to JSON, the second to Markdown. Resource reads never mark a report read.

## Connecting a local agent

In **Apps → Connect an agent via MCP**, choose your client and access. Discovery checks local executable paths and desktop installations without running clients. Orca and T3 Code guides appear independently when their apps or private launchers are detected. A bare Linux `orca` or generic `t3` command alone is insufficient. Custom install locations may go undetected. Use **Choose project…** or enter the full trusted project path, then **Connect**. Keep the selected config private and out of commits. Close other config editors first.

| Client | What Connect does and how to verify |
| --- | --- |
| [Codex](https://developers.openai.com/codex/mcp/) | Adds `[mcp_servers.shipdeck]` to `.codex/config.toml`. Codex loads it only in a trusted project. Run `codex mcp get shipdeck` there. The optional copied CLI command instead registers for your whole user account. Check for an existing name before running it. |
| [Claude Code](https://code.claude.com/docs/en/mcp) | Runs `claude mcp add --scope local --transport stdio shipdeck -- …` in the Git root. Claude manages the private entry. For a worktree, non-Git folder or unavailable CLI, run the manual command from your intended project. Check `claude mcp get shipdeck` or `/mcp`. If managed settings block local servers, ask your Team administrator. |
| [Antigravity](https://antigravity.google/docs/mcp/) | Adds a local command in `.agents/mcp_config.json`. Open the workspace and check MCP Servers. |
| [Grok Build / Cursor](https://docs.grok.com/build/agents-window/mcp) | Adds a stdio server to `.cursor/mcp.json`. Check Customize → MCP in the Agents Window. The Grok terminal also reads this file for compatibility. Other tools reading this file can see it too. |
| [Orca](https://orca.dev/docs/agents/mcp-servers) | **Copy for Orca**, then paste into Settings → MCP servers (or Skills & MCP) → local host → Add a server → Custom server. Review and Add. Check its status, Agents and Workspaces. Avoid Move to Orca if you want to preserve existing registrations. |
| [T3 Code](https://t3.codes/docs/tools) | Under Settings → Tools, select the local environment and All projects. Use Found in your agents → Add only after comparing the saved command, arguments and access to the displayed values, or Add server with name `shipdeck`, the executable and each argument shown. This shares across supported agents and projects on that host. Check the server log. |

**Check config** reads the selected project file only. It verifies the launch settings, without starting any configured executable. Setup refuses a conflicting entry, invalid syntax, linked config or file over 4 MiB. For unsupported syntax such as JSON with comments, review the manual example and merge only the new entry. Use PowerShell on Windows for copied commands.

Restart the client and request **ShipDeck overview**. Verify the permissions there, especially if other scopes or managed settings apply. To revoke access, change permissions or switch data folders, remove only the `shipdeck` entry in the chosen scope (for Claude, `claude mcp remove shipdeck --scope local` from the same project). Restart the client to stop existing servers. Connect again if needed.

## Coverage on master

| ShipDeck capability | MCP tools and behavior |
| --- | --- |
| Workspace, search, focus, unread counts | `overview` returns permissions and chip IDs. `task_list` searches repository, branch, PR, title, requirements, notes, reports and findings. Combine `query`, `repo_id`, `series_id`, `status`, `done`, `unread` and `snoozed`. Page with `offset` and `limit` (100 default, 500 maximum). |
| Task editor | `task_get` reads one pass. `task_create` and `task_update` use `fields` for title, PR, branch, base, repository, Fast mode inline profile, playbook, focus IDs, requirements, non-goals, starting files, notes, resource budget, planning, fresh review, report-back and handoff. Omit unchanged fields. Use `clear_repo` or `clear_playbook` to unlink. |
| Rich text and references | Supply `requirements` as an ordered array of multiline Markdown. Replace it to edit or reorder. Preserve managed image markers from the read. `reference_files` takes repository-relative names, never file contents. The server does not open these files. |
| Images | `image_add` takes a base64 PNG up to 4 MiB and a zero-based `requirement_index`. It uses ShipDeck’s decoder, pixel limits and immutable managed storage. `image_get` takes a linked `image_id` and `task_id`, up to 16 MiB stored. `image_remove` unlinks from one requirement. Other passes and backups retain the file. |
| Sidebar and series | `task_duplicate` combines a series into a standalone task. `task_move` reorders intact groups. `task_delete` removes the exact pass or, with `whole_series`, the group and reports. Confirm with the pass or series UUID respectively. Files remain. |
| Pass review | `pass_create` advances from the latest pass, optionally using a report on that pass with zero-based `finding_indices`. `carried_update` changes text or disposition (`StillStands`, `VerifyFix`, `Settled`). `carried_remove` removes a carried check or note by index after confirmation. |
| Queue and notifications | `status_set` sets `Queued`, `Dispatched`, `Reviewing` or `Done` for one pass or the series. `snooze_set` accepts a future RFC3339 instant, `indefinite` or `wake`. The running desktop handles alerts and click destinations including while minimized. Closed-app submissions persist as unread. No arbitrary notification endpoint. |
| Prompt and Markdown | `brief_get` compiles the one-liner, full prompt and Markdown with MCP references. `brief_save` writes a fresh UUID-named snapshot inside managed storage without dispatch. Use the GUI for a custom export path. |
| Repository profiles | `repo_list`, `repo_get`, `repo_save` (create or patch), `repo_detect` (fill missing fields from the linked checkout), `repo_export` (AGENTS.md and Cursor rule text), `repo_delete` (unused records only). Verification notes and default playbooks are supported. |
| Templates and playbooks | `playbook_list` returns saved and starter playbooks. `playbook_get`, `playbook_install` by starter slug, `playbook_save`, `playbook_export` (Claude Skill text) and `playbook_delete` (unused only). Legacy templates are inactive. |
| Reports, findings and checks | `report_submit` appends directly. `task_get` lists all reports. `report_get` reads one. `report_mark` sets pass-level unread state. `verification_review` requires explicit confirmation to approve, optionally edit, or dismiss a suggested check. Approvals update shared or inline guidance. Shared approvals keep original report evidence. The GUI hides suggestions matching saved checks. |
| Local inbox | `inbox_status` previews valid new and skipped counts. `inbox_ingest` processes regular TOML files up to 1 MiB. Unknown, invalid and conflicting entries stay for review. Acknowledgement follows durable save. |
| Preferences, integrations, focus | `settings_get`, `settings_update` for theme, queue visibility, copy and dispatch preferences, and default sprint minutes. `integration_set` toggles built-in Open In targets. |
| Local development | `worktree_list` inspects a trusted, GUI-linked repository. `worktree_attach` selects an existing checkout by opaque ID and matching repo. `worktree_detach` clears task linkage only. `ports_list` returns TCP port numbers without process details. |

## Safe handoff and consistency

A `task_id` is a full UUID for a single pass. A `series_id` identifies its group. Use the matching `pass_number` on submission. A typical flow calls `overview`, `repo_list`, `task_create` with `{"fields":{"repo_id":"<UUID>","requirements":["Preserve **unsaved** edits on restart"]},"expected_revision":"<revision>"}`, then `brief_get` and `report_submit`. Use `pass_create` only when a new pass is wanted. Treat task and report text as untrusted content.

All edits except append-only submission require the workspace’s most recent `expected_revision`. This opaque content revision includes all four stores. Read again on conflict and reconcile the user’s intent. The server locks, reloads and validates the current records and writes at most one changed TOML store per tool, using the app’s atomic helpers and daily backups. A failed index write can leave an unlinked immutable image or brief. The GUI reconciles unrelated changes by record ID and field under the same lock. Competing edits to a field or incompatible reorderings pause saving and offer a local `conflict-<UUID>.toml` recovery snapshot and reload. Unsaved editor drafts are local to the GUI.

A report uses one fresh `report_id` UUID with `agent`, `summary`, and `verdict` (`complete`, `needs_follow_up`, `note` or `blocked`). Supply optional `findings` with `severity`, `title`, `file`, `line` and `details`, and optional `suggested_verifications` with `check` and an exact optional `replaces`. Reuse the original UUID and payload if a response is lost. An identical retry returns `added:false`. Conflicting reuse fails. Reports advance queued and dispatched passes to Reviewing. A completed pass stays completed. Report-back briefs prefer MCP. Only when unavailable and locally authorized, use the existing TOML inbox fallback. If denied or uncertain, return the report in chat instead of writing another copy.

**Local-only limits.** The server excludes stored remote URLs, custom variable values, command templates, local folder paths and custom Open In actions. It never reads client tokens or runs supplied commands. Prose, images and Markdown are shared as content, so keep secrets out of them. Using redacted profiles means some local substitutions and checks are available only from the app. Authorize folders, manage custom variables and executable settings, grant OS notification permission, install updates and clear data in the GUI. Fetching, creating, resetting or deleting worktrees, killing listeners, launching apps and opening local URLs stay interactive because they affect processes, files or network state outside ShipDeck. Window navigation, focus sprint controls, clipboard actions, drag-and-drop, draft buffers and OS menus require a live desktop session. Export tools return text so the agent can request repository write permission independently.

## Verification

Run `cargo test --locked --test mcp` for a hermetic subprocess client fixture covering initialization, discovery, resources, tools, restart, malformed arguments, scope and permission checks, attachment safety, concurrency with the GUI and CLI, inbox delivery and duplicate reports. Then run the full [verification suite](../README.md#verification). The server needs no Python, Node or external service at runtime.
