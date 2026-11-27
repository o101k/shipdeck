# Bundled Fonts

SquadDeck embeds open-source fonts directly into the binary via `include_bytes!` so typography is consistent across macOS, Linux, and Windows with no external runtime dependencies:

- **Inter** (`Inter-Regular.otf`, `Inter-SemiBold.otf`) — Primary UI typeface (Proportional + SemiBold heading family).
  - Source: <https://github.com/rsms/inter> (v4.0)
  - License: SIL Open Font License 1.1 (`OFL.txt`)
- **JetBrains Mono** (`JetBrainsMono-Regular.ttf`) — Monospace typeface for prompt previews, git branches, file paths, and MCP logs.
  - Source: <https://github.com/JetBrains/JetBrainsMono> (v2.304)
  - License: SIL Open Font License 1.1 (`OFL.txt`) / Apache-2.0
