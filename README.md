<p align="center">
  <img src="assets/brand/oxicode-128.png" width="96" alt="OxiCode">
</p>

# OxiCode

A tiny, **pure-Rust** code editor with [Kilo Code](https://kilo.ai) agents —
no Electron, no Tauri, no webview, no Node runtime. One native binary, a
OpenCode-inspired dark interface, and the agent panel you already know from Barang.

![OxiCode](docs/screenshot.png)

```
┌───────────────────────────────────────────────────────────────────────┐
│  ▸ OxiCode / my-project      Search files… Ctrl+P        ▣  ●  ⚙     │
├──────────────┬──────────────────────────────────┬─────────────────────┤
│  EXPLORER    │  main.rs ×   README.md           │  ✦ Agent            │
│  ▾ src       │  1  use std::collections::…      │  You: explain this  │
│    main.rs   │  2                               │  ⚒ read  README.md  │
│  ▸ docs      │  3  fn main() {                  │  …markdown answer…  │
├──────────────┴──────────────────────────────────┤  Ask OxiCode…  ➤     │
│  src/main.rs ●        Rust  UTF-8  Ln 3, Col 4  │  Balanced · Build   │
└─────────────────────────────────────────────────┴─────────────────────┘
```

## Download

Grab the latest build from [Releases](https://github.com/slickmagic19/OxiCode/releases/latest):
download `OxiCode-<version>-windows-x64.exe` and run it — no installer, no
runtime to install first.

OxiCode can update itself: **Settings → About → Check for updates** asks GitHub
for the newest release, downloads it to your local app data, and swaps the
binary in when you restart. A new release also shows up as an `Update` chip in
the status bar. Turn the startup check off with "Check at Startup" on the same
page.

## Why OxiCode

| | Barang (Electron) | **OxiCode (pure Rust)** |
|---|---|---|
| Runtime | Chromium + Node + Monaco | native egui / OpenGL |
| Binary | ~120 MB installer | **one ~6.2 MB exe** |
| RAM | 300 MB+ | **~100–120 MB** |
| Startup | seconds | instant |
| Dependencies | npm, electron-builder | `cargo build` |

The agent is still Kilo Code: OxiCode discovers your local `kilo` CLI, starts
`kilo serve` on a loopback port, and speaks its OpenCode-compatible HTTP +
SSE API directly. No credentials touch the app — they stay in your Kilo CLI.
If a model needs an account, the panel logs the real Kilo error and tells you
to run `kilo account login`, rather than guessing or hiding it.

## Design system

The interface follows OpenCode's published design system rather than an
approximation:

- **Surfaces:** `#0c0c0e` app/editor, `#161618` cards and inputs, `#1c1c1f`
  raised controls, `#2c2c2e` / `#38383a` borders.
- **Text:** `#ffffff` primary, `#c7c7cc` secondary, `#a1a1a6` muted,
  `#68686f` disabled.
- **Accent:** `#007aff` (hover `#3395ff`, pressed `#0056b3`), plus system
  green `#30d158`, yellow `#ff9f0a`, red `#ff453a`.
- **Syntax:** the `opencode` terminal theme — keyword `#9d7cd8`, function
  `#fab283`, string `#7fd88f`, number `#f5a742`, type `#e5c07b`, property
  `#56b6c2`, comment `#808080`.
- **Type:** bundled Inter (OFL, license in `assets/fonts/`) with a Medium
  cut for titles and buttons; Cascadia/Menlo/DejaVu for code.
- **Icons:** one Phosphor (regular) source for every glyph, exposed only
  through `src/icons.rs` at fixed optical sizes (12/14/16/18/20). No emoji or
  one-off SVG paths in widgets.
- **Spacing:** a 4px grid with fixed chrome (36px chrome row, 28px status bar,
  36px tabs, 28px rows, 248px explorer, 380px agent panel).

`src/theme.rs` owns every token and contrast test; `src/design.rs` owns the
layout math used by the surfaces. `tests/ui_render.rs` renders the activity
rail, palette, settings modal, editor, agent panel and markdown headlessly at
1280×720 and the 1000×620 minimum, failing if any painted shape escapes the
window. Colors are asserted verbatim, with WCAG contrast checks for text
(≥ 4.5:1) and code (≥ 3:1).

## Features

**Editor**
- Fast custom text surface: syntax highlighting for Rust, TypeScript /
  JavaScript, Python, Go, C / C++, Java, JSON, TOML, YAML, HTML, CSS,
  Markdown and shell; line numbers, indent guides, auto-indent, bracket and
  quote auto-pairing (type-over and selection wrapping included),
  current-line tint, bracket-pair highlighting for the caret's bracket and its
  partner, multi-line selection, custom scrollbars.
- Tabs with per-language colored icons, dirty markers, middle-click close,
  a right-click menu (copy path, copy relative path, reveal in Explorer,
  close, close others), per-file find and replace
  (`Ctrl+F` / `Ctrl+H`), go to line (`Ctrl+G`), duplicate / move / delete
  line, reopen closed tab, save all, and editor zoom (`Ctrl` + wheel or
  `Ctrl+=` / `Ctrl+-` / `Ctrl+0`);
  the file sidebar and the agent panel both have drag handles and remember
  their widths.
- File explorer with lazy directories, a full right-click menu (new file /
  folder inline, rename, delete with confirmation, copy path, reveal in
  Explorer, refresh), and Explorer / Search / Git tabs above the toolbar icons.
  Panels resize by dragging their splitter and keep the width they were given.
- **Integrated terminal** (`Ctrl+J`): a persistent PowerShell/bash panel that
  mirrors VS Code's layout — an accent-underlined `powershell` tab with
  clear / restart / expand / close actions, a single scroll surface holding the
  output and an inline `PS <path>` prompt, and an expand/restore control.
  Command history (`↑`/`↓`), drag the header or the panel splitter to resize,
  and the expand button toggles full height. The panel keeps its height and
  open state across restarts.
- **Git panel** (Explorer · Search · Git): current branch, modified/
  untracked/added entries with staged state, stage-all, unstage-all and a
  commit box that shells out to the installed `git`. Right-click a changed
  file for a colored unified **diff viewer** or **discard changes** behind a
  confirmation dialog. The status bar shows the current branch. Clear errors
  for a missing identity or a non-repository folder.
- Fuzzy quick open (`Ctrl+P`) that puts recently opened files first and marks
  them `recent`, command palette (`Ctrl+Shift+P`),
  workspace-wide search (`Ctrl+Shift+F`) with match-case, whole-word and
  regular-expression toggles, grouped per-file results, and inline error
  reporting for invalid patterns.
- Persisted session: folder, open tabs, cursor, panel widths, font size.
- Starts maximized by default (Settings → Appearance → Open Maximized).
- Thin scrollbars everywhere that thicken only while the pointer is on the
  bar itself; the chat transcript shows its own bar whenever new messages
  overflow the pane, and the editor has both vertical and horizontal bars.
- Open files are checked for on-disk changes every two seconds: clean buffers
  reload silently, dirty ones warn instead of clobbering your edits.
- Crash recovery: dirty buffers are snapshotted every 15 seconds and restored
  as unsaved tabs after an unclean exit; a clean exit clears the snapshot.
- First run starts on a "Open a folder to get started" screen; later launches
  restore the last folder and tabs.

**Agent panel**
- Qoder-style transcript, rebuilt from Barang's chat panel: a full-bleed
  session tab strip on top (one tab per chat, `+` to start one, trash to
  delete the active one), then the turn list — your prompt in a brand-tinted
  card, the answer as plain prose, reasoning folds, tool activity folded into
  one `Worked on N actions` line, and edits summarized as file cards
  (`JSONC kilo.jsonc +16 −8 M Applied`; three or more fold into
  `N Files Changed`). Each turn carries a quiet icon strip for copy and
  thumbs up/down, and `Worked on`/`Reasoning`/step rows expand in place.
- **Changes with Keep / Reject:** every file the session touched is listed
  under the transcript with its diff stats. Keep all / Reject all act on the
  pending set; a per-row ✓ keeps a file and × puts the replaced text back on
  disk (created files are kept and reported rather than deleted). Reviewed
  rows stay visible, dimmed, so the history reads straight.
- **Paste to attach:** copying files in Explorer (or pasting their paths) or
  pasting an image into the composer attaches them; text files up to 128 KB
  ride along as fenced blocks and images show as thumbnails in the sent
  message that open in a click-to-close lightbox. Clipboard support comes from
  eframe's `clipboard` feature, so copy and paste work in the editor, terminal
  and composer alike.
- Native Windows notifications accompany the in-app toast when a run finishes
  or Kilo needs approval, so alerts surface even behind other windows.
- **Retry Last Message** re-sends the last prompt when a run stalls, and
  **Export Conversation…** writes the transcript to a Markdown file in the
  workspace.
- Right-click menus on prompts (Copy / Edit in Composer), assistant answers
  (Copy Response / Copy Whole Message), tool rows (details, input, output),
  the session title, and the chat surface itself.
- Kilo sessions as tabs (create, switch, delete), the model picker over the
  server's provider catalog and the agent picker (`build`, `plan`, …) both
  hanging off the composer's dropdown chips, with Add Model / Add Provider
  entries at the bottom of the model list.
- **Add Model / Add Provider** in Settings → Agent (or from the model picker)
  registers a model, or a whole provider (base URL + API key) with its first
  model, in Kilo's `kilo.jsonc`. OxiCode keeps a `.bak` copy, validates the
  JSONC before writing, and restarts the kernel.
- **Show Only Free Agents** (on by default) keeps paid models out of the
  picker; turn it off in Settings → Agent to see the full catalog.
- Streaming responses over `/event` SSE with reconnect/backoff; markdown
  rendering with fenced highlighted code blocks, tables, quotes and lists;
  tool rows with status, input and output. Duplicate streaming updates are
  deduplicated and consecutive file reads collapse into one "Read N files"
  row that expands on click.
- Todo checklist, permission approval cards (allow once / always / reject),
  full-auto mode, stop button, kernel log, offline/retry state.
- Session token/cost totals in the status bar (Settings → Appearance →
  Show Usage), summed from the kernel's message metadata; hovering the badge
  shows the model, input/output split, cost, estimated context window and a
  fill bar that turns red past 90%.
- Auto-selects Kilo's `auto`/free model on first connect (switchable from the
  composer), so a fresh install needs no model setup.
- **Light theme** (Settings → Appearance) swaps the whole interface to a
  daylight palette with contrast-checked tokens.
- Grouped settings cards for Appearance, Agent, Notifications and About, with
  Title Case labels and no nested menus.
- Notifications: an in-app toast bottom-right with a branding-blue status dot,
  plus a bundled two-tone chime and taskbar attention when the window is in
  the background. **Only When Unfocused** (on by default) keeps things quiet
  while you are working in OxiCode; both switches and **Test Sound** live in
  Settings → Notifications.
- The Kilo server runs in a Windows job object with kill-on-close, so closing
  OxiCode — or force-killing it — always takes the server and its `bun`/`kilo`
  helpers with it; a startup sweep also clears servers left by older builds.
- One-click setup in Settings: **Sign In to Kilo** starts the device flow and
  shows the URL + code in the agent panel (Open browser / copy), then
  reconnects automatically; **Install Kilo Code** runs the npm install if the
  CLI is missing. The **Kilo Binary** field covers custom installs.
- **API client** — a Thunder Client–style REST client in the editor area
  (paper-plane rail view or `Ctrl+Shift+A`): method/URL bar, Params, Headers,
  Body, Auth and Env tabs, `{{name}}` environment variables, saved
  Collections, request History and a response pane with status, timing, size,
  headers and pretty-printed JSON. Requests are stored in `.oxicode/api.json`
  inside the open folder.
- **The agent can use the API client.** OxiCode exposes the same store and
  transport as an MCP server (`OxiCode mcp`, speaking JSON-RPC on stdio) and
  registers it as `oxicode-api` in the Kilo config when it starts the server,
  so the agent gets `send_request`, `send_saved`, `save_request`,
  `list_collections`, `history` and `set_env` tools. What the agent sends
  lands in the client's History and collections while the pane is open.

**Deliberately left out** (Barang extras that fight "lightweight"): git
source control, terminal emulator, MCP manager, skills/memory stores, Pomodoro
timers, image attachments, auto-updates. The code stays small and auditable.

## Requirements

- **Build:** Rust 1.85+ (latest stable works).
- **Run:** Windows 10/11 (primary), Linux/macOS build from source.
- **Agent:** Kilo Code CLI. OxiCode auto-detects, in order: the `kilo_bin`
  setting, `OXICODE_KILO_BIN`, `KILO_BIN`, a `kilo` binary beside the app or
  in `vendor/kilo/<platform>/`, the npm global install
  (`npm install -g @kilocode/cli`), `PATH`, `~/.kilo/bin`. Without it the
  editor still works normally and the panel shows an offline state with a
  Retry button.

## Build & run

```sh
cargo run --release          # build and launch
cargo build --release        # target/release/oxicode.exe (~6.6 MB)
cargo test                   # 120 unit + 5 transport + 11 UI + 3 update tests
```

The release profile uses `opt-level = "s"`, fat LTO, `codegen-units = 1`,
`panic = "abort"` and symbol stripping to keep the binary tiny.

### Try the agent without installing Kilo

A self-contained mock kernel ships with the repo:

```sh
cargo run --example mock_kilo -- 8799
# in another shell:
OXICODE_KILO_URL=http://127.0.0.1:8799 cargo run --release
```

`OXICODE_KILO_URL` attaches OxiCode to any running `kilo serve` instance
instead of spawning its own.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+P` | Quick open file |
| `Ctrl+Shift+P` | Command palette |
| `Ctrl+Shift+F` | Search in workspace |
| `Ctrl+B` / ``Ctrl+` `` | Toggle sidebar / agent panel |
| `Ctrl+O` / `Ctrl+,` | Open folder / settings |
| `Ctrl+S` / `Ctrl+Alt+S` | Save / save all |
| `Ctrl+F` / `Ctrl+H` | Find / replace in file |
| `Ctrl+G` | Go to line (or `line:column`) |
| `Ctrl+W` / `Ctrl+Tab` | Close / cycle tabs |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Alt+Up` / `Alt+Down` | Move line or selection |
| `Ctrl+Shift+D` / `Ctrl+Shift+K` | Duplicate / delete line |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Editor font bigger / smaller / reset |
| `Ctrl+J` | Toggle terminal |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Ctrl+/` | Toggle line comment |
| `Ctrl+Alt+N` | New agent session |
| `Ctrl+Shift+A` | Open the API client |
| `Enter` / `Shift+Enter` | Send prompt / newline in composer |
| `Esc` | Stop agent run, close overlays |

## Architecture

```
src/
  main.rs            window + eframe entry
  app.rs             layout, state, shortcuts, file/agent orchestration
  theme.rs           OpenCode design tokens, spacing, Inter + mono fonts
  design.rs          layout math (chat width, tabs, composer, clamps)
  icons.rs           Phosphor icon set, fixed sizes, one source of truth
  editor.rs          text buffer, selection, undo/redo, edits (pure)
  highlight.rs       stateful lexer for 14 languages (pure)
  lang.rs            language detection
  fs_ops.rs          root-confined file ops, index, workspace search (pure)
  config.rs          JSON settings in %APPDATA%/OxiCode (or XDG)
  util.rs            fuzzy matching, word boundaries, paths
  agent/
    kilo.rs          binary discovery, process spawn, free port, health wait
    client.rs        blocking HTTP client for the Kilo/OpenCode API
    events.rs        incremental SSE frame parser
    types.rs         sessions, messages, parts, todos, permissions
    worker.rs        background thread: server lifecycle + debounced sync
  ui/
    editor_view.rs   custom code editor surface (gutter, selection, scroll)
    markdown.rs      streaming-safe markdown renderer
    agent_panel.rs   chat, tool cards, composer, permissions, todos
    explorer.rs      file tree + search view
    palette.rs       command / file palette
    settings_view.rs modal
```

No async runtime: a single `std::thread` owns the Kilo process and API calls,
another pumps the SSE stream, and both report to the UI through channels. The
UI never blocks on the network.

## Tests

```sh
cargo test
```

- Unit: buffer editing / undo, lexer state machines, markdown blocks and
  inline styles, fuzzy search, workspace search, settings, SSE framing,
  sign-in device-output parsing, and workspace-confined rename/delete.
- Editor geometry: bracket-pair matching on one line, nested across lines,
  and no-match positions; tab stop expansion.
- Integration (`tests/agent_transport.rs`): spins up an in-process fake
  `kilo serve` and verifies session listing, model catalog, prompt payloads,
  message/todo/status parsing, SSE events, and permission replies.
- UI (`tests/ui_render.rs`): headless egui renders at default and minimum
  sizes, including the Kilo sign-in card, asserting non-empty output and that
  no visible shape paints outside the window. `theme.rs` and `design.rs` carry
  the token, contrast, spacing and layout assertions.

## Memory

OxiCode has no webview and no managed runtime, so its own steady-state data is
small (a few MB). On Windows the reported process size is dominated by the
OpenGL driver: a blank `eframe`/glow window measures about the same private
bytes as the full editor. Growth is bounded on purpose:

- undo/redo snapshots are capped at 8 MB and 120 steps per file;
- the quick-open index is built lazily on first `Ctrl+P`, capped at 25,000
  paths, and never rebuilt for search;
- tool inputs/outputs in the transcript are truncated at 16 KB / 32 KB;
- kernel logs keep 400 lines and workspace search keeps 400 hits;
- idle repaint drops to 1.5 s when nothing is running or animating.

## Status

OxiCode is a working v0.1: it edits code well and drives Kilo agents end to
end. Missing pieces are the intentionally dropped Barang extras above; window
splitting and a tree-sitter grammar layer are the natural next steps.

## Appearance

Settings → Appearance separates the two axes the way the Capy desktop app does:

- **Mode** — System (follows the OS at launch), Light or Dark;
- **Color Theme** — Capy Blue, Violet, Emerald, Amber, Rose, Teal or Graphite,
  which retints buttons, focus rings, links and the selection in either mode.

MIT licensed.
