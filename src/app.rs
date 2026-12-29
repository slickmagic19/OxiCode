use crate::agent::{self, types::RunStatus, Cmd, Ev};
use crate::config::{settings_diff, settings_patch, Settings, WorkspaceSettings};
use crate::design;
use crate::editor::{Buffer, Pos};
use crate::fs_ops::{self, SearchHit};
use crate::icons::{self, Icon};
use crate::theme::{self, space};
use crate::ui::agent_panel::{self, AgentAction, AgentData, AgentUi};
use crate::ui::editor_view::{self, EditorCommand, EditorStyle, OpenFile};
use crate::ui::explorer::{
    self, CreateAction, EditorRef, FsAction, NewEntry, SearchState, TreeState,
};
use crate::ui::palette::{self, PaletteAction, PaletteMode, PaletteState};
use crate::ui::settings_view;
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Order, RichText,
    Sense, Stroke, Ui, Vec2, ViewportCommand,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

struct LspRenamePrompt {
    word: String,
    value: String,
    focus: bool,
    path: PathBuf,
    line: usize,
    col: usize,
    line_text: String,
}

/// The last test command launched, so watch mode can run it again.
#[derive(Clone)]
struct TestTarget {
    spec: crate::test_runner::CommandSpec,
    label: String,
    file: Option<PathBuf>,
    line: Option<usize>,
}

pub struct OxiApp {
    /// The settings the app runs with: the user's file, overridden by the
    /// open folder's `.oxicode/settings.json`.
    settings: Settings,
    /// Turns agent events into a toast and a sound off the UI thread, so a
    /// background window still notifies.
    notifier: crate::notify::Notifier,
    /// The user's own settings file, which is what `Settings::save` writes.
    user_settings: Settings,
    /// The open folder's sparse overrides, if any.
    workspace_settings: WorkspaceSettings,
    /// Which settings file the settings view is editing.
    settings_scope: settings_view::Scope,
    workspace: Option<PathBuf>,
    /// Extra root folders of a multi-root workspace; the first root is
    /// `workspace`.
    extra_roots: Vec<PathBuf>,
    index: Vec<String>,
    index_pending: bool,
    /// Symbols across the workspace, filled by the index job for Ctrl+T.
    ws_symbols: Vec<(String, String, usize)>,
    ws_symbols_pending: bool,
    /// Workspace symbol cache backing F12, Shift+F12 and the palette.
    symbol_index: crate::symbols::SymbolIndex,
    symbol_index_root: Option<PathBuf>,
    /// Find-references overlay state and its current rows.
    references: palette::ReferencesUi,
    reference_items: Vec<palette::ReferenceItem>,
    jobs_tx: Sender<JobResult>,
    jobs_rx: Receiver<JobResult>,
    open: Vec<OpenFile>,
    active: Option<usize>,
    /// Second editor pane when the editor is split; its tabs render beside or
    /// below the focused pane's.
    second: Option<SecondPane>,
    split_ratio: f32,
    /// True when the focused pane (self.open) is drawn on the right, which is
    /// what keeps panes in place while focus moves between them.
    open_on_right: bool,
    /// Set while drawing the unfocused pane so a click there moves focus.
    want_second_focus: bool,
    /// Whether each pane has held editors since it was created, so a pane that
    /// was born empty is not closed before it is used.
    open_had_tabs: bool,
    second_had_tabs: bool,
    tree: TreeState,
    sidebar_view: SidebarView,
    search: SearchState,
    git: crate::ui::git_view::GitUi,
    creating: Option<NewEntry>,
    fs_prompt: Option<FsPrompt>,
    add_model: Option<crate::ui::add_model::AddModelState>,
    agent: AgentData,
    agent_ui: AgentUi,
    agent_cmd: agent::WorkerHandle,
    /// Per-turn snapshots of files the agent changed, for "Revert this turn".
    checkpoints: crate::checkpoints::Checkpoints,
    /// Agent edits held until the person applies or rejects them.
    pending_edits: crate::agent::pending::PendingEdits,
    agent_rx: Receiver<Ev>,
    palette: PaletteState,
    /// Run Task picker: Cargo, npm and Make tasks from the workspace root.
    task_palette: crate::ui::task_palette::TaskPaletteState,
    /// Local trash of deleted workspace files, with restore.
    trash: crate::ui::trash_view::TrashState,
    /// Per-file local save history of the active file.
    file_history: crate::ui::history_view::HistoryState,
    /// Insert Snippet picker: built-in and user snippets for the active file.
    snippet_palette: crate::snippets::SnippetPaletteState,
    /// Side-by-side Markdown preview beside the focused editor (Ctrl+K V).
    preview: crate::ui::preview_view::PreviewState,
    /// Inline AI edit ("Edit with AI…") and AI diagnostic fix popup.
    ai_edit: crate::ai_edit::AiEdit,
    /// Open-file index the current AI edit applies to.
    ai_edit_idx: Option<usize>,
    /// Selection anchor reported by the focused editor for popup placement.
    editor_anchor: Option<egui::Rect>,
    /// Diagnostic whose LSP quick fix was requested by "Fix this diagnostic".
    lsp_fix_problem: Option<crate::diagnostics::Diagnostic>,
    settings_tab: SettingsTabState,
    settings_page: settings_view::Page,
    /// The HTTP client, open over the editor area like Thunder Client's panel.
    api_open: bool,
    api: crate::api::Api,
    /// The workspace's compiler problems, shown in the Problems panel.
    problems: Vec<crate::diagnostics::Diagnostic>,
    problems_open: bool,
    diag_running: bool,
    diag_rx: Option<std::sync::mpsc::Receiver<Vec<crate::diagnostics::Diagnostic>>>,
    diag_pending: bool,
    /// Workspace linter problems (clippy, eslint, ruff, go vet) and its worker.
    lint_problems: Vec<crate::diagnostics::Diagnostic>,
    lint_rx: Option<std::sync::mpsc::Receiver<crate::lint::LintOutcome>>,
    lint_running: bool,
    /// Language server client, its merged problems and popup state.
    lsp: crate::lsp::LspManager,
    lsp_problems: Vec<crate::diagnostics::Diagnostic>,
    lsp_hover: Option<crate::lsp::HoverUi>,
    lsp_signature: Option<crate::lsp::SignatureUi>,
    lsp_quick_fix: Option<crate::lsp::QuickFixUi>,
    lsp_rename_prompt: Option<LspRenamePrompt>,
    lsp_rename_pending: Option<(String, String)>,
    lsp_rename_preview: Option<crate::lsp::RenamePreviewUi>,
    lsp_def_fallback: bool,
    lsp_ref_fallback: bool,
    lsp_toasted: Vec<String>,
    /// Debugger: breakpoints, the live DAP session and the debug panel.
    debug: crate::dap::DebugManager,
    debug_open: bool,
    debug_ui: crate::ui::debug_view::DebugUi,
    /// Tests panel: visible, the running or most recent run, and whether its
    /// gutter marks have been settled.
    tests_open: bool,
    test_run: Option<crate::test_runner::TestRun>,
    test_settled: bool,
    test_tree: Option<crate::test_runner::TestTree>,
    test_tree_root: Option<PathBuf>,
    test_filter: String,
    test_collapsed: std::collections::HashSet<PathBuf>,
    test_watch: bool,
    test_watch_ctl: crate::test_runner::WatchController,
    test_last_target: Option<TestTarget>,
    window_focused: bool,
    attention: bool,
    closed_tabs: editor_view::ClosedTabs,
    last_watch: Instant,
    last_recovery: Instant,
    pending_recovery: Vec<(std::path::PathBuf, String)>,
    goto: Option<String>,
    rename_session: Option<(String, String)>,
    rename_focus: bool,
    terminal: crate::ui::terminal_view::TerminalUi,
    toasts: Vec<Toast>,
    sidebar_open: bool,
    agent_open: bool,
    close_confirm: Option<usize>,
    /// A large file waiting for the "Open anyway?" confirmation.
    large_file_confirm: Option<PendingLargeFile>,
    pending_discard: Option<String>,
    diff_view: Option<(String, String)>,
    diff_ui: crate::ui::git_view::DiffUi,
    /// Inline working-tree change markers in the editor (toggle from palette).
    inline_changes: bool,
    inline_key: Option<(std::path::PathBuf, u128, String)>,
    blame_key: Option<(std::path::PathBuf, u128, String)>,
    blame_lines: std::collections::HashMap<usize, crate::git::BlameLine>,
    blame: Option<crate::git::BlameLine>,
    applied_font: f32,
    applied_scale: f32,
    applied_font_family: String,
    sidebar_width: f32,
    agent_width: f32,
    title: String,
    started: Instant,
    pending_session_focus: bool,
    fitted_window: bool,
    drag_edge: Option<DragEdge>,
    /// Where the header's back and forward arrows walk, in visit order.
    history: NavHistory,
    /// Set while a back/forward jump opens a file, so it does not record itself.
    nav_moving: bool,
    /// Set when a drag starts on a maximised window: restore, then keep dragging.
    restore_drag: bool,
    /// The tab the editor last drew, so a tab switch hands that editor the
    /// keyboard instead of leaving the arrows dead until a click.
    shown_tab: Option<std::path::PathBuf>,
    /// Set by a tab click: the editor takes the keyboard next frame, even when
    /// the tab was already active.
    want_editor_focus: bool,
    last_agent_rect: egui::Rect,
    last_sidebar_rect: egui::Rect,
    last_terminal_rect: egui::Rect,
    updater: crate::update::Updater,
    update_checked: bool,
    saved_toast_at: Option<Instant>,
    /// When the Ctrl+K chord prefix was pressed, if it is still live.
    chord_at: Option<Instant>,
    /// Tab being dragged along the strip, for reordering.
    tab_drag: Option<usize>,
    /// Open tab paths in most-recently-activated order, newest first.
    mru: Vec<PathBuf>,
    /// Active tab path as last seen, so activation order can be tracked.
    last_active_path: Option<PathBuf>,
    /// Ctrl+Tab most-recently-used switcher popup.
    switcher: palette::SwitcherState,
    switcher_paths: Vec<PathBuf>,
    /// Editor pane rect for detecting a tab dropped on a split edge.
    editor_rect: egui::Rect,
    /// Side highlighted while a tab is dragged over a split edge.
    split_drop: Option<palette::SplitSide>,
    /// Compare-with file picker, started from an Explorer row.
    compare_pick: Option<ComparePick>,
    /// Side-by-side comparison window.
    compare: crate::ui::diff_view::CompareState,
    /// Pending move waiting for collision confirmation: (from, to_dir).
    move_confirm: Option<(PathBuf, PathBuf)>,
    /// When the caret last moved, so saving it can wait for a pause.
    caret_dirty_at: Option<Instant>,
    /// Zen mode hides the chrome; the pair is what it looked like before.
    zen: bool,
    zen_saved: (bool, bool),
    fullscreen: bool,
    /// Set by a menu pick, sent to the viewport on the next frame.
    want_fullscreen: Option<bool>,
    /// First frame a buffer was seen dirty, for Auto Save.
    autosave_at: Option<Instant>,
    /// The split pane a New Chat request belongs to.
    pending_new_pane: usize,
    /// The session store changed and should be flushed to disk.
    agent_store_dirty: bool,
    agent_store_saved_at: Instant,
}

/// A file past the large-file threshold, held until the person confirms.
struct PendingLargeFile {
    path: PathBuf,
    line: Option<usize>,
    col: Option<usize>,
    preview: bool,
    bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragEdge {
    Sidebar,
    Agent,
    Terminal,
}

enum JobResult {
    Index(Vec<String>),
    Search(Vec<SearchHit>),
    Symbols(PathBuf, crate::symbols::SymbolIndex),
    /// Result of checking whether the pushed branch already has a pull request.
    GitPrChecked(Result<Option<crate::git::GhPrInfo>, String>),
    /// Result of the Open Pull Requests command's `gh pr view` lookup.
    GitOpenPr(Result<Option<crate::git::GhPrInfo>, String>),
    /// Result of `gh pr create` from the Push & Open PR dialog.
    GitPrCreated(Result<String, String>),
}

use crate::ui::sidebar::{self, View as SidebarView};

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The files walked by the header's back and forward arrows.
///
/// Opening a file after stepping back drops whatever sat ahead of it, the way a
/// browser does, and the list is trimmed so a long session cannot grow forever.
#[derive(Default)]
struct NavHistory {
    entries: Vec<std::path::PathBuf>,
    pos: usize,
}

impl NavHistory {
    const LIMIT: usize = 80;

    fn record(&mut self, path: std::path::PathBuf) {
        if self.entries.get(self.pos) == Some(&path) {
            return;
        }
        self.entries.truncate(self.pos + 1);
        self.entries.push(path);
        if self.entries.len() > Self::LIMIT {
            self.entries.remove(0);
        }
        self.pos = self.entries.len().saturating_sub(1);
    }

    fn can(&self, forward: bool) -> bool {
        if forward {
            self.pos + 1 < self.entries.len()
        } else {
            self.pos > 0
        }
    }

    fn step(&mut self, forward: bool) -> Option<std::path::PathBuf> {
        if !self.can(forward) {
            return None;
        }
        self.pos = if forward { self.pos + 1 } else { self.pos - 1 };
        self.entries.get(self.pos).cloned()
    }
}

/// The non-focused editor pane while the editor is split.
struct SecondPane {
    open: Vec<OpenFile>,
    active: Option<usize>,
}

/// The Settings view is a virtual editor tab in the active pane's strip: it
/// stays open beside the file tabs, can be activated and closed like one, and
/// never enters the file list used by save/format/session code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsTabState {
    /// The Settings tab is present at the end of the active pane's strip.
    pub visible: bool,
    /// The Settings tab is the selected tab; its content fills the editor area.
    pub active: bool,
}

impl SettingsTabState {
    /// Open the Settings tab, or activate it when it is already open.
    pub fn open(&mut self) {
        self.visible = true;
        self.active = true;
    }

    /// Click the Settings tab in the strip.
    pub fn activate(&mut self) {
        if self.visible {
            self.active = true;
        }
    }

    /// Switch to a file tab, leaving the Settings tab open in the strip.
    pub fn show_file(&mut self) {
        self.active = false;
    }

    /// Close the Settings tab; the current file tab becomes active again.
    pub fn close(&mut self) {
        self.visible = false;
        self.active = false;
    }

    /// Ctrl+W / Close Tab: close Settings when it is active and report it, so
    /// the caller only falls through to closing a file when Settings is not.
    pub fn close_if_active(&mut self) -> bool {
        if self.active {
            self.close();
            true
        } else {
            false
        }
    }

    /// Ctrl+W / Close Tab: the file tab to close, if any. Closing an active
    /// Settings tab consumes the shortcut; otherwise the active file tab does.
    pub fn close_tab_shortcut(&mut self, active_file: Option<usize>) -> Option<usize> {
        if self.close_if_active() {
            None
        } else {
            active_file
        }
    }

    /// Keep the tab coherent after tabs are closed: it cannot be active when
    /// absent, and it is the only tab left when no files remain.
    pub fn sync(&mut self, file_tabs: usize) {
        if !self.visible {
            self.active = false;
        } else if file_tabs == 0 {
            self.active = true;
        }
    }
}

/// Workspace files offered by the Explorer's "Compare with…" picker.
struct ComparePick {
    source: PathBuf,
    query: String,
    selected: usize,
    files: Vec<String>,
}

/// How one language's formatter is invoked over stdin, plus an optional
/// fallback tool used when the first one is not installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FmtSpec {
    pub program: &'static str,
    pub args: Vec<String>,
    pub fallback: Option<(&'static str, Vec<String>)>,
}

impl FmtSpec {
    fn new<const N: usize>(program: &'static str, args: [&str; N]) -> Self {
        Self {
            program,
            args: args.iter().map(|a| a.to_string()).collect(),
            fallback: None,
        }
    }
}

/// Pick the formatter for a language, with the virtual filename some tools
/// need. `None` when the language has no formatter.
pub fn format_spec(lang: crate::lang::Lang, file_name: &str) -> Option<FmtSpec> {
    use crate::lang::Lang;
    let name = if file_name.is_empty() {
        "file"
    } else {
        file_name
    };
    let spec = match lang {
        Lang::Rust => FmtSpec::new("rustfmt", ["--edition", "2021", "--emit", "stdout"]),
        Lang::JavaScript
        | Lang::TypeScript
        | Lang::Jsx
        | Lang::Tsx
        | Lang::Json
        | Lang::Css
        | Lang::Markdown
        | Lang::Html => FmtSpec::new(program_for_prettier(), ["--stdin-filepath", name]),
        Lang::Python => FmtSpec {
            program: "black",
            args: vec!["-q".into(), "-".into()],
            fallback: Some((
                "ruff",
                vec![
                    "format".into(),
                    "--stdin-filename".into(),
                    name.into(),
                    "-".into(),
                ],
            )),
        },
        Lang::Go => FmtSpec::new("gofmt", [] as [&str; 0]),
        Lang::C | Lang::Cpp => {
            let flag = format!("--assume-filename={name}");
            FmtSpec::new("clang-format", [flag.as_str()])
        }
        _ => return None,
    };
    Some(spec)
}

enum RunFmt {
    Ok(String),
    Missing,
    Failed(String),
}

fn spawn_formatter(
    program: &str,
    args: &[String],
    text: &str,
) -> std::io::Result<std::process::Output> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait_with_output()
}

fn run_formatter(program: &str, args: &[String], text: &str) -> RunFmt {
    let out = match spawn_formatter(program, args, text) {
        Ok(out) => out,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(windows)]
            {
                match spawn_formatter(&format!("{program}.cmd"), args, text) {
                    Ok(out) => out,
                    Err(_) => return RunFmt::Missing,
                }
            }
            #[cfg(not(windows))]
            {
                let _ = err;
                return RunFmt::Missing;
            }
        }
        Err(err) => return RunFmt::Failed(format!("{program} failed: {err}")),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return RunFmt::Failed(if err.is_empty() {
            format!("{program} failed")
        } else {
            err
        });
    }
    let formatted = String::from_utf8_lossy(&out.stdout).to_string();
    if formatted.trim().is_empty() {
        return RunFmt::Failed(format!("{program} returned nothing"));
    }
    RunFmt::Ok(formatted)
}

/// Run the language's formatter over `text` and return what it produced.
/// rustfmt reads stdin with `--emit stdout`; prettier takes a virtual filename
/// so it picks the right parser.
fn format_source(path: &std::path::Path, text: &str) -> Result<String, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let spec = format_spec(crate::lang::detect(path), &name)
        .ok_or_else(|| "No formatter for this language".to_string())?;
    match run_formatter(spec.program, &spec.args, text) {
        RunFmt::Ok(out) => Ok(out),
        RunFmt::Missing => match spec.fallback {
            Some((program, args)) => match run_formatter(program, &args, text) {
                RunFmt::Ok(out) => Ok(out),
                RunFmt::Missing => Err(format!("{program} is not on PATH")),
                RunFmt::Failed(e) => Err(e),
            },
            None => Err(format!("{} is not on PATH", spec.program)),
        },
        RunFmt::Failed(e) => Err(e),
    }
}

struct LineHunk {
    old_start: usize,
    old_end: usize,
    new: Vec<String>,
}

/// Line-level differences between two texts from a longest-common-subsequence
/// alignment: each hunk replaces `old_start..old_end` with `new`.
fn line_hunks(old: &[&str], new: &[&str]) -> Vec<LineHunk> {
    let (n, m) = (old.len(), new.len());
    if n > 4000 || m > 4000 || n * m > 4_000_000 {
        return Vec::new();
    }
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old[i] == new[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut hunks = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n || j < m {
        if i < n && j < m && old[i] == new[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (start_i, start_j) = (i, j);
        while i < n || j < m {
            if i < n && j < m && old[i] == new[j] {
                break;
            }
            if j < m && (i == n || dp[i][j + 1] >= dp[i + 1][j]) {
                j += 1;
            } else {
                i += 1;
            }
        }
        hunks.push(LineHunk {
            old_start: start_i,
            old_end: i,
            new: new[start_j..j].iter().map(|s| s.to_string()).collect(),
        });
    }
    hunks
}

fn trim_lines(text: &str, start: usize, end: usize) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut changed = false;
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if idx >= start && idx <= end {
            let cut = line.trim_end();
            if cut.len() != line.len() {
                changed = true;
                out.push(cut.to_string());
                continue;
            }
        }
        out.push((*line).to_string());
    }
    changed.then(|| out.join("\n"))
}

/// Format only lines `start_line..=end_line` (0-based) of `text`. The whole
/// document is fed to the formatter and its line diff is applied only where a
/// change falls completely inside the range; if the formatter rejects the
/// document or touches nothing inside the range, trailing whitespace in the
/// range is trimmed instead.
pub fn format_range(
    path: &std::path::Path,
    text: &str,
    start_line: usize,
    end_line: usize,
) -> Result<String, String> {
    let orig: Vec<&str> = text.split('\n').collect();
    let last = orig.len().saturating_sub(1);
    let start = start_line.min(last);
    let end = end_line.min(last).max(start);
    let formatted = match format_source(path, text) {
        Ok(formatted) => formatted,
        Err(err) => return trim_lines(text, start, end).ok_or(err),
    };
    let new_lines: Vec<&str> = formatted.split('\n').collect();
    let mut result: Vec<String> = orig.iter().map(|l| l.to_string()).collect();
    let mut changed = false;
    let hunks = line_hunks(&orig, &new_lines);
    for hunk in hunks.into_iter().rev() {
        let inside = hunk.old_start >= start
            && hunk.old_end <= end + 1
            && (hunk.old_start < hunk.old_end || hunk.old_start <= end);
        if !inside {
            continue;
        }
        result.splice(hunk.old_start..hunk.old_end, hunk.new.iter().cloned());
        changed = true;
    }
    if changed {
        let next = result.join("\n");
        if next != text {
            return Ok(next);
        }
    }
    Ok(trim_lines(text, start, end).unwrap_or_else(|| text.to_string()))
}

/// prettier is a `.cmd` shim on Windows, so spawn the wrapper there.
fn program_for_prettier() -> &'static str {
    if cfg!(windows) {
        "prettier.cmd"
    } else {
        "prettier"
    }
}

/// Split a rect into two panes and the divider between them.
fn split_rects(rect: egui::Rect, ratio: f32, below: bool) -> (egui::Rect, egui::Rect, egui::Rect) {
    const DIVIDER: f32 = 6.0;
    if below {
        let y = rect.top() + (rect.height() - DIVIDER) * ratio;
        let first = egui::Rect::from_min_max(rect.min, pos2(rect.right(), y));
        let divider =
            egui::Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + DIVIDER));
        let second = egui::Rect::from_min_max(pos2(rect.left(), y + DIVIDER), rect.max);
        (first, divider, second)
    } else {
        let x = rect.left() + (rect.width() - DIVIDER) * ratio;
        let first = egui::Rect::from_min_max(rect.min, pos2(x, rect.bottom()));
        let divider =
            egui::Rect::from_min_max(pos2(x, rect.top()), pos2(x + DIVIDER, rect.bottom()));
        let second = egui::Rect::from_min_max(pos2(x + DIVIDER, rect.top()), rect.max);
        (first, divider, second)
    }
}

pub struct Toast {
    text: String,
    error: bool,
    /// When set, the toast text is a link that opens this URL.
    url: Option<String>,
    ttl: Duration,
    /// Time left before the toast expires; frozen while hovered.
    remaining: Duration,
    /// When the toast appeared (drives the entrance fade only).
    born: Instant,
    /// Clock of the last tick, so time advances by real elapsed time.
    last_tick: Instant,
    hovered: bool,
    /// Card rect painted last frame, so hover is known before painting.
    last_rect: Option<egui::Rect>,
}

impl Toast {
    pub fn new(text: impl Into<String>, error: bool, url: Option<String>, now: Instant) -> Self {
        let ttl = Duration::from_secs(if url.is_some() {
            12
        } else if error {
            8
        } else {
            4
        });
        Self {
            text: text.into(),
            error,
            url,
            ttl,
            remaining: ttl,
            born: now,
            last_tick: now,
            hovered: false,
            last_rect: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    pub fn remaining(&self) -> Duration {
        self.remaining
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    pub fn expired(&self) -> bool {
        self.remaining.is_zero()
    }

    /// Fraction of lifetime left: 1.0 just created, 0.0 about to expire.
    pub fn progress(&self) -> f32 {
        if self.ttl.is_zero() {
            0.0
        } else {
            (self.remaining.as_secs_f32() / self.ttl.as_secs_f32()).clamp(0.0, 1.0)
        }
    }

    pub fn age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.born)
    }

    /// Entrance/exit fade; a hovered toast is always fully opaque so it can
    /// never fade away under the pointer.
    pub fn opacity(&self, now: Instant) -> f32 {
        if self.hovered {
            return 1.0;
        }
        let fade_in = (self.age(now).as_secs_f32() / 0.15).clamp(0.0, 1.0);
        let fade_out = (self.remaining.as_secs_f32() / 0.25).clamp(0.0, 1.0);
        (fade_in * fade_out).clamp(0.0, 1.0)
    }

    /// Advance the clock by real elapsed time; hovering pauses the countdown
    /// and never restarts the entrance fade.
    pub fn tick(&mut self, now: Instant, hovered: bool) {
        let dt = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;
        self.hovered = hovered;
        if !hovered {
            self.remaining = self.remaining.saturating_sub(dt);
        }
    }

    /// Repeats within the dedup window restart the full lifetime.
    pub fn refresh(&mut self, now: Instant) {
        self.remaining = self.ttl;
        self.born = now;
        self.last_tick = now;
        self.hovered = false;
        self.last_rect = None;
    }
}

/// What one painted frame of the toast layer did.
#[derive(Default)]
pub struct ToastLayer {
    /// URL of a clicked link toast.
    pub open_url: Option<String>,
    /// Card rects in paint order (oldest first).
    pub rects: Vec<egui::Rect>,
}

const TOAST_MAX_WIDTH: f32 = 420.0;
const TOAST_MIN_WIDTH: f32 = 240.0;
const TOAST_PAD: f32 = 12.0;
const TOAST_CLOSE: f32 = 20.0;
const TOAST_GAP: f32 = 8.0;
const TOAST_BAR: f32 = 2.0;

fn toast_galley(ui: &Ui, toast: &Toast, color: Color32, wrap: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        toast.text.clone(),
        egui::TextFormat {
            font_id: FontId::proportional(12.0),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: wrap.max(8.0),
        max_rows: 3,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

fn toast_text_color(toast: &Toast, theme: &theme::Theme) -> Color32 {
    if toast.error {
        theme.red
    } else if toast.url.is_some() {
        theme.accent
    } else {
        theme.text
    }
}

/// Paints the toast stack in the bottom-right corner, updates hover/pause
/// state, applies clicks (link or close button, plus Esc for the newest), and
/// removes toasts that were closed or ran out of time.
pub fn show_toast_layer(
    ctx: &egui::Context,
    toasts: &mut Vec<Toast>,
    esc: bool,
) -> ToastLayer {
    let mut layer = ToastLayer::default();
    if toasts.is_empty() {
        return layer;
    }
    let theme = *theme::active();
    let now = Instant::now();
    let pointer = ctx.input(|i| i.pointer.hover_pos());
    for toast in toasts.iter_mut() {
        let hover = match (pointer, toast.last_rect) {
            (Some(p), Some(r)) => r.contains(p),
            _ => false,
        };
        toast.tick(now, hover);
    }
    toasts.retain(|t| !t.expired());
    if toasts.is_empty() {
        return layer;
    }
    let wrap = TOAST_MAX_WIDTH - TOAST_PAD * 2.0 - TOAST_CLOSE - space::S;
    let natural_text = toasts
        .iter()
        .map(|t| {
            let color = toast_text_color(t, &theme);
            let mut job = egui::text::LayoutJob::single_section(
                t.text.clone(),
                egui::TextFormat {
                    font_id: FontId::proportional(12.0),
                    color,
                    ..Default::default()
                },
            );
            job.wrap.max_width = wrap;
            ctx.fonts_mut(|f| f.layout_job(job)).size().x
        })
        .fold(0.0, f32::max);
    let card_width = (natural_text + TOAST_PAD * 2.0 + TOAST_CLOSE + space::S)
        .clamp(TOAST_MIN_WIDTH, TOAST_MAX_WIDTH);
    let mut dismiss: Option<usize> = None;
    let mut open_url: Option<String> = None;
    let area = egui::Area::new(Id::unique("toasts"))
        .order(crate::ui::MODAL_ORDER)
        .anchor(
            egui::Align2::RIGHT_BOTTOM,
            vec2(-space::XL, -(space::STATUSBAR + space::M)),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = TOAST_GAP;
            for (i, toast) in toasts.iter_mut().enumerate() {
                let color = toast_text_color(toast, &theme);
                let galley = toast_galley(ui, toast, color, wrap);
                let height = (galley.size().y + TOAST_PAD * 2.0).max(40.0);
                let (rect, _) = ui.allocate_exact_size(vec2(card_width, height), Sense::hover());
                layer.rects.push(rect);
                let is_hovered = pointer.map_or(false, |p| rect.contains(p));
                toast.hovered = is_hovered;
                toast.last_rect = Some(rect);
                ui.set_opacity(if is_hovered { 1.0 } else { toast.opacity(now) });
                let radius = CornerRadius::same(space::RADIUS_M + 2);
                let painter = ui.painter();
                painter.add(
                    egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(150),
                    }
                    .as_shape(rect, radius),
                );
                painter.rect(
                    rect,
                    radius,
                    theme.surface_hi,
                    Stroke::new(
                        1.0,
                        if toast.error {
                            theme.red.gamma_multiply(0.7)
                        } else {
                            theme.border_strong
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                painter.galley(
                    egui::pos2(
                        rect.left() + TOAST_PAD,
                        rect.center().y - galley.size().y / 2.0,
                    ),
                    galley,
                    color,
                );
                let track_left = rect.left() + 6.0;
                let track_right = rect.right() - 6.0;
                let bar_rect = egui::Rect::from_min_max(
                    egui::pos2(track_left, rect.bottom() - TOAST_BAR - 1.0),
                    egui::pos2(
                        track_left + (track_right - track_left) * toast.progress(),
                        rect.bottom() - 1.0,
                    ),
                );
                let bar_color = if toast.error {
                    theme.red
                } else {
                    theme.accent
                };
                painter.rect_filled(bar_rect, CornerRadius::same(1), bar_color);
                if let Some(url) = &toast.url {
                    let text_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + TOAST_PAD, rect.top()),
                        egui::pos2(
                            rect.right() - TOAST_PAD - TOAST_CLOSE - space::S,
                            rect.bottom(),
                        ),
                    );
                    let link = ui.interact(
                        text_rect,
                        Id::unique(("toast-link", i)),
                        Sense::click(),
                    );
                    if link.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if link.clicked() {
                        open_url = Some(url.clone());
                    }
                }
                let close_rect = egui::Rect::from_center_size(
                    egui::pos2(
                        rect.right() - TOAST_PAD - TOAST_CLOSE / 2.0 + 4.0,
                        rect.center().y,
                    ),
                    Vec2::splat(TOAST_CLOSE),
                );
                let close =
                    ui.interact(close_rect, Id::unique(("toast-close", i)), Sense::click());
                let close_color = if close.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        close_rect,
                        CornerRadius::same(space::RADIUS_S),
                        Color32::from_white_alpha(12),
                    );
                    theme.text
                } else {
                    theme.text_dim
                };
                crate::icons::paint(
                    ui.painter(),
                    close_rect.shrink(5.0),
                    crate::icons::Icon::Close,
                    close_color,
                    1.4,
                );
                if close.clicked() {
                    dismiss = Some(i);
                }
            }
        });
    ctx.move_to_top(area.response.layer_id);
    if esc && dismiss.is_none() {
        dismiss = Some(toasts.len() - 1);
    }
    if let Some(i) = dismiss {
        if i < toasts.len() {
            toasts.remove(i);
        }
    }
    toasts.retain(|t| !t.expired());
    if !toasts.is_empty() {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    layer.open_url = open_url;
    layer
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoldAction {
    Here,
    UnfoldHere,
    All,
    UnfoldAll,
    Level(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptKind {
    Rename,
    Delete,
}

struct FsPrompt {
    kind: PromptKind,
    target: PathBuf,
    value: String,
}

/// What closing a tab does: prompt when the buffer differs from disk, or close
/// straight away when there is nothing to lose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseDecision {
    Confirm,
    CloseNow,
}

fn close_decision(buffer: &Buffer) -> CloseDecision {
    if buffer.dirty {
        CloseDecision::Confirm
    } else {
        CloseDecision::CloseNow
    }
}

/// Draw one tab's close control. The X is always hit-testable, so a dirty tab
/// can still be closed; while the buffer is dirty and the pointer is not on the
/// button, the unsaved dot takes the X's place.
fn tab_close_control(ui: &mut Ui, idx: usize, rect: egui::Rect, dirty: bool) -> bool {
    let close_resp = ui.interact(rect, ui.scope_id().with(("tab-close", idx)), Sense::click());
    let hovered = close_resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(4),
            Color32::from_white_alpha(10),
        );
    }
    if dirty && !hovered {
        ui.painter()
            .circle_filled(rect.center(), 3.0, theme::active().accent);
    } else {
        icons::paint(
            ui.painter(),
            rect.shrink(5.0),
            Icon::Close,
            if hovered {
                theme::active().text
            } else {
                theme::active().text_faint
            },
            1.0,
        );
    }
    close_resp.clicked()
}

impl OxiApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let user_settings = Settings::load();
        let workspace_settings = WorkspaceSettings::load(
            user_settings
                .initial_folder()
                .as_deref()
                .filter(|folder| folder.is_dir()),
        );
        let settings = workspace_settings.apply(&user_settings);
        theme::install_fonts_for(&cc.egui_ctx, settings.font_family_key());
        if let Some(system) = cc.egui_ctx.system_theme() {
            theme::set_system_dark(system == egui::Theme::Dark);
        }
        theme::set_accent(settings.accent());
        theme::set_mode(settings.mode());
        crate::theme_import::apply_choice(settings.custom_theme());
        theme::apply_style(&cc.egui_ctx, settings.mono_size, settings.ui_scale);
        crate::clipboard::watch_paste(cc.egui_ctx.clone());
        crate::agent::kilo::cleanup_recorded_servers();
        let terminal_height = settings.terminal_height;
        let terminal_visible = settings.terminal_visible;
        let pending_recovery = crate::recovery::take_pending(
            settings.last_folder.as_deref().map(std::path::Path::new),
        );
        let (jobs_tx, jobs_rx) = channel();
        let (ev_tx, agent_rx) = channel();
        let notifier = crate::notify::Notifier::spawn();
        let agent_cmd = agent::spawn(ev_tx, notifier.sender());
        let app_dir = settings.initial_folder().map(|p| p.display().to_string());
        let agent_store = {
            let mut store = crate::agent::sessions::SessionStore::load();
            store.merge_titles(&settings.session_titles, &settings.pinned_sessions);
            store
        };
        let mut app = Self {
            settings_page: settings_view::Page::EditorFonts,
            updater: {
                let mut updater = crate::update::Updater::new();
                // A build left staged by the last session is ready to swap in:
                // offer the restart instead of fetching it all again.
                updater.adopt_staged();
                updater
            },
            update_checked: false,
            saved_toast_at: None,
            chord_at: None,
            tab_drag: None,
            mru: Vec::new(),
            last_active_path: None,
            switcher: palette::SwitcherState::default(),
            switcher_paths: Vec::new(),
            editor_rect: egui::Rect::NOTHING,
            split_drop: None,
            compare_pick: None,
            compare: crate::ui::diff_view::CompareState::default(),
            move_confirm: None,
            caret_dirty_at: None,
            zen: false,
            zen_saved: (true, true),
            fullscreen: false,
            want_fullscreen: None,
            autosave_at: None,
            pending_new_pane: 0,
            agent_store_dirty: false,
            agent_store_saved_at: Instant::now(),
            applied_font: settings.mono_size,
            applied_scale: settings.ui_scale,
            applied_font_family: settings.font_family_key().to_string(),
            sidebar_open: settings.sidebar_open,
            agent_open: settings.agent_open,
            sidebar_width: design::clamp_sidebar_width(settings.sidebar_width),
            agent_width: design::clamp_agent_width(settings.agent_width),
            settings,
            notifier,
            user_settings,
            workspace_settings,
            settings_scope: settings_view::Scope::default(),
            workspace: None,
            extra_roots: Vec::new(),
            index: Vec::new(),
            index_pending: false,
            ws_symbols: Vec::new(),
            ws_symbols_pending: false,
            symbol_index: crate::symbols::SymbolIndex::default(),
            symbol_index_root: None,
            references: palette::ReferencesUi::default(),
            reference_items: Vec::new(),
            jobs_tx,
            jobs_rx,
            open: Vec::new(),
            active: None,
            second: None,
            split_ratio: 0.5,
            open_on_right: false,
            want_second_focus: false,
            open_had_tabs: false,
            second_had_tabs: false,
            tree: TreeState::default(),
            sidebar_view: SidebarView::default(),
            search: SearchState::default(),
            git: crate::ui::git_view::GitUi::default(),
            creating: None,
            fs_prompt: None,
            add_model: None,
            agent: AgentData {
                store: agent_store,
                ..AgentData::default()
            },
            agent_ui: AgentUi {
                templates: crate::config::load_templates(),
                ..AgentUi::new()
            },
            agent_cmd,
            agent_rx,
            checkpoints: crate::checkpoints::Checkpoints::new(),
            pending_edits: crate::agent::pending::PendingEdits::new(),
            palette: PaletteState::default(),
            task_palette: crate::ui::task_palette::TaskPaletteState::default(),
            trash: crate::ui::trash_view::TrashState::default(),
            file_history: crate::ui::history_view::HistoryState::default(),
            snippet_palette: crate::snippets::SnippetPaletteState::default(),
            preview: crate::ui::preview_view::PreviewState::default(),
            ai_edit: crate::ai_edit::AiEdit::new(app_dir.clone()),
            ai_edit_idx: None,
            editor_anchor: None,
            lsp_fix_problem: None,
            settings_tab: SettingsTabState::default(),
            api_open: false,
            api: crate::api::Api::new(crate::api::store_path(None)),
            problems: Vec::new(),
            problems_open: false,
            diag_running: false,
            diag_rx: None,
            diag_pending: false,
            lint_problems: Vec::new(),
            lint_rx: None,
            lint_running: false,
            lsp: crate::lsp::LspManager::new(),
            lsp_problems: Vec::new(),
            lsp_hover: None,
            lsp_signature: None,
            lsp_quick_fix: None,
            lsp_rename_prompt: None,
            lsp_rename_pending: None,
            lsp_rename_preview: None,
            lsp_def_fallback: false,
            lsp_ref_fallback: false,
            lsp_toasted: Vec::new(),
            debug: crate::dap::DebugManager::new(),
            debug_open: false,
            debug_ui: crate::ui::debug_view::DebugUi::default(),
            tests_open: false,
            test_run: None,
            test_settled: true,
            test_tree: None,
            test_tree_root: None,
            test_filter: String::new(),
            test_collapsed: std::collections::HashSet::new(),
            test_watch: false,
            test_watch_ctl: crate::test_runner::WatchController::default(),
            test_last_target: None,
            window_focused: true,
            attention: false,
            closed_tabs: editor_view::ClosedTabs::default(),
            last_watch: Instant::now(),
            last_recovery: Instant::now(),
            pending_recovery,
            goto: None,
            rename_session: None,
            rename_focus: false,
            terminal: crate::ui::terminal_view::TerminalUi::new(terminal_height),
            toasts: Vec::new(),
            close_confirm: None,
            large_file_confirm: None,
            pending_discard: None,
            diff_view: None,
            diff_ui: crate::ui::git_view::DiffUi::default(),
            inline_changes: true,
            inline_key: None,
            blame_key: None,
            blame_lines: std::collections::HashMap::new(),
            blame: None,
            title: String::new(),
            started: Instant::now(),
            pending_session_focus: false,
            fitted_window: false,
            drag_edge: None,
            history: NavHistory::default(),
            nav_moving: false,
            restore_drag: false,
            shown_tab: None,
            want_editor_focus: false,
            last_agent_rect: egui::Rect::NOTHING,
            last_sidebar_rect: egui::Rect::NOTHING,
            last_terminal_rect: egui::Rect::NOTHING,
        };

        // A path on the command line (`oxicode .`, `oxicode folder`,
        // `oxicode file:line`) replaces whatever the last session had open;
        // `--new` starts clean without a path. A file association launch lands
        // here too, so the associated file opens even if a session exists.
        let launch = match crate::cli::parse_args(std::env::args().skip(1)) {
            crate::cli::Launch::Editor(opts) => opts,
            _ => crate::cli::LaunchOptions::default(),
        };
        crate::config::set_file_associations(&app.settings.file_associations);
        let from_cli = launch.target.is_some();
        let fresh = launch.new_window || from_cli;
        let session = if !fresh && app.settings.restore_session {
            crate::config::Session::load()
        } else {
            crate::config::Session::default()
        };
        let mut restore_roots = match &launch.target {
            Some(target) => target.workspace_root().into_iter().collect(),
            None => session.root_paths(),
        };
        if restore_roots.is_empty() {
            if let Some(folder) = app.settings.initial_folder() {
                restore_roots.push(folder);
            }
        }
        if terminal_visible {
            let cwd = restore_roots
                .first()
                .cloned()
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default();
            app.terminal.open(&cwd);
        }
        if !restore_roots.is_empty() {
            let restore_keys: Vec<String> = restore_roots
                .iter()
                .map(|r| r.to_string_lossy().to_string())
                .collect();
            app.set_workspace_roots(restore_roots, false);
            if let Some(ws) = app.workspace.clone() {
                // The session file is written on every exit; older installs
                // only have the tab list the settings file used to keep.
                let session_matches = !fresh
                    && app.settings.restore_session
                    && if !session.roots.is_empty() {
                        session.roots == restore_keys
                    } else {
                        session
                            .folder
                            .as_deref()
                            .is_some_and(|folder| std::path::Path::new(folder) == ws.as_path())
                    };
                let (files, active, cursor, split_open, split_file, pinned) =
                    if fresh || !app.settings.restore_session {
                        (Vec::new(), None, None, false, None, Vec::new())
                    } else if session_matches {
                        (
                            session.open_files.clone(),
                            session.active_file.clone(),
                            session.cursor,
                            session.split_open,
                            session.split_file.clone(),
                            session.pinned_tabs.clone(),
                        )
                    } else {
                        (
                            app.settings.open_files.clone(),
                            app.settings.active_file.clone(),
                            None,
                            app.settings.split_open,
                            app.settings.split_file.clone(),
                            Vec::new(),
                        )
                    };
                for rel in files {
                    if let Some(path) = app.resolve_workspace_path(&rel) {
                        if path.is_file() {
                            app.open_file(path, None, None);
                            if pinned.contains(&rel) {
                                if let Some(idx) = app.active {
                                    app.open[idx].pinned = true;
                                    app.open[idx].preview = false;
                                }
                            }
                        }
                    }
                }
                editor_view::sort_pins(&mut app.open, &mut app.active);
                if let Some(rel) = active {
                    if let Some(path) = app.resolve_workspace_path(&rel) {
                        if let Some(i) = app
                            .open
                            .iter()
                            .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
                        {
                            app.active = Some(i);
                            if let Some(cursor) = cursor {
                                if cursor.line > 0 {
                                    app.goto(i, cursor.line, cursor.col.max(1));
                                }
                            }
                        }
                    }
                }
                if split_open {
                    if let Some(rel) = split_file {
                        if let Some(path) = app.resolve_workspace_path(&rel) {
                            if path.is_file()
                                && app
                                    .open
                                    .iter()
                                    .all(|f| f.buffer.path.as_deref() != Some(path.as_path()))
                            {
                                app.open_file_second(path);
                            }
                        }
                    }
                }
            }
        }
        if let Some(crate::cli::OpenTarget::File { path, line, col }) = &launch.target {
            if path.is_file() {
                app.open_file(path.clone(), *line, *col);
            }
        }
        app
    }

    fn toggle_word_wrap(&mut self) {
        self.settings.word_wrap = !self.settings.word_wrap;
        self.save_user_settings();
        self.toast(
            if self.settings.word_wrap {
                "Word wrap on"
            } else {
                "Word wrap off"
            },
            false,
        );
    }

    fn toggle_minimap(&mut self) {
        self.settings.minimap = !self.settings.minimap;
        self.save_user_settings();
        self.toast(
            if self.settings.minimap {
                "Minimap on"
            } else {
                "Minimap off"
            },
            false,
        );
    }

    fn toggle_problems(&mut self) {
        self.problems_open = !self.problems_open;
        if self.problems_open {
            self.diag_pending = true;
        }
    }

    /// Start a checker run when one is owed, and pick up its report.
    fn poll_diagnostics(&mut self) {
        if let Some(rx) = &self.diag_rx {
            if let Ok(found) = rx.try_recv() {
                self.problems = found;
                self.diag_rx = None;
                self.diag_running = false;
            }
            return;
        }
        if self.diag_pending && !self.diag_running {
            self.diag_pending = false;
            if let Some(ws) = self.workspace.clone() {
                if crate::diagnostics::checker_for(&ws).is_some() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.diag_rx = Some(rx);
                    self.diag_running = true;
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::diagnostics::run(&ws));
                    });
                }
            }
        }
    }

    fn toggle_tests(&mut self) {
        self.tests_open = !self.tests_open;
        if self.tests_open {
            self.refresh_test_tree();
        }
    }

    /// Rebuild the cached workspace test tree from the current folder.
    fn refresh_test_tree(&mut self) {
        let Some(root) = self.workspace.clone() else {
            self.test_tree = None;
            self.test_tree_root = None;
            return;
        };
        self.test_tree = Some(crate::test_runner::discover_tree(&root));
        self.test_tree_root = Some(root);
    }

    fn stop_tests(&mut self) {
        self.test_watch = false;
        self.test_watch_ctl.clear();
        if let Some(run) = &self.test_run {
            if !run.is_done() {
                run.stop();
            }
        }
    }

    /// Spawn a test command with a fresh run snapshot; `file`/`line` let the
    /// settled run paint the gutter marks.
    fn launch_test(
        &mut self,
        ctx: &egui::Context,
        spec: crate::test_runner::CommandSpec,
        label: String,
        file: Option<PathBuf>,
        line: Option<usize>,
    ) {
        if let Some(prev) = &self.test_run {
            if !prev.is_done() {
                prev.stop();
            }
        }
        let repaint_ctx = ctx.clone();
        let repaint: std::sync::Arc<dyn Fn() + Send + Sync> =
            std::sync::Arc::new(move || repaint_ctx.request_repaint());
        self.test_run = Some(crate::test_runner::TestRun::start(
            spec,
            label,
            file,
            line,
            Some(repaint),
        ));
        self.test_settled = false;
        self.tests_open = true;
    }

    /// Run a test, a file's tests or the whole workspace from the explorer.
    fn start_test_request(
        &mut self,
        ctx: &egui::Context,
        request: crate::ui::tests_view::TestRequest,
    ) {
        use crate::ui::tests_view::TestRequest;
        match request {
            TestRequest::Test { path, name, line } => {
                let Some((root, framework)) = crate::test_runner::detect_for_file(&path) else {
                    self.toast("No test runner found for this file", true);
                    return;
                };
                let spec =
                    crate::test_runner::build_command(framework, &root, Some(&path), Some(&name));
                crate::test_runner::set_mark(&path, line, crate::test_runner::MarkState::Running);
                self.test_last_target = Some(TestTarget {
                    spec: spec.clone(),
                    label: name.clone(),
                    file: Some(path.clone()),
                    line: Some(line),
                });
                self.launch_test(ctx, spec, name, Some(path), Some(line));
            }
            TestRequest::File { path } => {
                let Some((root, framework)) = crate::test_runner::detect_for_file(&path) else {
                    self.toast("No test runner found for this file", true);
                    return;
                };
                let spec = crate::test_runner::build_file_command(framework, &root, &path);
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let lines: Vec<&str> = text.lines().collect();
                for tf in crate::test_runner::test_functions(&lines) {
                    crate::test_runner::set_mark(
                        &path,
                        tf.line,
                        crate::test_runner::MarkState::Running,
                    );
                }
                let rel = self
                    .test_tree
                    .as_ref()
                    .and_then(|tree| tree.files.iter().find(|f| f.path == path))
                    .map(|f| f.rel.clone())
                    .unwrap_or_else(|| {
                        path.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Tests".to_string())
                    });
                self.test_last_target = Some(TestTarget {
                    spec: spec.clone(),
                    label: rel.clone(),
                    file: Some(path.clone()),
                    line: None,
                });
                self.launch_test(ctx, spec, rel, Some(path), None);
            }
            TestRequest::All => {
                let Some(root) = self.workspace.clone() else {
                    self.toast("Open a folder to run tests", true);
                    return;
                };
                let framework = self
                    .test_tree
                    .as_ref()
                    .and_then(|tree| tree.framework())
                    .or_else(|| crate::test_runner::detect_root_framework(&root));
                let Some(framework) = framework else {
                    self.toast("No test runner found in this workspace", true);
                    return;
                };
                let spec = crate::test_runner::build_workspace_command(framework, &root);
                let label = "All tests".to_string();
                self.test_last_target = Some(TestTarget {
                    spec: spec.clone(),
                    label: label.clone(),
                    file: None,
                    line: None,
                });
                self.launch_test(ctx, spec, label, None, None);
            }
        }
    }

    /// Run the test function at `line` (0-based) of open file `idx`, or the
    /// whole suite when `line` is `None`. The run streams into the Tests panel.
    fn start_test_at_line(&mut self, ctx: &egui::Context, idx: usize, line: Option<usize>) {
        let Some(file) = self.open.get(idx) else {
            return;
        };
        let Some(path) = file.buffer.path.clone() else {
            self.toast("Save the file before running its tests", true);
            return;
        };
        let Some((root, framework)) = crate::test_runner::detect_for_file(&path) else {
            self.toast("No test runner found for this file", true);
            return;
        };
        let test = match line {
            Some(line) => {
                let lines: Vec<&str> = (0..self.open[idx].buffer.line_count())
                    .map(|i| self.open[idx].buffer.line(i))
                    .collect();
                crate::test_runner::test_at(&lines, line).filter(|t| t.line == line)
            }
            None => None,
        };
        if line.is_some() && test.is_none() {
            self.toast("No test function on that line", true);
            return;
        }
        if self.open[idx].buffer.dirty {
            self.save_tab(idx);
        }
        let spec = crate::test_runner::build_command(
            framework,
            &root,
            Some(&path),
            test.as_ref().map(|t| t.name.as_str()),
        );
        let label = test
            .as_ref()
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "All tests".to_string());
        let mark_line = test.as_ref().map(|t| t.line);
        if let Some(mark) = mark_line {
            crate::test_runner::set_mark(&path, mark, crate::test_runner::MarkState::Running);
        } else {
            crate::test_runner::clear_marks(&path);
        }
        self.test_last_target = Some(TestTarget {
            spec: spec.clone(),
            label: label.clone(),
            file: Some(path.clone()),
            line: mark_line,
        });
        self.launch_test(ctx, spec, label, Some(path), mark_line);
    }

    fn run_test_at_cursor(&mut self, ctx: &egui::Context) {
        let Some(idx) = self.active else {
            self.toast("Open a file with a test to run", true);
            return;
        };
        let caret = self.open[idx].buffer.cursor.line;
        self.start_test_at_line(ctx, idx, Some(caret));
    }

    fn run_all_tests(&mut self, ctx: &egui::Context) {
        let Some(idx) = self.active else {
            self.toast("Open a file to run its tests", true);
            return;
        };
        self.start_test_at_line(ctx, idx, None);
    }

    /// Settle the gutter marks and announce the outcome once a run finishes.
    fn poll_tests(&mut self) {
        if self.test_settled {
            return;
        }
        let Some(run) = &self.test_run else {
            return;
        };
        let snap = run.snapshot();
        if !snap.done {
            return;
        }
        self.test_settled = true;
        let label = run.label.clone();
        let state = if snap.success == Some(true) {
            crate::test_runner::MarkState::Passed
        } else {
            crate::test_runner::MarkState::Failed
        };
        match (run.file.clone(), run.line) {
            (Some(path), Some(line)) => crate::test_runner::set_mark(&path, line, state),
            (Some(path), None) => {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let lines: Vec<&str> = text.lines().collect();
                for tf in crate::test_runner::test_functions(&lines) {
                    let found = snap.results.iter().find(|(name, _)| {
                        name == &tf.name
                            || name.rsplit("::").next() == Some(tf.name.as_str())
                            || name.rsplit('.').next() == Some(tf.name.as_str())
                    });
                    if let Some((_, ok)) = found {
                        crate::test_runner::set_mark(
                            &path,
                            tf.line,
                            if *ok {
                                crate::test_runner::MarkState::Passed
                            } else {
                                crate::test_runner::MarkState::Failed
                            },
                        );
                    }
                }
            }
            _ => {}
        }
        if snap.success == Some(true) {
            self.toast(format!("Tests passed · {label}"), false);
        } else if snap.stopped {
            self.toast("Test run stopped", false);
        } else {
            self.toast(format!("Tests failed · {label}"), true);
        }
    }

    /// Show the terminal panel on the edge Settings chose: below the editor
    /// or docked to its right, resizing like the bottom panel either way.
    fn show_terminal_panel(&mut self, ui: &mut Ui) {
        let right = self
            .settings
            .terminal_position
            .eq_ignore_ascii_case("right");
        self.terminal.dock_right = right;
        self.terminal.integration = self.settings.terminal_integration;
        crate::terminal::set_integration_enabled(self.settings.terminal_integration);
        self.terminal.shell = self.settings.terminal_shell.clone();
        let frame = Frame::new()
            .fill(theme::active().panel)
            .inner_margin(Margin::ZERO);
        let resp = if right {
            let width = crate::ui::terminal_view::right_dock_width(
                ui.available_width(),
                self.terminal.side_width(),
            );
            self.terminal.width = width;
            egui::Panel::right("terminal-shell")
                .resizable(false)
                .default_size(width)
                .min_size(width)
                .max_size(width)
                .frame(frame)
                .show(ui, |ui| self.terminal_panel_ui(ui))
        } else {
            let term_h = crate::ui::terminal_view::bottom_dock_height(
                ui.available_height(),
                self.terminal.height,
            );
            self.terminal.height = term_h;
            egui::Panel::bottom("terminal-shell")
                .resizable(false)
                .default_size(term_h)
                .min_size(term_h)
                .max_size(term_h)
                .frame(frame)
                .show(ui, |ui| self.terminal_panel_ui(ui))
        };
        self.last_terminal_rect = resp.response.rect;
        self.settings.terminal_height = self.terminal.height;
        self.settings.terminal_visible = self.terminal.visible;
    }

    fn terminal_panel_ui(&mut self, ui: &mut Ui) {
        let outcome = crate::ui::terminal_view::show(ui, &mut self.terminal, theme::active());
        if outcome.split_toggle {
            let cwd = self
                .workspace
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            self.terminal.toggle_split(&cwd);
        }
        if outcome.clear {
            self.terminal.clear_active();
        }
        if let Some(target) = outcome.open_link {
            let mut bases = Vec::new();
            if let Some(term) = self.terminal.active_term() {
                bases.push(term.cwd.clone());
            }
            if let Some(ws) = self.workspace.clone() {
                bases.push(ws);
            }
            self.open_link_target(&target, &bases);
        }
        if let Some(idx) = outcome.select_tab {
            self.terminal.select(idx);
        }
        if let Some(idx) = outcome.close_tab {
            self.terminal.close_tab(idx);
        }
        if outcome.new_tab {
            let cwd = self.workspace_cwd();
            self.terminal.new_tab(&cwd);
        }
        if outcome.run_task {
            self.open_task_palette();
        }
        if outcome.show_problems {
            self.problems_open = true;
            self.diag_pending = true;
        }
        if outcome.run_last {
            self.terminal.reset_prompt_jump();
            self.terminal.run_last();
        }
        if outcome.toggle_size {
            if self.terminal.dock_right {
                self.terminal.width = if self.terminal.width > 560.0 {
                    420.0
                } else {
                    640.0
                };
            } else {
                self.terminal.height = if self.terminal.height > 300.0 {
                    200.0
                } else {
                    380.0
                };
                self.settings.terminal_height = self.terminal.height;
            }
        }
        if outcome.resize_delta.abs() > f32::EPSILON {
            self.terminal.height =
                (self.terminal.height + outcome.resize_delta).clamp(150.0, 420.0);
            self.settings.terminal_height = self.terminal.height;
        }
        if outcome.restart {
            let cwd = self
                .workspace
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            self.terminal.restart(&cwd);
        }
        if outcome.close {
            self.terminal.close();
        }
    }

    fn toggle_terminal(&mut self) {
        if self.terminal.visible {
            self.terminal.close();
        } else {
            let cwd = self
                .workspace
                .clone()
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default();
            self.terminal.open(&cwd);
        }
        self.settings.terminal_visible = self.terminal.visible;
    }

    /// Show or hide the terminal's second pane.
    fn toggle_terminal_split(&mut self) {
        if !self.terminal.visible {
            self.toggle_terminal();
        }
        let cwd = self.workspace_cwd();
        self.terminal.toggle_split(&cwd);
        self.settings.terminal_visible = self.terminal.visible;
    }

    /// Open `.oxicode/tasks.json` (creating a starter file when absent).
    fn open_tasks_json(&mut self) {
        let Some(root) = self.workspace.clone() else {
            self.toast("Open a folder first to add workspace tasks", true);
            return;
        };
        let path = crate::tasks::tasks_json_target(&root);
        if !path.is_file() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let template = "{\n  \"version\": \"2.0.0\",\n  \"tasks\": [\n    {\n      \"label\": \"Example task\",\n      \"type\": \"shell\",\n      \"command\": \"echo hello\",\n      \"args\": [],\n      \"options\": { \"cwd\": \".\" }\n    }\n  ]\n}\n";
            let _ = std::fs::write(&path, template);
        }
        self.open_file(path, None, None);
    }

    /// Open the user's `settings.json` in an editor tab, writing the current
    /// settings to it first when the file does not exist yet.
    fn open_settings_json(&mut self) {
        let path = crate::workspace_settings::user_settings_path();
        if !path.is_file() {
            self.save_user_settings();
        }
        if !path.is_file() {
            let _ = crate::workspace_settings::write_settings_file(&path, &self.user_settings);
        }
        self.settings_tab.show_file();
        self.open_file(path, None, None);
    }

    /// Open the workspace's `.oxicode/settings.json` in an editor tab,
    /// creating it with `{}` when it is missing.
    fn open_workspace_settings_json(&mut self) {
        let Some(root) = self.workspace.clone() else {
            self.toast("Open a folder first to add workspace settings", true);
            return;
        };
        let path = crate::workspace_settings::workspace_settings_path(&root);
        if let Err(e) = crate::workspace_settings::ensure_workspace_settings_file(&path) {
            self.toast(format!("Could not create workspace settings: {e}"), true);
            return;
        }
        self.settings_tab.show_file();
        self.open_file(path, None, None);
    }

    /// After an editor save, reload live settings when the saved file was
    /// `settings.json` or a workspace's `.oxicode/settings.json`. Invalid
    /// JSON keeps the last good settings and reports where parsing failed.
    fn reload_saved_settings_file(&mut self, path: &Path, text: &str) {
        if crate::workspace_settings::is_user_settings_path(path) {
            match crate::workspace_settings::parse_settings(text) {
                Ok(parsed) => {
                    self.user_settings = parsed;
                    self.refresh_settings();
                    self.apply_reloaded_settings();
                    self.toast("Settings reloaded", false);
                }
                Err(err) => self.toast(
                    format!(
                        "{} — keeping last good settings",
                        err.describe("settings.json")
                    ),
                    true,
                ),
            }
        } else if crate::workspace_settings::is_workspace_settings_path(path, &self.roots()) {
            match crate::workspace_settings::validate_workspace_json(text) {
                Ok(_) => {
                    self.workspace_settings = WorkspaceSettings::load(self.workspace.as_deref());
                    self.refresh_settings();
                    self.apply_reloaded_settings();
                    self.toast("Workspace settings reloaded", false);
                }
                Err(err) => self.toast(
                    format!(
                        "{} — keeping last good settings",
                        err.describe(".oxicode/settings.json")
                    ),
                    true,
                ),
            }
        }
    }

    fn apply_reloaded_settings(&mut self) {
        crate::theme::set_accent(self.settings.accent());
        crate::theme::set_mode(self.settings.mode());
        crate::config::set_file_associations(&self.settings.file_associations);
        self.index.clear();
        self.index_pending = false;
        self.ws_symbols_pending = false;
        self.symbol_index_root = None;
        if self.workspace.is_some() {
            self.tree.invalidate();
            self.ensure_index();
            self.ensure_workspace_symbols();
        }
    }

    /// Pick a VS Code theme JSON, copy it into the config themes folder and
    /// switch to it at once.
    fn import_theme_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import VS Code color theme")
            .add_filter("VS Code theme", &["json", "jsonc"])
            .pick_file()
        else {
            return;
        };
        match crate::theme_import::import_file(&crate::config::Settings::themes_dir(), &path) {
            Ok(imported) => {
                self.apply_user_theme(ctx, Some(&imported.key), None);
                self.toast(format!("Imported theme “{}”", imported.name), false);
            }
            Err(err) => self.toast(format!("Theme import failed: {err}"), true),
        }
    }

    /// Persist a colour-theme pick from the palette or the settings view and
    /// repaint with it immediately.
    fn apply_user_theme(
        &mut self,
        ctx: &egui::Context,
        custom: Option<&str>,
        mode: Option<crate::theme::Mode>,
    ) {
        if let Some(mode) = mode {
            self.settings.set_mode(mode);
            self.user_settings.set_mode(mode);
        }
        self.settings.set_custom_theme(custom);
        self.user_settings.set_custom_theme(custom);
        self.save_user_settings();
        crate::theme::set_accent(self.settings.accent());
        crate::theme::set_mode(self.settings.mode());
        crate::theme_import::apply_choice(self.settings.custom_theme());
        crate::theme::apply_style(ctx, self.settings.mono_size, self.settings.ui_scale);
        self.saved_toast_at = Some(Instant::now());
    }

    fn select_theme(&mut self, choice: palette::ThemeChoice, ctx: &egui::Context) {
        match choice {
            palette::ThemeChoice::Builtin(mode) => {
                self.apply_user_theme(ctx, None, Some(mode));
                self.toast(format!("Color theme: {}", mode.label()), false);
            }
            palette::ThemeChoice::Imported(key) => {
                let found =
                    crate::theme_import::load_in(&crate::config::Settings::themes_dir(), &key);
                match found {
                    Some(imported) => {
                        self.apply_user_theme(ctx, Some(&imported.key), None);
                        self.toast(format!("Color theme: {}", imported.name), false);
                    }
                    None => self.toast(
                        "That imported theme is no longer in the themes folder",
                        true,
                    ),
                }
            }
        }
    }

    /// Open the Run Task picker, rescanning the workspace for tasks.
    fn open_task_palette(&mut self) {
        let root = self.workspace.clone();
        self.task_palette.open_for(root.as_deref());
    }

    /// Open the Insert Snippet palette for the active file's language.
    fn open_snippet_palette(&mut self) {
        let lang = self
            .active
            .and_then(|idx| self.open.get(idx))
            .map(|file| file.buffer.lang)
            .unwrap_or(crate::lang::Lang::Plain);
        self.snippet_palette.open_for(lang);
    }

    /// Run a detected task in a fresh terminal tab at the workspace root (or
    /// the task's own `options.cwd`).
    fn run_task(&mut self, task: crate::tasks::Task) {
        let root = self
            .workspace
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let cwd = match task.cwd.as_deref() {
            Some(rel) if !rel.trim().is_empty() => {
                let candidate = PathBuf::from(rel);
                if candidate.is_absolute() {
                    candidate
                } else {
                    root.join(candidate)
                }
            }
            _ => root,
        };
        let reuse = self.settings.reuse_task_terminals;
        if self
            .terminal
            .open_task_reuse(&cwd, &task.label, &task.command, reuse)
        {
            self.settings.terminal_visible = true;
            self.terminal.poll_tasks();
        } else {
            self.toast("Could not start a shell for the task", true);
        }
    }

    fn workspace_cwd(&self) -> PathBuf {
        self.workspace
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
    }

    fn refresh_git(&mut self) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        self.git.status = crate::git::status(&root);
        self.git.info = crate::git::info(&root);
        if self.git.last_refresh.is_none() {
            crate::agent::kilo::cleanup_stale_servers(&root);
        }
        self.git.last_refresh = Some(Instant::now());
    }

    fn git_action(&mut self, action: impl FnOnce(&std::path::Path) -> Result<(), String>) -> bool {
        let Some(root) = self.workspace.clone() else {
            return false;
        };
        match action(&root) {
            Ok(()) => {
                self.refresh_git();
                true
            }
            Err(err) => {
                self.toast(err, true);
                false
            }
        }
    }

    fn git_action_msg(
        &mut self,
        action: impl FnOnce(&std::path::Path) -> Result<String, String>,
        ok_label: &str,
    ) -> bool {
        let Some(root) = self.workspace.clone() else {
            return false;
        };
        match action(&root) {
            Ok(_) => {
                self.toast(ok_label.to_string(), false);
                self.refresh_git();
                true
            }
            Err(err) => {
                self.toast(err, true);
                false
            }
        }
    }

    fn poll_recovery(&mut self) {
        if self.last_recovery.elapsed() < Duration::from_secs(15) {
            return;
        }
        self.last_recovery = Instant::now();
        self.refresh_recovery();
    }

    fn refresh_recovery(&mut self) {
        let Some(ws) = self.workspace.clone() else {
            return;
        };
        let files: Vec<(std::path::PathBuf, String)> = self
            .open
            .iter()
            .filter(|f| f.buffer.dirty)
            .filter_map(|f| f.buffer.path.clone().map(|p| (p, f.buffer.text())))
            .collect();
        if files.is_empty() {
            crate::recovery::clear();
        } else {
            crate::recovery::save(&ws, &files);
        }
    }

    fn apply_recovery(&mut self) {
        if self.pending_recovery.is_empty() || self.workspace.is_none() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_recovery);
        let mut restored = 0usize;
        for (path, text) in pending {
            self.open_file(path.clone(), None, None);
            if let Some(idx) = self
                .open
                .iter()
                .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
            {
                if self.open[idx].buffer.text() != text {
                    self.open[idx].buffer.restore_unsaved(&text);
                    restored += 1;
                }
            }
        }
        if restored > 0 {
            self.toast(
                format!(
                    "Recovered {restored} unsaved file{}",
                    if restored == 1 { "" } else { "s" }
                ),
                false,
            );
        }
    }

    fn poll_disk(&mut self) {
        if self.last_watch.elapsed() < Duration::from_millis(2000) {
            return;
        }
        self.last_watch = Instant::now();
        for idx in 0..self.open.len() {
            let Some(path) = self.open[idx].buffer.path.clone() else {
                continue;
            };
            let Ok(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                continue;
            };
            if self.open[idx].disk_mtime.is_some_and(|m| m == mtime) {
                continue;
            }
            let first_seen = self.open[idx].disk_mtime.is_none();
            self.open[idx].disk_mtime = Some(mtime);
            if first_seen {
                continue;
            }
            if self.open[idx].buffer.dirty {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.toast(format!("{name} changed on disk — keep or reload"), false);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                self.open[idx].buffer.reload(&text);
            }
        }
    }

    fn export_chat(&mut self) {
        if self.agent.messages.is_empty() {
            self.toast("Nothing to export yet", false);
            return;
        }
        let title = self
            .agent
            .active_title()
            .filter(|t| !t.is_empty())
            .unwrap_or("OxiCode chat")
            .to_string();
        let mut body = format!(
            "# {title}

_Exported from OxiCode_
"
        );
        for msg in &self.agent.messages {
            let who = if msg.is_user() {
                "You"
            } else if msg.is_assistant() {
                "OxiCode"
            } else {
                continue;
            };
            let text = msg.plain_text();
            if text.trim().is_empty() {
                continue;
            }
            body.push_str(&format!(
                "
## {who}

{text}
"
            ));
        }
        let slug: String = title
            .chars()
            .map(|c| {
                if c.is_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let slug = slug.trim_matches('-').to_string();
        let slug = if slug.is_empty() {
            "chat".to_string()
        } else {
            slug
        };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dir = self
            .workspace
            .clone()
            .or_else(|| Some(crate::config::Settings::dir()));
        let Some(dir) = dir else {
            self.toast("No folder available to export into", true);
            return;
        };
        let path = dir.join(format!("{slug}-{stamp}.md"));
        match crate::fs_ops::write_text(&path, &body) {
            Ok(()) => {
                let shown = crate::util::display_path(&path, self.workspace.as_deref());
                self.toast(format!("Exported conversation to {shown}"), false);
            }
            Err(e) => self.toast(format!("Export failed: {e}"), true),
        }
    }

    fn wants_notification(&self) -> bool {
        self.settings.notifications
            && (!self.settings.notify_only_unfocused || !self.window_focused)
    }

    /// Hand the notifier thread the current choices and focus state.
    fn sync_notifications(&self) {
        self.notifier.set(crate::notify::Prefs {
            enabled: self.settings.notifications,
            sounds: self.settings.notification_sound,
            only_unfocused: self.settings.notify_only_unfocused,
            focused: self.window_focused,
            volume: self.sound_volume(),
            complete: self.settings.sound_complete.clone(),
            approval: self.settings.sound_approval.clone(),
            error: self.settings.sound_error.clone(),
            alert: self.settings.sound_alert.clone(),
        });
    }

    /// The volume each notification is played at, or the default 80 %.
    fn sound_volume(&self) -> f32 {
        self.settings.sound_volume.unwrap_or(0.8).clamp(0.0, 1.0)
    }

    fn ping_window(&mut self) {
        if !self.window_focused {
            self.attention = true;
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.push_toast(text.into(), error, None);
    }

    /// Toast whose text is a link: clicking it opens `url` in the browser.
    fn toast_link(&mut self, text: impl Into<String>, url: impl Into<String>) {
        self.push_toast(text.into(), false, Some(url.into()));
    }

    fn push_toast(&mut self, mut text: String, error: bool, url: Option<String>) {
        let mut lines: Vec<&str> = text.lines().take(4).collect();
        if text.lines().count() > 4 {
            lines.push("…");
        }
        text = lines.join("\n");
        if text.chars().count() > 320 {
            let cut: String = text.chars().take(317).collect();
            text = format!("{cut}…");
        }
        let now = Instant::now();
        if let Some(last) = self.toasts.last_mut() {
            if last.text == text
                && last.error == error
                && last.url == url
                && last.age(now) < Duration::from_millis(400)
            {
                last.refresh(now);
                return;
            }
        }
        self.toasts.push(Toast::new(text, error, url, now));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    /// Drop queued red sign-in failure toasts from the current attempt.
    fn drop_signin_failure_toasts(&mut self) {
        self.toasts
            .retain(|t| !(t.error && t.text.starts_with("Sign-in failed")));
    }

    /// An account status check reported signed in by another path (profile
    /// refresh, kernel ready): clear stale sign-in error state and close the
    /// card instead of leaving a failure on screen.
    fn clear_stale_signin_error(&mut self) {
        let had_failure = self.agent.signin.has_failed();
        let was_waiting = self.agent.signin.is_waiting();
        self.agent.signin.confirm_signed_in();
        if had_failure {
            self.drop_signin_failure_toasts();
        }
        if was_waiting {
            self.toast("Signed in to Kilo Code", false);
        }
    }

    fn workspace_name(&self) -> String {
        self.workspace
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "No folder".to_string())
    }

    /// Every root folder of the open workspace, first root first.
    fn roots(&self) -> Vec<PathBuf> {
        self.workspace
            .iter()
            .cloned()
            .chain(self.extra_roots.iter().cloned())
            .collect()
    }

    /// Resolve a session, quick-open or symbol path: absolute paths as-is,
    /// relative ones against the first root that holds the file.
    fn resolve_workspace_path(&self, rel: &str) -> Option<PathBuf> {
        let path = PathBuf::from(rel);
        if path.is_absolute() {
            return Some(path);
        }
        let roots = self.roots();
        for root in &roots {
            let candidate = root.join(rel);
            if candidate.exists() {
                return Some(candidate);
            }
        }
        roots.first().map(|root| root.join(rel))
    }

    /// The workspace root that contains `path`, for fs operations that need
    /// one (create, duplicate, move, compare).
    fn root_of(&self, path: &std::path::Path) -> Option<PathBuf> {
        self.roots()
            .into_iter()
            .find(|root| path.starts_with(root))
            .or_else(|| self.workspace.clone())
    }

    fn current_tab_keys(&self) -> (Vec<String>, Option<String>) {
        let files = self
            .open
            .iter()
            .filter_map(|f| f.buffer.path.as_ref())
            .map(|p| self.rel_key(p))
            .collect();
        let active = self
            .active
            .and_then(|i| self.open.get(i))
            .and_then(|f| f.buffer.path.as_ref())
            .map(|p| self.rel_key(p));
        (files, active)
    }

    /// Keep the open tabs with the current workspace's recent entry before
    /// switching away from it.
    fn stash_current_workspace_tabs(&mut self) {
        let roots = self.roots();
        if roots.is_empty() {
            return;
        }
        let (files, active) = self.current_tab_keys();
        self.settings.stash_workspace_tabs(&roots, files, active);
    }

    /// Put the current workspace (roots + open tabs) at the front of the MRU.
    fn remember_current_workspace(&mut self) {
        let roots = self.roots();
        if roots.is_empty() {
            return;
        }
        let (files, active) = self.current_tab_keys();
        let mut entry = crate::config::RecentWorkspace::from_roots(&roots);
        entry.open_files = files;
        entry.active_file = active;
        self.settings.remember_workspace(entry);
        self.save_user_settings();
    }

    fn set_workspace(&mut self, root: PathBuf, remember: bool) {
        self.set_workspace_roots(vec![root], remember);
    }

    fn set_workspace_roots(&mut self, roots: Vec<PathBuf>, remember: bool) {
        let mut dedup: Vec<PathBuf> = Vec::new();
        for root in roots {
            if root.is_dir() && !dedup.iter().any(|r| r == &root) {
                dedup.push(root);
            }
        }
        let Some(root) = dedup.first().cloned() else {
            return;
        };
        if remember {
            self.stash_current_workspace_tabs();
        }
        self.extra_roots = dedup.iter().skip(1).cloned().collect();
        self.workspace = Some(root.clone());
        crate::logging::info(format!(
            "Workspace opened: {} ({} roots)",
            root.display(),
            dedup.len()
        ));
        self.open.clear();
        self.active = None;
        self.tree = TreeState::default();
        self.index.clear();
        self.ws_symbols.clear();
        self.ws_symbols_pending = false;
        self.symbol_index = crate::symbols::SymbolIndex::default();
        self.symbol_index_root = None;
        self.references.open = false;
        self.reference_items.clear();
        self.search = SearchState::default();
        self.git = crate::ui::git_view::GitUi::default();
        self.diff_ui = crate::ui::git_view::DiffUi::default();
        self.inline_key = None;
        self.blame_key = None;
        self.blame_lines.clear();
        self.blame = None;
        self.lsp.shutdown();
        self.lsp.set_root(&root);
        self.debug.shutdown();
        self.lsp_problems.clear();
        self.lsp_hover = None;
        self.lsp_signature = None;
        self.lsp_quick_fix = None;
        self.lsp_rename_prompt = None;
        self.lsp_rename_pending = None;
        self.lsp_rename_preview = None;
        self.lsp_toasted.clear();
        self.test_tree = None;
        self.test_tree_root = None;
        self.test_filter.clear();
        self.test_collapsed.clear();
        self.test_watch = false;
        self.test_watch_ctl.clear();
        self.test_last_target = None;
        if self.terminal.visible {
            self.terminal.restart(&root);
        }
        self.title.clear();
        if remember {
            self.settings.remember_folder(&root);
            self.settings.open_files.clear();
            self.settings.active_file = None;
            self.remember_current_workspace();
            self.save_user_settings();
        }
        self.settings.sidebar_open = self.sidebar_open;
        self.index_pending = false;
        let session = if self.extra_roots.is_empty() {
            self.settings
                .session_by_folder
                .get(&folder_key(&root))
                .cloned()
        } else {
            None
        };
        self.agent_cmd.send(Cmd::Init {
            root: root.clone(),
            kilo_bin: self.settings.kilo_bin.clone(),
            session: session.clone(),
        });
        self.agent_cmd.send(Cmd::ConfigureOllama {
            base_url: self.settings.ollama_base_url.clone(),
        });
        self.load_workspace_settings(Some(root.as_path()));
        self.reload_agent();
        // The folder's own conversation opens as soon as its list lands, so the
        // panel never flashes another folder's chat.
        self.agent.active = session;
        // Warm the symbol index so F12 and Ctrl+T answer on the first press.
        self.ensure_workspace_symbols();
        if self.tests_open {
            self.refresh_test_tree();
        }
        if remember {
            self.toast(format!("Opened {}", root.display()), false);
        }
    }

    fn choose_add_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Add folder to workspace")
            .pick_folder()
        {
            self.add_root(dir);
        }
    }

    /// Add another root folder to the open workspace, re-indexing quick open,
    /// search and symbols across every root.
    fn add_root(&mut self, path: PathBuf) {
        if !path.is_dir() {
            return;
        }
        if self.workspace.is_none() {
            self.set_workspace(path, true);
            return;
        }
        if self.roots().iter().any(|r| r == &path) {
            return;
        }
        self.stash_current_workspace_tabs();
        self.extra_roots.push(path.clone());
        self.tree.invalidate();
        self.tree.roots_open.insert(path.clone(), true);
        self.index.clear();
        self.index_pending = false;
        self.ws_symbols.clear();
        self.ws_symbols_pending = false;
        self.symbol_index = crate::symbols::SymbolIndex::default();
        self.symbol_index_root = None;
        self.ensure_index();
        self.ensure_workspace_symbols();
        self.remember_current_workspace();
        self.save_session_snapshot();
        self.toast(format!("Added folder {}", path.display()), false);
    }

    /// Drop one root folder from a multi-root workspace. Removing the last
    /// root closes the workspace.
    fn remove_root(&mut self, path: &std::path::Path) {
        let roots: Vec<PathBuf> = self.roots().into_iter().filter(|r| r != path).collect();
        if roots.is_empty() {
            self.close_folder();
            return;
        }
        self.stash_current_workspace_tabs();
        let first = roots[0].clone();
        self.workspace = Some(first.clone());
        self.extra_roots = roots.iter().skip(1).cloned().collect();
        self.tree.invalidate();
        self.index.clear();
        self.index_pending = false;
        self.ws_symbols.clear();
        self.ws_symbols_pending = false;
        self.symbol_index = crate::symbols::SymbolIndex::default();
        self.symbol_index_root = None;
        if self.terminal.visible {
            self.terminal.restart(&first);
        }
        self.load_workspace_settings(Some(first.as_path()));
        self.ensure_index();
        self.ensure_workspace_symbols();
        self.remember_current_workspace();
        self.save_session_snapshot();
        self.toast(format!("Removed root {}", path.display()), false);
    }

    /// Switch to a recent workspace: load its roots and restore its tabs.
    fn switch_to_recent_workspace(&mut self, index: usize) {
        let Some(entry) = self.settings.recent_workspaces.get(index).cloned() else {
            return;
        };
        let pruned = entry.prune_missing();
        if pruned.roots.is_empty() {
            self.settings.remove_recent_workspace(index);
            self.save_user_settings();
            self.toast("That workspace folder no longer exists", true);
            return;
        }
        self.stash_current_workspace_tabs();
        self.set_workspace_roots(pruned.paths(), false);
        for rel in &entry.open_files {
            if let Some(path) = self.resolve_workspace_path(rel) {
                if path.is_file() {
                    self.open_file(path, None, None);
                }
            }
        }
        if let Some(rel) = &entry.active_file {
            if let Some(path) = self.resolve_workspace_path(rel) {
                if let Some(i) = self
                    .open
                    .iter()
                    .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
                {
                    self.active = Some(i);
                }
            }
        }
        let mut refreshed = crate::config::RecentWorkspace::from_roots(&self.roots());
        refreshed.open_files = entry.open_files.clone();
        refreshed.active_file = entry.active_file.clone();
        self.settings.remember_workspace(refreshed);
        self.save_user_settings();
        self.save_session_snapshot();
        self.toast(format!("Opened workspace {}", entry.name()), false);
    }

    fn remove_recent_workspace(&mut self, index: usize) {
        if self.settings.remove_recent_workspace(index).is_some() {
            self.save_user_settings();
        }
    }

    /// Build the workspace symbol cache once per folder: every source file
    /// under the root gets its outline extracted off the UI thread.
    fn ensure_workspace_symbols(&mut self) {
        let roots = self.roots();
        let Some(root) = roots.first().cloned() else {
            return;
        };
        if self.ws_symbols_pending || self.symbol_index_root.as_deref() == Some(root.as_path()) {
            return;
        }
        self.ws_symbols_pending = true;
        self.symbol_index_root = Some(root.clone());
        let excludes = self.settings.excludes();
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let index = crate::symbols::SymbolIndex::build_roots(&roots, &excludes);
            let _ = tx.send(JobResult::Symbols(root, index));
        });
    }

    /// Swap the agent panel to another folder's conversations. The kernel
    /// stays up across a folder switch, so everything about the account, the
    /// models and the connection survives; only the chat state is replaced,
    /// and it shows skeletons until the new folder's sessions arrive.
    /// Record the session this folder is on, so switching back reopens it.
    fn remember_session(&mut self) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let Some(active) = self.agent.active.clone() else {
            return;
        };
        let key = folder_key(&root);
        if self.settings.session_by_folder.get(&key) == Some(&active) {
            return;
        }
        self.settings.session_by_folder.insert(key, active);
        self.save_user_settings();
    }

    fn reload_agent(&mut self) {
        let draft = std::mem::take(&mut self.agent_ui.composer);
        let attachments = std::mem::take(&mut self.agent_ui.attachments);
        let templates = std::mem::take(&mut self.agent_ui.templates);
        self.agent.sessions.clear();
        self.agent.messages.clear();
        self.agent.todos.clear();
        self.agent.permissions.clear();
        self.agent.active = None;
        self.agent.run = crate::agent::RunStatus::Idle;
        self.agent.sessions_loading = true;
        self.agent.messages_loading = true;
        self.agent_ui = AgentUi::new();
        self.agent_ui.stick_bottom = true;
        self.agent_ui.composer = draft;
        self.agent_ui.attachments = attachments;
        self.agent_ui.templates = templates;
    }

    fn ensure_index(&mut self) {
        if !self.index.is_empty() || self.index_pending {
            return;
        }
        let roots = self.roots();
        if !roots.is_empty() {
            let excludes = self.settings.excludes();
            self.index_pending = true;
            let tx = self.jobs_tx.clone();
            std::thread::spawn(move || {
                let files = fs_ops::index_roots(&roots, fs_ops::MAX_INDEX_FILES, &excludes);
                let _ = tx.send(JobResult::Index(files));
            });
        }
    }

    fn choose_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Open folder in OxiCode")
            .pick_folder()
        {
            self.set_workspace(dir, true);
        }
    }

    fn open_file(&mut self, path: PathBuf, line: Option<usize>, col: Option<usize>) {
        self.open_file_mode(path, line, col, false);
    }

    /// Open a URL in the browser, showing a copyable fallback when the shell
    /// cannot launch it.
    fn open_external_link(&mut self, url: &str) {
        if let Err(e) = crate::update::open_url(url) {
            self.toast(
                format!("Could not open browser — copy the link instead: {url} ({e})"),
                true,
            );
        }
    }

    /// Follow a clicked link: URLs go to the browser, files open in the editor
    /// at the referenced line.
    fn open_link_target(&mut self, target: &crate::links::LinkTarget, bases: &[PathBuf]) {
        let refs: Vec<&std::path::Path> = bases.iter().map(|p| p.as_path()).collect();
        match crate::links::resolve_target(target, &refs) {
            crate::links::LinkAction::OpenUrl(url) => self.open_external_link(&url),
            crate::links::LinkAction::OpenFile { path, line, col } => {
                if path.is_file() {
                    self.open_file(path, line, col);
                } else {
                    self.toast(format!("File not found: {}", path.display()), true);
                }
            }
        }
    }

    /// Single-click open: reuse the one preview tab, as VS Code does.
    fn open_preview(&mut self, path: PathBuf, line: Option<usize>, col: Option<usize>) {
        self.open_file_mode(path, line, col, true);
    }

    fn open_file_mode(
        &mut self,
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
        preview: bool,
    ) {
        // Opening a file switches to its tab; the Settings tab stays open in
        // the strip, the way VS Code keeps it beside file tabs.
        self.settings_tab.show_file();
        self.api_open = false;
        let preview = preview && self.settings.preview_tabs;
        if let Some(idx) = self
            .open
            .iter()
            .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
        {
            self.active = Some(idx);
            if !preview {
                self.open[idx].preview = false;
            }
            if let Some(line) = line {
                self.goto(idx, line, col.unwrap_or(1));
            }
            self.record_nav(path);
            return;
        }
        if crate::ui::image_view::is_image(&path) {
            let mut tab = OpenFile::from_image(path.clone());
            tab.preview = preview;
            self.place_tab(tab);
            self.record_nav(path);
            return;
        }
        if let Ok(meta) = std::fs::metadata(&path) {
            match crate::fs_ops::classify_file(meta.len(), 0) {
                crate::fs_ops::FileSizeClass::Huge => {
                    let msg = format!(
                        "{} is too large to open ({:.1} MB)",
                        path.display(),
                        meta.len() as f64 / 1_048_576.0
                    );
                    crate::logging::warn(&msg);
                    self.toast(msg, true);
                    return;
                }
                crate::fs_ops::FileSizeClass::Large => {
                    self.large_file_confirm = Some(PendingLargeFile {
                        path,
                        line,
                        col,
                        preview,
                        bytes: meta.len(),
                    });
                    return;
                }
                crate::fs_ops::FileSizeClass::Small => {}
            }
        }
        match fs_ops::read_text(&path) {
            Ok(text) => {
                if crate::fs_ops::needs_large_confirm(text.len() as u64, text.lines().count()) {
                    self.large_file_confirm = Some(PendingLargeFile {
                        path,
                        line,
                        col,
                        preview,
                        bytes: text.len() as u64,
                    });
                    return;
                }
                self.open_text_tab(path, text, line, col, preview);
            }
            Err(e) => {
                crate::logging::warn(format!("Open failed: {e}"));
                self.toast(e, true);
            }
        }
    }

    /// Mount a file that has already been read into a new tab. Files past
    /// the 500 KB highlight cap open as plain text so the highlighter and
    /// language-server document sync all stay off for them.
    fn open_text_tab(
        &mut self,
        path: PathBuf,
        text: String,
        line: Option<usize>,
        col: Option<usize>,
        preview: bool,
    ) {
        if let Some(root) = self.workspace.as_ref() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel = rel
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                self.settings.remember_file(&rel);
            }
        }
        let skip = crate::fs_ops::skip_highlighting(text.len());
        let mut buffer = Buffer::from_text(Some(path.clone()), &text);
        if skip {
            buffer.lang = crate::lang::Lang::Plain;
            crate::logging::info(format!(
                "Opened large file {} ({} KB): highlighting and LSP off",
                path.display(),
                text.len() / 1024
            ));
        }
        let mut tab = OpenFile::new(buffer);
        tab.preview = preview;
        self.restore_folds(&mut tab);
        self.place_tab(tab);
        self.record_nav(path.clone());
        if let Some(idx) = self.active {
            if let Some(line) = line {
                self.goto(idx, line, col.unwrap_or(1));
            }
        }
    }

    /// Read and open a large file the person explicitly confirmed.
    fn open_large_file(&mut self, pending: PendingLargeFile) {
        crate::logging::info(format!(
            "Opening large file {} by request ({:.1} MB)",
            pending.path.display(),
            pending.bytes as f64 / 1_048_576.0
        ));
        match fs_ops::read_text(&pending.path) {
            Ok(text) => self.open_text_tab(
                pending.path,
                text,
                pending.line,
                pending.col,
                pending.preview,
            ),
            Err(e) => {
                crate::logging::warn(format!("Large file open failed: {e}"));
                self.toast(e, true);
            }
        }
    }

    /// Remember a visit for the header's back and forward arrows.
    fn record_nav(&mut self, path: PathBuf) {
        if !self.nav_moving {
            self.history.record(path);
        }
    }

    fn can_nav(&self, forward: bool) -> bool {
        self.history.can(forward)
    }

    fn nav_history(&mut self, forward: bool) {
        let Some(path) = self.history.step(forward) else {
            return;
        };
        self.nav_moving = true;
        self.open_file(path, None, None);
        self.nav_moving = false;
    }

    fn place_tab(&mut self, tab: OpenFile) {
        editor_view::place_tab(&mut self.open, &mut self.active, tab);
        self.remember_open_files();
    }

    fn goto(&mut self, idx: usize, line: usize, col: usize) {
        if let Some(file) = self.open.get_mut(idx) {
            let line = line.saturating_sub(1).min(file.buffer.line_count() - 1);
            let col = col.saturating_sub(1);
            file.buffer.set_cursor(Pos::new(line, col), false);
            file.view.reveal = true;
            file.view.center = true;
        }
    }

    /// Jump to a hit and select the matched text, the way a search result does.
    fn goto_span(&mut self, idx: usize, line: usize, col: usize, len: usize) {
        self.goto(idx, line, col);
        if let Some(file) = self.open.get_mut(idx) {
            let line_no = line
                .saturating_sub(1)
                .min(file.buffer.line_count().saturating_sub(1));
            let width = file.buffer.len_of_line(line_no);
            let start = col.saturating_sub(1).min(width);
            let end = (start + len.max(1)).min(width);
            file.buffer.set_cursor(Pos::new(line_no, start), false);
            file.buffer.set_cursor(Pos::new(line_no, end), true);
            file.view.reveal = true;
            file.view.center = true;
        }
    }

    /// Workspace-relative key for a tab's path, matching the ones settings use.
    fn rel_key(&self, path: &std::path::Path) -> String {
        for root in self.roots() {
            if let Ok(rel) = path.strip_prefix(&root) {
                return rel.to_string_lossy().replace('\\', "/");
            }
        }
        path.to_string_lossy().replace('\\', "/")
    }

    /// Put back the collapsed regions and caret saved for this file, if any.
    fn restore_folds(&self, tab: &mut OpenFile) {
        let Some(path) = tab.buffer.path.clone() else {
            return;
        };
        let key = self.rel_key(&path);
        if let Some(saved) = self.settings.folded.get(&key) {
            tab.view.folds.ensure(&tab.buffer);
            tab.view.folds.restore(saved);
            let _ = tab.view.folds.take_dirty();
        }
        if let Some(saved) = self.settings.caret.get(&key) {
            if let (Some(&line), Some(&col), Some(&scroll)) =
                (saved.first(), saved.get(1), saved.get(2))
            {
                let line = line.min(tab.buffer.line_count().saturating_sub(1));
                let col = col.min(tab.buffer.len_of_line(line));
                tab.buffer.cursor = Pos::new(line, col);
                tab.view.scroll_y = scroll as f32;
                tab.view.seen_cursor = Some(tab.buffer.cursor);
            }
        }
    }

    /// Remember where the caret sits in every open tab. Written a beat after
    /// the last move so typing does not write settings on every keystroke.
    fn remember_carets(&mut self) {
        let mut map = std::collections::BTreeMap::new();
        let paths: Vec<(String, usize, usize, f32)> = self
            .open
            .iter()
            .chain(
                self.second
                    .as_ref()
                    .map(|p| p.open.iter())
                    .into_iter()
                    .flatten(),
            )
            .filter_map(|f| {
                let path = f.buffer.path.clone()?;
                Some((
                    self.rel_key(&path),
                    f.buffer.cursor.line,
                    f.buffer.cursor.col,
                    f.view.scroll_y,
                ))
            })
            .collect();
        for (key, line, col, scroll) in paths {
            map.insert(key, vec![line, col, scroll.max(0.0) as usize]);
        }
        if map == self.settings.caret {
            self.caret_dirty_at = None;
            return;
        }
        let now = std::time::Instant::now();
        let since = *self.caret_dirty_at.get_or_insert(now);
        if now.duration_since(since) < Duration::from_millis(1200) {
            return;
        }
        self.settings.caret = map;
        self.save_user_settings();
        self.save_session_snapshot();
        self.caret_dirty_at = None;
    }

    /// Save the collapsed regions of every open tab, so folds survive a restart.
    fn persist_folds(&mut self) {
        let mut folded = std::collections::BTreeMap::new();
        let mut dirty = false;
        for file in self.open.iter_mut().chain(
            self.second
                .as_mut()
                .map(|p| p.open.iter_mut())
                .into_iter()
                .flatten(),
        ) {
            let Some(path) = file.buffer.path.clone() else {
                continue;
            };
            let key = match self
                .workspace
                .as_ref()
                .and_then(|r| path.strip_prefix(r).ok())
            {
                Some(rel) => rel.to_string_lossy().replace('\\', "/"),
                None => path.to_string_lossy().replace('\\', "/"),
            };
            if file.view.folds.take_dirty() {
                dirty = true;
            }
            let lines = file.view.folds.folded_lines();
            if !lines.is_empty() {
                folded.insert(key, lines);
            }
        }
        if !dirty {
            return;
        }
        self.settings.folded = folded;
        self.save_user_settings();
    }

    /// Persist whether the editor is split and what the second pane showed, so
    /// the sidebar's layout comes back after a restart.
    fn remember_split(&mut self) {
        let (open, file) = match self.second.as_ref() {
            Some(pane) => {
                let idx = pane
                    .active
                    .or(if pane.open.is_empty() { None } else { Some(0) });
                let file = idx
                    .and_then(|i| pane.open.get(i))
                    .and_then(|f| f.buffer.path.clone())
                    .map(|p| self.rel_key(&p));
                (
                    pane.open.is_empty() && pane.active.is_none() || !pane.open.is_empty(),
                    file,
                )
            }
            None => (false, None),
        };
        if self.settings.split_open == open && self.settings.split_file == file {
            return;
        }
        self.settings.split_open = open;
        self.settings.split_file = file;
        self.save_user_settings();
        self.save_session_snapshot();
    }

    fn remember_open_files(&mut self) {
        if self.workspace.is_none() {
            return;
        }
        let (files, active) = self.current_tab_keys();
        self.settings.open_files = files;
        self.settings.active_file = active;
        self.save_user_settings();
        self.save_session_snapshot();
    }

    /// Snapshot the open tabs, active file and caret into `session.json`.
    fn save_session_snapshot(&mut self) {
        self.session_snapshot().save();
    }

    fn session_snapshot(&self) -> crate::config::Session {
        let roots = self.roots();
        let mut session = crate::config::Session {
            folder: roots.first().map(|root| root.to_string_lossy().to_string()),
            roots: roots
                .iter()
                .map(|root| root.to_string_lossy().to_string())
                .collect(),
            ..Default::default()
        };
        session.open_files = self
            .open
            .iter()
            .filter_map(|file| file.buffer.path.as_ref())
            .map(|path| self.rel_key(path))
            .collect();
        session.pinned_tabs = self
            .open
            .iter()
            .filter(|file| file.pinned)
            .filter_map(|file| file.buffer.path.as_ref())
            .map(|path| self.rel_key(path))
            .collect();
        let active = self.active.and_then(|idx| self.open.get(idx));
        session.active_file = active
            .and_then(|file| file.buffer.path.as_ref())
            .map(|path| self.rel_key(path));
        session.cursor = active
            .filter(|file| file.buffer.path.is_some())
            .map(|file| crate::config::SessionCursor {
                line: file.buffer.cursor.line + 1,
                col: file.buffer.cursor.col + 1,
            });
        if let Some(pane) = self.second.as_ref() {
            let idx = pane
                .active
                .or(if pane.open.is_empty() { None } else { Some(0) });
            session.split_open = !pane.open.is_empty() || pane.active.is_some();
            session.split_file = idx
                .and_then(|i| pane.open.get(i))
                .and_then(|file| file.buffer.path.as_ref())
                .map(|path| self.rel_key(path));
        }
        session
    }

    fn save_tab(&mut self, idx: usize) -> bool {
        let Some(file) = self.open.get_mut(idx) else {
            return false;
        };
        if file.image.is_some() {
            return false;
        }
        let Some(path) = file.buffer.path.clone() else {
            return false;
        };
        if self.settings.format_on_save && file.buffer.dirty {
            let formatted = {
                let text = file.buffer.text();
                format_source(&path, &text)
            };
            if let Ok(text) = formatted {
                file.buffer.replace_all_text(&text);
            }
        }
        let text = file.buffer.disk_text();
        crate::history::snapshot_before_save(&path, &text);
        match fs_ops::write_text(&path, &text) {
            Ok(()) => {
                file.buffer.mark_saved();
                file.disk_mtime = std::fs::metadata(&path)
                    .ok()
                    .and_then(|m| m.modified().ok());
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let saved_text = file.buffer.text();
                self.lsp.did_save(&path, &saved_text);
                if self.workspace.is_some() {
                    let rel = self.rel_key(&path);
                    if let Some(saved) = self.open.get(idx) {
                        self.symbol_index
                            .update_file_text(&rel, &saved.buffer.text());
                        self.ws_symbols = self.symbol_index.workspace_symbols();
                    }
                }
                self.toast(format!("Saved {name}"), false);
                self.reload_saved_settings_file(&path, &saved_text);
                self.tree.invalidate();
                self.refresh_recovery();
                self.diag_pending = true;
                true
            }
            Err(e) => {
                crate::logging::warn(format!("Save failed for {}: {e}", path.display()));
                self.toast(format!("Save failed: {e}"), true);
                false
            }
        }
    }

    /// Throw away the buffer and re-read the file, the way the editor menu's
    /// "Revert File" does.
    fn revert_tab(&mut self, idx: usize) {
        let Some(file) = self.open.get_mut(idx) else {
            return;
        };
        let Some(path) = file.buffer.path.clone() else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                file.buffer.set_format_from_text(&text);
                file.buffer.reload(&text);
                file.buffer.mark_saved();
                file.disk_mtime = std::fs::metadata(&path)
                    .ok()
                    .and_then(|m| m.modified().ok());
                file.preview = false;
                self.toast("Reverted file", false);
            }
            Err(e) => self.toast(format!("Revert failed: {e}"), true),
        }
    }

    fn open_file_history(&mut self) {
        let Some(path) = self
            .active
            .and_then(|idx| self.open.get(idx))
            .and_then(|file| file.buffer.path.clone())
        else {
            self.toast("Open a file to see its local history", true);
            return;
        };
        self.file_history.open(path);
    }

    /// Reload every open buffer pointing at `path` from `content` and mark it
    /// saved, so a restored version matches disk without a dirty flag.
    fn reload_tabs_from_content(&mut self, path: &Path, content: &str) {
        let mut reloaded = false;
        let pane_files = self
            .second
            .as_mut()
            .map(|pane| pane.open.iter_mut())
            .into_iter()
            .flatten();
        for file in self.open.iter_mut().chain(pane_files) {
            if file.buffer.path.as_deref() == Some(path) {
                file.buffer.set_format_from_text(content);
                file.buffer.reload(content);
                file.buffer.mark_saved();
                file.disk_mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
                file.preview = false;
                reloaded = true;
            }
        }
        if reloaded {
            self.refresh_recovery();
            self.diag_pending = true;
        }
    }

    fn trash_modal(&mut self, ctx: &egui::Context) {
        use crate::ui::trash_view::TrashOutcome;
        let Some(outcome) = crate::ui::trash_view::show(ctx, &mut self.trash, theme::active())
        else {
            return;
        };
        if let TrashOutcome::Restored { path, .. } = outcome {
            let open_paths: Vec<PathBuf> = self
                .open
                .iter()
                .chain(self.second.iter().flat_map(|pane| pane.open.iter()))
                .filter_map(|file| file.buffer.path.clone())
                .filter(|p| p == &path || p.starts_with(&path))
                .collect();
            for open_path in open_paths {
                if let Ok(text) = std::fs::read_to_string(&open_path) {
                    self.reload_tabs_from_content(&open_path, &text);
                }
            }
            self.tree.invalidate();
            self.reindex_workspace();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            self.toast(format!("Restored {name}"), false);
        }
    }

    fn history_modal(&mut self, ctx: &egui::Context) {
        use crate::ui::history_view::HistoryOutcome;
        let Some(HistoryOutcome::Restored { path, content, .. }) =
            crate::ui::history_view::show(ctx, &mut self.file_history, theme::active())
        else {
            return;
        };
        self.reload_tabs_from_content(&path, &content);
        self.tree.invalidate();
        self.toast("Restored file version", false);
    }

    /// Run the command a live Ctrl+K chord resolved to.
    fn run_chord(&mut self, key: egui::Key, cmd: bool) {
        match key {
            egui::Key::X if cmd => self.trim_active(),
            egui::Key::C if cmd => self.comment_active(true),
            egui::Key::U if cmd => self.comment_active(false),
            egui::Key::S => self.save_all(),
            egui::Key::W => self.close_all_tabs(),
            egui::Key::V => self.preview.toggle(),
            egui::Key::Z => self.toggle_zen(),
            egui::Key::Num0 => self.fold_active(FoldAction::All),
            egui::Key::Num1 => self.fold_active(FoldAction::Level(1)),
            egui::Key::Num2 => self.fold_active(FoldAction::Level(2)),
            egui::Key::Num3 => self.fold_active(FoldAction::Level(3)),
            egui::Key::Num4 => self.fold_active(FoldAction::Level(4)),
            egui::Key::Num5 => self.fold_active(FoldAction::Level(5)),
            egui::Key::Num6 => self.fold_active(FoldAction::Level(6)),
            egui::Key::Num7 => self.fold_active(FoldAction::Level(7)),
            egui::Key::J => self.fold_active(FoldAction::UnfoldAll),
            egui::Key::F => self.close_folder(),
            egui::Key::R => self.open_palette(PaletteMode::Commands),
            egui::Key::O => self.choose_folder(),
            _ => {}
        }
    }

    fn fold_active(&mut self, action: FoldAction) {
        let Some(idx) = self.active else {
            return;
        };
        let line = self.open[idx].buffer.cursor.line;
        let folds = &mut self.open[idx].view.folds;
        match action {
            FoldAction::Here => folds.fold_here(line),
            FoldAction::UnfoldHere => folds.unfold_here(line),
            FoldAction::All => folds.fold_all(),
            FoldAction::UnfoldAll => folds.unfold_all(),
            FoldAction::Level(depth) => folds.fold_level(depth),
        }
    }

    /// Ctrl+K Ctrl+X: trim trailing whitespace in the focused editor.
    fn trim_active(&mut self) {
        if let Some(idx) = self.active {
            self.open[idx].buffer.trim_trailing_whitespace();
            self.open[idx].preview = false;
        }
    }

    /// Ctrl+K Ctrl+C / Ctrl+K Ctrl+U: comment or uncomment the focused lines.
    fn comment_active(&mut self, on: bool) {
        if let Some(idx) = self.active {
            self.open[idx].buffer.set_comment(on);
            self.open[idx].preview = false;
        }
    }

    /// Ctrl+K W: clear every editor group, the way VS Code's close-all does.
    /// Pinned tabs survive unless closed explicitly; the rest go onto the
    /// reopen stack left-most last, so Ctrl+Shift+T brings them back in order.
    fn close_all_tabs(&mut self) {
        self.settings_tab.close();
        if self
            .open
            .iter()
            .any(|f| editor_view::close_all_closes(f) && f.buffer.dirty)
        {
            self.toast("Save your changes before closing all editors", true);
            return;
        }
        let mut i = self.open.len();
        while i > 0 {
            i -= 1;
            if editor_view::close_all_closes(&self.open[i]) {
                let removed = self.open.remove(i);
                self.record_closed(&removed);
                self.active = match self.active {
                    Some(a) if a == i => {
                        if self.open.is_empty() {
                            None
                        } else {
                            Some(a.min(self.open.len() - 1))
                        }
                    }
                    Some(a) if a > i => Some(a - 1),
                    other => other,
                };
            }
        }
        if let Some(pane) = self.second.as_mut() {
            let mut j = pane.open.len();
            while j > 0 {
                j -= 1;
                if pane.open[j].pinned {
                    continue;
                }
                pane.open.remove(j);
                pane.active = match pane.active {
                    Some(a) if a == j => {
                        if pane.open.is_empty() {
                            None
                        } else {
                            Some(a.min(pane.open.len() - 1))
                        }
                    }
                    Some(a) if a > j => Some(a - 1),
                    other => other,
                };
            }
        }
        self.remember_open_files();
    }

    /// Close every unpinned tab except the one at `keep` (tab context menu).
    fn close_others(&mut self, keep: usize) {
        if keep >= self.open.len() {
            return;
        }
        self.settings_tab.close();
        let keep_path = self.open[keep].buffer.path.clone();
        let mut i = self.open.len();
        while i > 0 {
            i -= 1;
            if editor_view::close_others_keeps(&self.open, keep, i) {
                continue;
            }
            self.request_close(i);
        }
        if let Some(pos) = keep_path.as_ref().and_then(|p| {
            self.open
                .iter()
                .position(|f| f.buffer.path.as_deref() == Some(p.as_path()))
        }) {
            self.active = Some(pos);
        } else if !self.open.is_empty() {
            self.active = Some(keep.min(self.open.len() - 1));
        } else {
            self.active = None;
        }
    }

    /// Pin or unpin the focused tab; pinned tabs sort to the left edge.
    fn toggle_pin_active(&mut self) {
        let Some(idx) = self.active else {
            return;
        };
        let pin = self.open.get(idx).is_some_and(|file| !file.pinned);
        editor_view::set_pinned(&mut self.open, &mut self.active, idx, pin);
        self.remember_open_files();
    }

    /// Move a closed tab onto the reopen stack unless it was only a preview.
    fn record_closed(&mut self, removed: &OpenFile) {
        if removed.preview {
            return;
        }
        if let Some(closed) = editor_view::ClosedTab::from_tab(removed) {
            self.closed_tabs.push(closed);
        }
    }

    fn save_active(&mut self) {
        if self.settings_tab.active {
            return;
        }
        if let Some(idx) = self.active {
            self.save_tab(idx);
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.open.len() {
            return;
        }
        let removed = self.open.remove(idx);
        self.record_closed(&removed);
        self.active = match self.active {
            Some(a) if a == idx => {
                if self.open.is_empty() {
                    None
                } else {
                    Some(a.min(self.open.len() - 1))
                }
            }
            Some(a) if a > idx => Some(a - 1),
            other => other,
        };
        self.remember_open_files();
    }

    fn reopen_closed(&mut self) {
        let Some(closed) = self.closed_tabs.pop() else {
            self.toast("No recently closed tabs", false);
            return;
        };
        if !closed.path.exists() {
            self.toast("That file no longer exists", true);
            return;
        }
        self.open_file(
            closed.path.clone(),
            Some(closed.line + 1),
            Some(closed.col + 1),
        );
        if let Some(idx) = self.active {
            if self.open[idx].buffer.path.as_deref() == Some(closed.path.as_path()) {
                self.open[idx].view.scroll_y = closed.scroll;
                self.open[idx].preview = false;
            }
        }
    }

    fn save_all(&mut self) {
        let mut saved = 0usize;
        for idx in 0..self.open.len() {
            if self.open[idx].buffer.dirty && self.save_tab(idx) {
                saved += 1;
            }
        }
        if saved > 0 {
            self.toast(
                format!("Saved {saved} file{}", if saved == 1 { "" } else { "s" }),
                false,
            );
        }
    }

    fn request_close(&mut self, idx: usize) {
        let Some(f) = self.open.get(idx) else {
            return;
        };
        if close_decision(&f.buffer) == CloseDecision::Confirm {
            self.close_confirm = Some(idx);
        } else {
            self.close_tab(idx);
        }
    }

    fn run_search(&mut self) {
        self.search.running = true;
        self.search.searched = true;
        let roots = self.roots();
        let q = self.search.query.clone();
        if roots.is_empty() {
            self.search.running = false;
            return;
        }
        if q.trim().is_empty() {
            self.search.results.clear();
            self.search.running = false;
            return;
        }
        let tx = self.jobs_tx.clone();
        let case = self.search.case;
        let whole = self.search.whole_word;
        let regex = self.search.regex;
        self.search.regex_error = None;
        if regex {
            if let Err(err) = regex_lite::Regex::new(&q) {
                self.search.regex_error = Some(format!("Invalid pattern: {err}"));
                self.search.results.clear();
                self.search.running = false;
                return;
            }
        }
        let excludes = self.settings.excludes();
        std::thread::spawn(move || {
            let hits = fs_ops::search_files_in(&roots, &q, case, whole, regex, 400, &excludes);
            let _ = tx.send(JobResult::Search(hits));
        });
    }

    fn replace_opts(&self) -> fs_ops::ReplaceOptions {
        fs_ops::ReplaceOptions {
            case_sensitive: self.search.case,
            whole_word: self.search.whole_word,
            regex: self.search.regex,
        }
    }

    fn preview_replace(&mut self) {
        let roots = self.roots();
        if roots.is_empty() {
            return;
        }
        let opts = self.replace_opts();
        let excludes = self.settings.excludes();
        let preview = fs_ops::preview_replace_in(
            &roots,
            &self.search.query,
            &self.search.replacement,
            opts,
            &excludes,
        );
        self.search.regex_error = preview.errors.first().cloned();
        self.search.preview = Some(preview);
    }

    fn apply_replace(&mut self) {
        self.search.preview = None;
        let roots = self.roots();
        if roots.is_empty() {
            return;
        }
        let opts = self.replace_opts();
        let excludes = self.settings.excludes();
        let report = fs_ops::replace_in_files_in(
            &roots,
            &self.search.query,
            &self.search.replacement,
            opts,
            &excludes,
        );
        if report.files_changed > 0 {
            for (rel, _) in &report.per_file {
                self.reload_panel_file(rel);
            }
            self.tree.invalidate();
            self.run_search();
        }
        if report.errors.is_empty() {
            self.toast(
                format!(
                    "Replaced {} {} in {} {}",
                    report.replacements,
                    if report.replacements == 1 {
                        "match"
                    } else {
                        "matches"
                    },
                    report.files_changed,
                    if report.files_changed == 1 {
                        "file"
                    } else {
                        "files"
                    }
                ),
                false,
            );
        } else {
            self.toast(
                format!(
                    "Replaced {} in {} files; {} error{}: {}",
                    report.replacements,
                    report.files_changed,
                    report.errors.len(),
                    if report.errors.len() == 1 { "" } else { "s" },
                    report.errors[0]
                ),
                true,
            );
        }
    }

    fn open_palette(&mut self, mode: PaletteMode) {
        if mode == PaletteMode::Files {
            self.ensure_index();
        }
        if mode == PaletteMode::Workspace {
            self.ensure_workspace_symbols();
        }
        self.palette.open = true;
        self.palette.mode = mode;
        self.palette.query.clear();
        self.palette.selected = 0;
        self.palette.focus = true;
    }

    fn poll_jobs(&mut self) {
        self.git.poll_ai();
        while let Ok(job) = self.jobs_rx.try_recv() {
            match job {
                JobResult::Index(mut files) => {
                    files.shrink_to_fit();
                    self.index = files;
                    self.index_pending = false;
                }
                JobResult::Search(hits) => {
                    self.search.results = hits;
                    self.search.running = false;
                }
                JobResult::Symbols(root, index) => {
                    if self.workspace.as_deref() == Some(root.as_path()) {
                        self.ws_symbols = index.workspace_symbols();
                        self.symbol_index = index;
                        self.ws_symbols_pending = false;
                    }
                }
                JobResult::GitPrChecked(result) => self.pr_checked(result),
                JobResult::GitOpenPr(result) => self.pr_open_result(result),
                JobResult::GitPrCreated(result) => self.pr_created(result),
            }
        }
    }

    /// Check whether the branch that was just pushed already has a pull
    /// request; a branch without one opens the draft dialog.
    fn spawn_pr_check(&self, root: PathBuf) {
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let result = crate::git::gh_pr_for_branch(&root, None);
            let _ = tx.send(JobResult::GitPrChecked(result));
        });
    }

    fn pr_checked(&mut self, result: Result<Option<crate::git::GhPrInfo>, String>) {
        match result {
            Ok(None) => self.open_pr_dialog(),
            Ok(Some(info)) => {
                self.toast_link(
                    format!("Pull request #{} is already open: {}", info.number, info.url),
                    info.url.clone(),
                );
            }
            Err(err) => {
                if err == crate::git::GH_MISSING_HELP {
                    self.toast(err, true);
                } else {
                    self.toast(format!("Pushed, but could not check pull requests: {err}"), true);
                }
            }
        }
    }

    fn pr_open_result(&mut self, result: Result<Option<crate::git::GhPrInfo>, String>) {
        match result {
            Ok(Some(info)) => {
                let _ = crate::update::open_url(&info.url);
                self.toast_link(
                    format!("Opened pull request #{}: {}", info.number, info.url),
                    info.url.clone(),
                );
            }
            Ok(None) => self.toast(
                "No pull request exists for this branch yet. Push & Open PR creates one.",
                false,
            ),
            Err(err) => self.toast(err, true),
        }
    }

    fn pr_created(&mut self, result: Result<String, String>) {
        match result {
            Ok(url) => {
                self.git.pr_dialog = None;
                self.toast_link(format!("Pull request created: {url}"), url);
            }
            Err(err) => {
                if let Some(dialog) = self.git.pr_dialog.as_mut() {
                    dialog.creating = false;
                    dialog.error = Some(err);
                } else {
                    self.toast(err, true);
                }
            }
        }
    }

    /// Ask the assistant for a commit message from the staged (or working)
    /// diff. The reply fills the message box for review; nothing is committed.
    fn generate_commit_message(&mut self) {
        let Some(root) = self.workspace.clone() else {
            self.git.commit_ai = crate::ui::git_view::AiState::Error(
                "Open a folder inside a git repository first.".into(),
            );
            return;
        };
        let status = crate::git::status(&root);
        if !status.repo {
            self.git.commit_ai = crate::ui::git_view::AiState::Error(
                "This folder is not a git repository.".into(),
            );
            return;
        }
        match crate::git::commit_diff_text(&root) {
            Ok(diff) => {
                let files: Vec<String> = status
                    .entries
                    .iter()
                    .map(|e| format!("{} ({})", e.path, e.label()))
                    .collect();
                let prompt = crate::git::build_commit_prompt(&status.branch, &files, &diff);
                let model = self.settings.model.clone();
                self.git
                    .start_commit_message(
                        std::sync::Arc::new(crate::ui::git_view::KiloAssistant { model }),
                        prompt,
                    );
            }
            Err(err) => {
                self.git.commit_ai = crate::ui::git_view::AiState::Error(err);
            }
        }
    }

    /// Push the current branch and then check for an existing pull request.
    fn push_branch(&mut self, offer_pr: bool) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        match crate::git::push(&root) {
            Ok(msg) => {
                self.toast(msg, false);
                self.refresh_git();
                if offer_pr {
                    self.spawn_pr_check(root);
                }
            }
            Err(err) => self.toast(err, true),
        }
    }

    /// Open the Push & Open PR dialog with a fallback draft and start the AI
    /// draft for the branch's commits and diff.
    fn open_pr_dialog(&mut self) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let branch = self.git.status.branch.clone();
        if branch.is_empty() || branch == "HEAD" {
            self.toast("Check out a branch first, then open a pull request.", true);
            return;
        }
        let bases = crate::git::branches(&root).unwrap_or_default();
        let base = crate::git::pr_base_default(&bases);
        let commits = crate::git::branch_commits(&root, &base).unwrap_or_default();
        let draft = crate::git::fallback_pr_draft(&branch, &commits);
        self.git.open_pr_dialog(&branch, bases, draft);
        let diff = crate::git::branch_diff_text(&root, &base).unwrap_or_default();
        let prompt = crate::git::build_pr_prompt(&branch, &base, &commits, &diff);
        let model = self.settings.model.clone();
        self.git
            .start_pr_draft(
                std::sync::Arc::new(crate::ui::git_view::KiloAssistant { model }),
                prompt,
            );
    }

    /// Run `gh pr create` off the UI thread for the dialog's draft.
    fn create_pull_request(&mut self) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let Some(dialog) = self.git.pr_dialog.as_mut() else {
            return;
        };
        if dialog.creating {
            return;
        }
        let title = dialog.title.trim().to_string();
        if title.is_empty() {
            dialog.error = Some("Write a pull request title first.".into());
            return;
        }
        dialog.creating = true;
        dialog.error = None;
        let base = dialog.base.clone();
        let body = dialog.body.clone();
        let branch = dialog.branch.clone();
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let result = crate::git::gh_pr_create(&root, &base, &title, &body, Some(&branch));
            let _ = tx.send(JobResult::GitPrCreated(result));
        });
    }

    /// Open the current branch's pull request in the browser, or report
    /// gracefully that it has none.
    fn open_pull_requests(&mut self) {
        let Some(root) = self.workspace.clone() else {
            self.toast("Open a folder inside a GitHub repository first.", true);
            return;
        };
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let result = crate::git::gh_pr_for_branch(&root, None);
            let _ = tx.send(JobResult::GitOpenPr(result));
        });
    }

    fn pr_modal(&mut self, ctx: &egui::Context) {
        if self.git.pr_dialog.is_none() {
            return;
        }
        let outcome = crate::ui::git_view::pr_dialog(ctx, &mut self.git, theme::active());
        if outcome.create {
            self.create_pull_request();
        } else if outcome.close {
            self.git.pr_dialog = None;
        }
    }

    fn poll_agent(&mut self) {
        while let Ok(ev) = self.agent_rx.try_recv() {
            match ev {
                Ev::Status(status) => {
                    let was_ready = self.agent.ready();
                    self.agent.status = status;
                    if !was_ready && self.agent.ready() {
                        if self.settings.model.is_none() {
                            let all = &self.agent.models;
                            if let Some(m) = all
                                .iter()
                                .find(|m| m.model_id.contains("auto"))
                                .or_else(|| {
                                    all.iter().find(|m| m.label.to_lowercase().contains("free"))
                                })
                                .or_else(|| all.first())
                            {
                                self.settings.model = Some(m.choice());
                            }
                        }
                        if self.settings.agent.is_none() {
                            let names: Vec<String> =
                                self.agent.agents.iter().map(|a| a.name.clone()).collect();
                            self.settings.agent = if names.iter().any(|n| n == "build") {
                                Some("build".into())
                            } else {
                                names.into_iter().next()
                            };
                        }
                        if self.agent.profile.is_some() {
                            self.clear_stale_signin_error();
                        }
                    }
                }
                Ev::Connected(ok) => self.agent.connected = ok,
                Ev::Notice(text) => self.toast(text, false),
                Ev::SignIn { url, code } => {
                    if self.agent.signin.phase == crate::agent::types::SignInPhase::Idle {
                        self.agent.signin.begin();
                        self.agent_ui.stick_bottom = true;
                    }
                    self.agent.signin.challenge(url, code);
                }
                Ev::SignedIn => {
                    let was_open = matches!(
                        self.agent.signin.phase,
                        crate::agent::types::SignInPhase::Starting
                            | crate::agent::types::SignInPhase::Waiting
                            | crate::agent::types::SignInPhase::Failed
                            | crate::agent::types::SignInPhase::TimedOut
                    );
                    self.drop_signin_failure_toasts();
                    self.agent.signin.succeed();
                    self.agent.signout_error = None;
                    if was_open {
                        self.toast("Signed in to Kilo Code", false);
                    }
                    self.agent_cmd.send(Cmd::Refresh);
                }
                Ev::Profile(profile) => {
                    let signed_in = profile.is_some();
                    self.agent.profile = profile;
                    if signed_in {
                        self.agent.signout_error = None;
                        self.agent.signout_pending = false;
                        self.clear_stale_signin_error();
                    }
                }
                Ev::SignInFailed(text) => {
                    self.agent.installing = false;
                    if self.agent.profile.is_some() {
                        self.clear_stale_signin_error();
                        self.agent_cmd.send(Cmd::Refresh);
                    } else {
                        let duplicate = self.agent.signin.error.as_deref() == Some(text.as_str());
                        self.agent.signin.fail(text.clone());
                        if !duplicate {
                            self.toast(text, true);
                        }
                        self.agent_open = true;
                    }
                }
                Ev::SignInTimedOut(text) => {
                    self.agent.installing = false;
                    if self.agent.profile.is_some() {
                        self.clear_stale_signin_error();
                        self.agent_cmd.send(Cmd::Refresh);
                    } else {
                        self.agent.signin.timeout(text.clone());
                        self.toast(text, true);
                        self.agent_open = true;
                    }
                }
                Ev::SignedOut => {
                    self.agent.profile = None;
                    self.agent.signout_error = None;
                    self.agent.signout_pending = false;
                    self.agent.signin = crate::agent::types::SignInState::default();
                    self.toast("Signed out of Kilo Code", false);
                }
                Ev::SignOutFailed(text) => {
                    self.agent.signout_pending = false;
                    self.agent.signout_error = Some(text.clone());
                    self.toast(text, true);
                    self.agent_open = true;
                }
                Ev::Installing(active) => self.agent.installing = active,
                Ev::Catalog { models, agents } => {
                    if self.settings.model.is_none() {
                        if let Some(m) = models
                            .iter()
                            .find(|m| m.model_id.contains("auto"))
                            .or_else(|| models.first())
                        {
                            self.settings.model = Some(m.choice());
                        }
                    }
                    self.agent.models = models;
                    self.agent.agents = agents;
                    if self.settings.agent.is_none() {
                        self.settings.agent = self
                            .agent
                            .agents
                            .iter()
                            .find(|a| a.name == "build")
                            .map(|a| a.name.clone())
                            .or_else(|| self.agent.agents.first().map(|a| a.name.clone()));
                    }
                }
                Ev::SessionsLoading => {
                    self.agent.sessions_loading = true;
                }
                Ev::Sessions(sessions) => {
                    self.agent.sessions_loading = false;
                    self.agent.sessions = sessions;
                    let folder = self
                        .workspace
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();
                    self.agent
                        .store
                        .upsert_server(&self.agent.sessions, &folder, now_ms());
                    self.agent_store_dirty = true;
                    let keep = self
                        .agent
                        .active
                        .as_ref()
                        .map(|a| self.agent.sessions.iter().any(|s| &s.id == a))
                        .unwrap_or(false);
                    if !keep {
                        if let Some(first) = self.agent.sessions.first() {
                            let id = first.id.clone();
                            self.agent.active = Some(id.clone());
                            self.agent.messages.clear();
                            self.agent.todos.clear();
                            self.agent.messages_loading = true;
                            self.agent_cmd.send(Cmd::SelectSession(id));
                        } else {
                            self.agent.active = None;
                            self.agent.messages.clear();
                            self.agent.todos.clear();
                            self.agent.messages_loading = false;
                        }
                    } else if self.agent.messages.is_empty() {
                        // The folder's remembered session is still ours: fetch
                        // its transcript once, not on every list update.
                        self.agent.messages_loading = true;
                        if let Some(id) = self.agent.active.clone() {
                            self.agent_cmd.send(Cmd::SelectSession(id));
                        }
                    }
                    self.remember_session();
                }
                Ev::Messages {
                    session,
                    mut messages,
                    todos,
                    status,
                } => {
                    trim_messages(&mut messages);
                    let model = self
                        .settings
                        .model
                        .as_ref()
                        .map(|m| format!("{} {}", m.provider_id, m.model_id));
                    self.agent
                        .store
                        .sync_messages(&session, &messages, model.as_deref(), now_ms());
                    self.agent_store_dirty = true;
                    if self.agent.active.as_deref() == Some(session.as_str())
                        || self.agent.active.is_none()
                    {
                        self.agent.messages_loading = false;
                        let was_busy = self.agent.is_busy();
                        self.agent.messages = messages;
                        self.agent.todos = todos;
                        self.agent.run = status;
                        if was_busy && status == crate::agent::RunStatus::Idle {
                            self.agent_ui.stick_bottom = true;
                        }
                    }
                }
                Ev::SessionCreated(id) => {
                    let pane = self.pending_new_pane.min(1);
                    self.pending_new_pane = 0;
                    self.agent.active = Some(id.clone());
                    self.agent.store.ensure_record(&id, now_ms());
                    self.agent_store_dirty = true;
                    self.agent_ui.pane_sessions[pane] = Some(id.clone());
                    if pane == 0 && !self.agent_ui.split {
                        self.agent_ui.pane_sessions[0] = Some(id.clone());
                    }
                    self.agent.messages.clear();
                    self.agent.todos.clear();
                    self.agent.run_error = None;
                    self.agent.run = crate::agent::RunStatus::Idle;
                    self.agent.messages_loading = true;
                    self.agent_cmd.send(Cmd::SelectSession(id));
                    self.pending_session_focus = pane == 0;
                    self.remember_session();
                }
                Ev::SessionGone(id) => {
                    if self.agent.active.as_deref() == Some(id.as_str()) {
                        self.agent.active = None;
                        self.agent.messages.clear();
                        self.agent.run_error = None;
                    }
                    self.agent_cmd.send(Cmd::Refresh);
                }
                Ev::Permission(card) => {
                    if self.settings.full_auto {
                        self.agent_cmd.send(Cmd::Permission {
                            session: card.session_id.clone(),
                            permission: card.permission_id.clone(),
                            response: "always",
                        });
                    } else if !self
                        .agent
                        .permissions
                        .iter()
                        .any(|p| p.permission_id == card.permission_id)
                    {
                        if self.wants_notification() {
                            let what = if card.title.is_empty() {
                                "Kilo needs your approval".to_string()
                            } else {
                                format!("Kilo needs approval: {}", card.title)
                            };
                            self.toast(what, false);
                            self.ping_window();
                        }
                        self.agent.permissions.push(card);
                    }
                }
                Ev::PermissionCleared {
                    session,
                    permission,
                } => {
                    self.agent
                        .permissions
                        .retain(|p| !(p.session_id == session && p.permission_id == permission));
                }
                Ev::Busy { session, status } => {
                    if self.agent.active.as_deref() == Some(session.as_str()) || session.is_empty()
                    {
                        let finished =
                            self.agent.run != RunStatus::Idle && status == RunStatus::Idle;
                        self.agent.run = status;
                        if finished && self.wants_notification() {
                            self.toast("Agent run finished".to_string(), false);
                            self.ping_window();
                        }
                    }
                }
                Ev::RunFailed { session, message } => {
                    if self.agent.active.as_deref() == Some(session.as_str())
                        || self.agent.active.is_none()
                    {
                        self.agent.run = RunStatus::Idle;
                        self.agent.run_error = Some(message);
                        self.agent_ui.stick_bottom = true;
                    }
                }
                Ev::Log(line) => {
                    self.agent.logs.push(line);
                    if self.agent.logs.len() > 400 {
                        self.agent.logs.remove(0);
                    }
                }
                Ev::Error(err) => {
                    self.agent.error = Some(err.clone());
                    self.toast(err, true);
                    if self.wants_notification() {
                        self.ping_window();
                    }
                }
            }
        }
    }

    /// Re-read a file the agent changed so an open editor tab shows the
    /// reverted (or freshly written) content instead of a stale buffer.
    fn reload_panel_file(&mut self, rel: &str) {
        let abs = self
            .resolve_workspace_path(rel)
            .unwrap_or_else(|| std::path::PathBuf::from(rel));
        let Ok(text) = std::fs::read_to_string(&abs) else {
            return;
        };
        if let Some(file) = self
            .open
            .iter_mut()
            .find(|f| f.buffer.path.as_deref() == Some(abs.as_path()))
        {
            file.buffer = crate::editor::Buffer::from_text(Some(abs), &text);
        }
    }

    /// Send the draft from one split pane to that pane's conversation without
    /// touching the other pane's draft, transcript or session.
    fn submit_pane_send(&mut self, pane: usize) {
        let pane = if self.agent_ui.split { pane.min(1) } else { 0 };
        let target = if self.agent_ui.split {
            self.agent_ui.pane_sessions[pane]
                .clone()
                .or_else(|| (pane == 0).then(|| self.agent.active.clone()).flatten())
        } else {
            self.agent.active.clone()
        };
        let (mut text, mut atts) = {
            let ui_state = if pane == 0 {
                &mut self.agent_ui
            } else {
                match self.agent_ui.second.as_deref_mut() {
                    Some(second) => second,
                    None => return,
                }
            };
            let text = ui_state.composer.trim().to_string();
            let atts = std::mem::take(&mut ui_state.attachments);
            (text, atts)
        };
        let (mention_atts, mention_notices) =
            crate::ui::agent_panel::mention_attachments(&text, self.workspace.as_deref());
        atts.extend(mention_atts);
        for notice in mention_notices {
            self.toast(notice, true);
        }
        if crate::agent::workspace_context::has_workspace_mention(&text) {
            if let Some(root) = self.workspace.as_deref() {
                text.push_str(&crate::agent::workspace_context::block(
                    root,
                    &self.symbol_index,
                    crate::agent::workspace_context::DEFAULT_BUDGET,
                ));
            }
        }
        let mut images: Vec<(String, Vec<u8>)> = Vec::new();
        let vision = self.model_reads_images();
        for a in &atts {
            if let Some(image) = &a.image {
                if vision && !image.png.is_empty() {
                    images.push((a.name.clone(), image.png.to_vec()));
                    continue;
                }
                text.push_str(&format!(
                    "\n\nAttached image: {} ({}x{})",
                    a.name, image.width, image.height
                ));
                continue;
            }
            text.push_str(&format!(
                "\n\nAttached file: {}\n```\n{}\n```",
                a.name, a.content
            ));
        }
        if !atts.is_empty() {
            let ui_state = if pane == 0 {
                &mut self.agent_ui
            } else {
                self.agent_ui.second.as_deref_mut().unwrap()
            };
            ui_state.next_att_id += 1;
            let id = format!("a{}", ui_state.next_att_id);
            text.push_str(&format!("\n[[oxi:att:{id}]]"));
            ui_state.sent.push((id, atts));
            if ui_state.sent.len() > 24 {
                ui_state.sent.remove(0);
            }
        }
        if text.is_empty() {
            return;
        }
        // Route the worker to this pane's conversation before sending.
        if let Some(session) = &target {
            if self.agent.active.as_deref() != Some(session.as_str()) {
                self.agent_cmd.send(Cmd::SelectSession(session.clone()));
                self.agent.active = Some(session.clone());
            }
        }
        let open_paths: Vec<std::path::PathBuf> = self
            .open
            .iter()
            .filter_map(|f| f.buffer.path.clone())
            .collect();
        let index: &[String] = if self.index.is_empty() {
            &self.agent_ui.mention_files
        } else {
            &self.index
        };
        let message_count = self.agent.session_message_count(target.as_deref());
        self.checkpoints.begin_turn(
            self.agent.active.clone(),
            &text,
            self.workspace.as_deref(),
            index,
            &open_paths,
            message_count,
        );
        {
            let ui_state = if pane == 0 {
                &mut self.agent_ui
            } else {
                self.agent_ui.second.as_deref_mut().unwrap()
            };
            ui_state.revert_confirm = None;
            ui_state.composer.clear();
            ui_state.stick_bottom = true;
        }
        self.agent.error = None;
        self.agent.run_error = None;
        let model = self.model_for_session(target.as_deref());
        self.agent_cmd.send(Cmd::Send {
            text,
            model,
            agent: self.settings.agent.clone(),
            variant: self.reasoning_variant(),
            images,
        });
    }

    /// Route an action that came from split pane B. Sends and session picks
    /// stay inside that pane; everything else falls through to the shared
    /// handler.
    fn handle_pane_action(&mut self, pane: usize, action: AgentAction) {
        if pane == 0 {
            self.handle_agent_actions(vec![action]);
            return;
        }
        match action {
            AgentAction::Send => self.submit_pane_send(1),
            AgentAction::SelectSession(id) => {
                self.handle_agent_actions(vec![AgentAction::SelectInPane { pane: 1, id }]);
            }
            AgentAction::NewSession => {
                self.agent_ui.focused_pane = 1;
                self.pending_new_pane = 1;
                self.agent_cmd.send(Cmd::NewSession);
            }
            AgentAction::Suggest(text) => {
                if let Some(second) = self.agent_ui.second.as_deref_mut() {
                    second.composer = text;
                    second.focus_composer = true;
                }
            }
            AgentAction::EditPrompt(idx) => {
                let id = self.agent_ui.pane_sessions[1].clone();
                let msg = id.as_deref().and_then(|id| {
                    self.agent
                        .store
                        .messages_for(id)
                        .into_iter()
                        .nth(idx)
                        .or_else(|| {
                            (self.agent.active.as_deref() == Some(id))
                                .then(|| self.agent.messages.get(idx).cloned())
                                .flatten()
                        })
                });
                if let Some(msg) = msg {
                    if let Some(second) = self.agent_ui.second.as_deref_mut() {
                        second.composer = msg.plain_text();
                        second.focus_composer = true;
                    }
                }
            }
            other => self.handle_agent_actions(vec![other]),
        }
    }

    fn save_agent_store(&mut self) {
        self.agent.store.save();
        self.agent_store_dirty = false;
        self.agent_store_saved_at = Instant::now();
    }

    fn handle_agent_actions(&mut self, actions: Vec<AgentAction>) {
        for action in actions {
            match action {
                AgentAction::NewSession => {
                    if self.agent_ui.split && self.agent_ui.focused_pane == 1 {
                        self.pending_new_pane = 1;
                    } else {
                        self.pending_new_pane = 0;
                    }
                    self.agent_cmd.send(Cmd::NewSession);
                }
                AgentAction::SelectSession(id) => {
                    self.agent_ui.pane_sessions[0] = Some(id.clone());
                    if self.agent.active.as_deref() != Some(id.as_str()) {
                        self.agent.messages.clear();
                        self.agent.todos.clear();
                        self.agent.messages_loading = true;
                        self.agent.run_error = None;
                    }
                    self.agent.active = Some(id.clone());
                    self.agent.run = crate::agent::RunStatus::Idle;
                    self.agent_cmd.send(Cmd::SelectSession(id));
                    self.remember_session();
                }
                AgentAction::DeleteSession(id) => {
                    if let Some(rec) = self.agent.store.remove(&id) {
                        let _ = rec;
                    }
                    if self.agent_ui.pane_sessions[0].as_deref() == Some(id.as_str()) {
                        self.agent_ui.pane_sessions[0] = None;
                    }
                    if self.agent_ui.pane_sessions[1].as_deref() == Some(id.as_str()) {
                        self.agent_ui.pane_sessions[1] = None;
                    }
                    self.save_agent_store();
                    self.agent_cmd.send(Cmd::DeleteSession(id));
                }
                AgentAction::ToggleSplit => {
                    if !self.agent_ui.split {
                        let active = self.agent.active.clone();
                        let other = self
                            .agent
                            .store
                            .filtered("")
                            .iter()
                            .map(|r| r.id.clone())
                            .find(|id| Some(id) != active.as_ref());
                        let templates = self.agent_ui.templates.clone();
                        let mention_files = self.agent_ui.mention_files.clone();
                        self.agent_ui
                            .toggle_split(active.as_deref(), other.as_deref());
                        if let Some(second) = self.agent_ui.second.as_deref_mut() {
                            second.templates = templates;
                            second.mention_files = mention_files;
                        }
                    } else {
                        self.agent_ui.toggle_split(None, None);
                    }
                }
                AgentAction::RenameSessionTo { id, title } => {
                    self.agent.store.rename(&id, &title);
                    self.settings
                        .session_titles
                        .insert(id.clone(), title.clone());
                    self.save_user_settings();
                    self.agent.titles = self.settings.session_titles.clone();
                    self.save_agent_store();
                }
                AgentAction::RestoreSession(record) => {
                    self.agent.store.restore(*record);
                    self.save_agent_store();
                    self.agent_cmd.send(Cmd::Refresh);
                }
                AgentAction::SelectInPane { pane, id } => {
                    let pane = pane.min(1);
                    self.agent_ui.select_in_pane(pane, &id);
                    if self.agent.active.as_deref() != Some(id.as_str()) {
                        self.agent.messages.clear();
                        self.agent.todos.clear();
                        self.agent.messages_loading = true;
                        self.agent.run_error = None;
                    }
                    self.agent.active = Some(id.clone());
                    self.agent.run = crate::agent::RunStatus::Idle;
                    self.agent_cmd.send(Cmd::SelectSession(id));
                    self.remember_session();
                }
                AgentAction::Pane { pane, action } => {
                    self.handle_pane_action(pane, *action);
                }
                AgentAction::Refresh => self.agent_cmd.send(Cmd::Refresh),
                AgentAction::Restart => {
                    self.agent.status = crate::agent::AgentStatus::Starting;
                    self.agent.error = None;
                    self.agent.signout_error = None;
                    self.agent.signout_pending = false;
                    self.agent_cmd.send(Cmd::Restart);
                }
                AgentAction::AttachPaths(paths) => {
                    for path in paths {
                        match crate::ui::agent_panel::attachment_from_file(&path) {
                            Ok(att) => self.agent_ui.attachments.push(att),
                            Err(err) => self.toast(err, true),
                        }
                    }
                }
                AgentAction::PasteClipboard => {
                    if let Some((w, h, rgba)) = crate::clipboard::image() {
                        self.agent_ui
                            .attachments
                            .push(crate::ui::agent_panel::Attachment {
                                name: format!("pasted-image-{w}x{h}.png"),
                                content: String::new(),
                                image: Some(crate::ui::agent_panel::ImageAttachment {
                                    width: w,
                                    height: h,
                                    rgba: std::sync::Arc::new(rgba.clone()),
                                    png: std::sync::Arc::new(
                                        crate::image_util::clipboard_png(w, h, &rgba)
                                            .unwrap_or_default(),
                                    ),
                                }),
                                texture: None,
                            });
                    } else {
                        let files = crate::clipboard::files();
                        if !files.is_empty() {
                            for path in files {
                                if let Ok(att) = crate::ui::agent_panel::attachment_from_file(&path)
                                {
                                    self.agent_ui.attachments.push(att);
                                }
                            }
                        }
                    }
                }
                AgentAction::AttachFile => {
                    if let Some(files) = rfd::FileDialog::new()
                        .set_title("Attach files")
                        .pick_files()
                    {
                        for path in files {
                            match crate::ui::agent_panel::attachment_from_file(&path) {
                                Ok(att) => self.agent_ui.attachments.push(att),
                                Err(err) => self.toast(err, true),
                            }
                        }
                    }
                }
                AgentAction::RemoveAttachment(idx) => {
                    if idx < self.agent_ui.attachments.len() {
                        self.agent_ui.attachments.remove(idx);
                    }
                }
                AgentAction::Send => self.submit_pane_send(0),
                AgentAction::KeepChange { path, fp } => {
                    let session = self.agent.active.clone().unwrap_or_default();
                    self.agent_ui
                        .reviewed
                        .insert(format!("{session}|{path}|{fp}"));
                }
                AgentAction::RejectChange { path, fp } => {
                    let session = self.agent.active.clone().unwrap_or_default();
                    let entries = crate::ui::agent_panel::derive_changes(&self.agent.messages);
                    if let Some(entry) = entries.iter().find(|e| e.path == path) {
                        match crate::ui::agent_panel::revert(entry, self.workspace.as_deref()) {
                            Ok(msg) => {
                                self.agent_ui
                                    .reviewed
                                    .insert(format!("{session}|{path}|{fp}"));
                                self.reload_panel_file(&path);
                                self.toast(msg, false);
                            }
                            Err(err) => self.toast(err, true),
                        }
                    }
                }
                AgentAction::KeepAllChanges => {
                    let session = self.agent.active.clone().unwrap_or_default();
                    for entry in crate::ui::agent_panel::derive_changes(&self.agent.messages) {
                        self.agent_ui
                            .reviewed
                            .insert(format!("{session}|{}|{}", entry.path, entry.fp));
                    }
                }
                AgentAction::RejectAllChanges => {
                    let session = self.agent.active.clone().unwrap_or_default();
                    let mut reverted = 0;
                    let mut failed = 0;
                    for entry in crate::ui::agent_panel::derive_changes(&self.agent.messages) {
                        let key = format!("{session}|{}|{}", entry.path, entry.fp);
                        if self.agent_ui.reviewed.contains(&key) {
                            continue;
                        }
                        match crate::ui::agent_panel::revert(&entry, self.workspace.as_deref()) {
                            Ok(_) => {
                                self.agent_ui.reviewed.insert(key);
                                self.reload_panel_file(&entry.path);
                                reverted += 1;
                            }
                            Err(_) => failed += 1,
                        }
                    }
                    if reverted > 0 {
                        self.toast(format!("Reverted {reverted} file(s)"), false);
                    }
                    if failed > 0 {
                        self.toast(
                            format!("{failed} file(s) left as the agent wrote them"),
                            true,
                        );
                    }
                }
                AgentAction::OpenFile(path) => {
                    let abs = self
                        .workspace
                        .clone()
                        .map(|root| root.join(&path))
                        .unwrap_or_else(|| std::path::PathBuf::from(&path));
                    if abs.is_file() {
                        self.open_file(abs, None, None);
                    }
                }
                AgentAction::OpenLink(target) => {
                    let mut bases = Vec::new();
                    if let Some(ws) = self.workspace.clone() {
                        bases.push(ws);
                    }
                    bases.push(self.workspace_cwd());
                    self.open_link_target(&target, &bases);
                }
                AgentAction::ExportChat => self.export_chat(),
                AgentAction::TogglePin(id) => {
                    if let Some(pos) = self.settings.pinned_sessions.iter().position(|p| p == &id) {
                        self.settings.pinned_sessions.remove(pos);
                        self.agent.store.set_pinned(&id, false);
                    } else {
                        self.settings.pinned_sessions.push(id.clone());
                        self.agent.store.set_pinned(&id, true);
                    }
                    self.save_user_settings();
                    self.agent_store_dirty = true;
                }
                AgentAction::RenameSession(id) => {
                    let current = self
                        .agent
                        .title_for(&id)
                        .unwrap_or("Untitled session")
                        .to_string();
                    self.rename_session = Some((id, current));
                    self.rename_focus = true;
                }
                AgentAction::RetryLast => {
                    if let Some(text) = self
                        .agent
                        .messages
                        .iter()
                        .rev()
                        .find(|m| m.is_user())
                        .map(|m| m.plain_text())
                    {
                        self.agent_ui.stick_bottom = true;
                        self.agent.error = None;
                        self.agent.run_error = None;
                        let model = self.model_for_session(self.agent.active.as_deref());
                        self.agent_cmd.send(Cmd::Send {
                            text,
                            model,
                            agent: self.settings.agent.clone(),
                            variant: self.reasoning_variant(),
                            images: Vec::new(),
                        });
                    }
                }
                AgentAction::EditPrompt(idx) => {
                    if let Some(msg) = self.agent.messages.get(idx) {
                        self.agent_ui.composer = msg.plain_text();
                        self.agent_ui.focus_composer = true;
                    }
                }
                AgentAction::Abort => self.agent_cmd.send(Cmd::Abort),
                AgentAction::Permission {
                    session,
                    permission,
                    response,
                } => {
                    self.agent_cmd.send(Cmd::Permission {
                        session,
                        permission,
                        response,
                    });
                }
                AgentAction::AddModel => self.open_add_model(false),
                AgentAction::AddProvider => self.open_add_model(true),
                AgentAction::SetModel(m) => {
                    let choice = Some(m.choice());
                    if let Some(id) = self.agent.active.clone() {
                        self.agent.store.set_model(&id, choice.clone());
                        self.save_agent_store();
                    }
                    self.settings.model = if m.provider_id.is_empty() && m.model_id.is_empty() {
                        None
                    } else {
                        Some(m.choice())
                    };
                    self.save_user_settings();
                }
                AgentAction::ApplyPending(id) => match self.pending_edits.apply(id) {
                    Ok(edit) => {
                        crate::checkpoints::reload_buffers(
                            &mut self.open,
                            std::slice::from_ref(&edit.path),
                        );
                        self.agent_ui.pending_edits = self.pending_edits.edits().to_vec();
                        self.sync_pending_to_panes();
                        self.toast(format!("Applied {}", edit.rel), false);
                    }
                    Err(err) => self.toast(err, true),
                },
                AgentAction::RejectPending(id) => match self.pending_edits.reject(id) {
                    Ok(edit) => {
                        crate::checkpoints::reload_buffers(
                            &mut self.open,
                            std::slice::from_ref(&edit.path),
                        );
                        self.agent_ui.pending_edits = self.pending_edits.edits().to_vec();
                        self.sync_pending_to_panes();
                        self.toast(format!("Rejected {}", edit.rel), false);
                    }
                    Err(err) => self.toast(err, true),
                },
                AgentAction::ApplyAllPending => {
                    let session = self.agent.active.clone();
                    let (done, errors) = self.pending_edits.apply_all(session.as_deref());
                    let paths: Vec<std::path::PathBuf> =
                        done.iter().map(|e| e.path.clone()).collect();
                    crate::checkpoints::reload_buffers(&mut self.open, &paths);
                    self.agent_ui.pending_edits = self.pending_edits.edits().to_vec();
                    self.sync_pending_to_panes();
                    if !done.is_empty() {
                        self.toast(format!("Applied {} file(s)", done.len()), false);
                    }
                    if let Some(err) = errors.into_iter().next() {
                        self.toast(err, true);
                    }
                }
                AgentAction::RejectAllPending => {
                    let session = self.agent.active.clone();
                    let done = self.pending_edits.reject_all(session.as_deref());
                    let paths: Vec<std::path::PathBuf> =
                        done.iter().map(|e| e.path.clone()).collect();
                    crate::checkpoints::reload_buffers(&mut self.open, &paths);
                    self.agent_ui.pending_edits = self.pending_edits.edits().to_vec();
                    self.sync_pending_to_panes();
                    if !done.is_empty() {
                        self.toast(format!("Rejected {} file(s)", done.len()), false);
                    }
                }
                AgentAction::SetReasoning(variant) => {
                    self.settings.reasoning = variant;
                    self.save_user_settings();
                }
                AgentAction::SetAgent(name) => {
                    self.settings.agent = Some(name);
                    self.save_user_settings();
                }
                AgentAction::ClearError => {
                    self.agent.error = None;
                    self.agent.run_error = None;
                }
                AgentAction::OpenSettings => self.settings_tab.open(),
                AgentAction::Suggest(text) => {
                    self.agent_ui.composer = text;
                    self.agent_ui.focus_composer = true;
                }
                AgentAction::SignIn => {
                    self.agent.signin.begin();
                    self.agent_ui.stick_bottom = true;
                    self.agent.signout_error = None;
                    self.agent.signout_pending = false;
                    self.agent_cmd.send(Cmd::SignIn);
                }
                AgentAction::CancelSignIn => {
                    self.agent.signin.cancel();
                    self.agent_cmd.send(Cmd::CancelSignIn);
                }
                AgentAction::OpenSignInUrl(url) => match crate::update::open_url(&url) {
                    Ok(()) => self.agent.signin.browser_error = None,
                    Err(e) => self.agent.signin.browser_error = Some(e),
                },
                AgentAction::RetrySignOut => {
                    self.agent.signout_pending = true;
                    self.agent.signout_error = None;
                    self.agent_cmd.send(Cmd::SignOut);
                }
                AgentAction::ForceSignOut => {
                    self.agent.signout_pending = true;
                    self.agent.signout_error = None;
                    self.agent_cmd.send(Cmd::ForceSignOut);
                }
                AgentAction::InstallKilo => self.agent_cmd.send(Cmd::InstallKilo),
                AgentAction::RevertTurn(id) => match self.checkpoints.revert(id) {
                    Ok(outcome) => {
                        crate::checkpoints::reload_buffers(&mut self.open, &outcome.paths);
                        self.agent_ui.turn_checkpoints =
                            self.checkpoints.view_for(self.agent.active.as_deref());
                        let msg = if outcome.files.len() == 1 {
                            format!("Reverted {} to its pre-turn content", outcome.files[0])
                        } else {
                            format!(
                                "Reverted {} files to their pre-turn content",
                                outcome.files.len()
                            )
                        };
                        self.toast(msg, false);
                    }
                    Err(err) => self.toast(err, true),
                },
            }
        }
    }

    /// Run an editor selection action through the agent panel: Ask and Send
    /// pre-fill the composer, Explain and Fix send right away.
    fn selection_agent_action(
        &mut self,
        idx: usize,
        action: crate::ui::agent_panel::SelectionAction,
    ) {
        let workspace = self.workspace.clone();
        let Some((text, path, start_line, end_line)) = self.open.get(idx).and_then(|file| {
            let (a, b) = file.buffer.selection()?;
            let text = file.buffer.selected_text();
            if text.trim().is_empty() {
                return None;
            }
            let (lo, hi) = if (a.line, a.col) <= (b.line, b.col) {
                (a, b)
            } else {
                (b, a)
            };
            let end_line = if hi.col == 0 && hi.line > lo.line {
                hi.line
            } else {
                hi.line + 1
            };
            let path = file.buffer.path.as_deref().map(|p| {
                workspace
                    .as_deref()
                    .and_then(|root| p.strip_prefix(root).ok())
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|| p.display().to_string())
            });
            Some((text, path, lo.line + 1, end_line))
        }) else {
            return;
        };
        let req = crate::ui::agent_panel::SelectionRequest {
            action,
            path,
            start_line,
            end_line,
            text,
        };
        let send = crate::ui::agent_panel::apply_selection_action(&mut self.agent_ui, &req);
        self.agent_open = true;
        if let Some(act) = send {
            self.handle_agent_actions(vec![act]);
        }
    }

    /// Consumes a global shortcut from this frame's input. Windows still
    /// emits the letter as `Event::Text` while Alt is held, so the character
    /// right after the key is dropped too and never reaches the editor buffer.
    fn consume_shortcut(
        ctx: &egui::Context,
        key: egui::Key,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> bool {
        ctx.input_mut(|i| {
            let mut fired = false;
            let mut eat_text = false;
            i.events.retain(|event| match event {
                egui::Event::Key {
                    key: k,
                    pressed: true,
                    modifiers,
                    ..
                } if *k == key
                    && modifiers.command == ctrl
                    && modifiers.shift == shift
                    && modifiers.alt == alt =>
                {
                    fired = true;
                    eat_text = alt;
                    false
                }
                egui::Event::Text(text) if eat_text && text.chars().count() == 1 => {
                    eat_text = false;
                    false
                }
                _ => {
                    eat_text = false;
                    true
                }
            });
            fired
        })
    }

    /// Removes the second key of a Ctrl+K chord (and the text egui would type
    /// for it) so the chord's letter never lands in the editor buffer.
    fn consume_chord_key(ctx: &egui::Context, key: egui::Key) {
        ctx.input_mut(|i| {
            let mut eat_text = false;
            i.events.retain(|event| match event {
                egui::Event::Key {
                    key: k,
                    pressed: true,
                    ..
                } if *k == key && !eat_text => {
                    eat_text = true;
                    false
                }
                egui::Event::Text(text) if eat_text && text.chars().count() == 1 => {
                    eat_text = false;
                    false
                }
                _ => {
                    eat_text = false;
                    true
                }
            });
        });
    }

    /// Remember the active tab's path at the front of the MRU list whenever
    /// the editor's focus lands on a different tab.
    fn track_mru(&mut self) {
        let current = self
            .active
            .and_then(|i| self.open.get(i))
            .and_then(|f| f.buffer.path.clone());
        if current != self.last_active_path {
            self.last_active_path = current.clone();
            if let Some(path) = current {
                self.mru.retain(|p| p != &path);
                self.mru.insert(0, path);
                self.mru.truncate(64);
            }
        }
    }

    /// Every open tab (both panes) in most-recently-used order.
    fn tab_switcher_order(&self) -> Vec<PathBuf> {
        let mut open: Vec<PathBuf> = Vec::new();
        for f in self
            .open
            .iter()
            .chain(self.second.iter().flat_map(|p| p.open.iter()))
        {
            if let Some(p) = f.buffer.path.clone() {
                if !open.contains(&p) {
                    open.push(p);
                }
            }
        }
        let keys: Vec<String> = open.iter().map(|p| self.rel_key(p)).collect();
        let mru_keys: Vec<String> = self.mru.iter().map(|p| self.rel_key(p)).collect();
        let mut out = Vec::new();
        for key in palette::mru_order(&keys, &mru_keys) {
            if let Some(path) = open
                .iter()
                .zip(keys.iter())
                .find(|(_, k)| k.as_str() == key.as_str())
                .map(|(p, _)| p.clone())
            {
                out.push(path);
            }
        }
        out
    }

    fn open_switcher(&mut self, reverse: bool) {
        let paths = self.tab_switcher_order();
        if paths.len() <= 1 {
            return;
        }
        let n = paths.len();
        self.switcher.order = paths.iter().map(|p| self.rel_key(p)).collect();
        self.switcher.selected = if reverse { n - 1 } else { 1 };
        self.switcher.open = true;
        self.switcher_paths = paths;
    }

    fn cycle_switcher(&mut self, step: i32) {
        let n = self.switcher.order.len();
        if n == 0 {
            return;
        }
        let n_i = n as i32;
        self.switcher.selected =
            (((self.switcher.selected as i32 + step) % n_i + n_i) % n_i) as usize;
    }

    fn commit_switcher(&mut self) {
        let path = self.switcher_paths.get(self.switcher.selected).cloned();
        self.switcher.open = false;
        self.switcher.selected = 0;
        self.switcher.order.clear();
        self.switcher_paths.clear();
        let Some(path) = path else {
            return;
        };
        if let Some(i) = self
            .open
            .iter()
            .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
        {
            self.settings_tab.show_file();
            self.active = Some(i);
            self.want_editor_focus = true;
        } else if self.second.as_ref().is_some_and(|p| {
            p.open
                .iter()
                .any(|f| f.buffer.path.as_deref() == Some(path.as_path()))
        }) {
            self.focus_second();
            if let Some(i) = self
                .open
                .iter()
                .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
            {
                self.settings_tab.show_file();
                self.active = Some(i);
                self.want_editor_focus = true;
            }
        }
    }

    /// Handle Ctrl+Tab: opens the MRU switcher on press, cycles while held,
    /// and switches on Enter or when Ctrl is released. Esc cancels.
    fn handle_tab_switcher(&mut self, ctx: &egui::Context, cmd: bool) -> bool {
        let keys = crate::keymap::Keymap::from_settings(&self.settings);
        let pressed = |key: egui::Key| ctx.input(|i| i.key_pressed(key));
        let shift = ctx.input(|i| i.modifiers.shift);
        let alt = ctx.input(|i| i.modifiers.alt);
        let forward = keys.hit("next_tab", cmd, shift, alt, |k| pressed(k));
        let back = keys.hit("prev_tab", cmd, shift, alt, |k| pressed(k));
        let consume = |id: &str| match keys.chord(id) {
            Some(chord) => {
                Self::consume_shortcut(ctx, chord.key, chord.ctrl, chord.shift, chord.alt)
            }
            None => false,
        };
        if self.switcher.open {
            if pressed(egui::Key::Escape) {
                self.switcher.open = false;
                self.switcher.order.clear();
                self.switcher.selected = 0;
                self.switcher_paths.clear();
                return true;
            }
            if pressed(egui::Key::Enter) {
                self.commit_switcher();
                return true;
            }
            if forward || back {
                if forward {
                    consume("next_tab");
                    self.cycle_switcher(1);
                } else {
                    consume("prev_tab");
                    self.cycle_switcher(-1);
                }
                // Swallow the Tab press so it never moves focus.
                Self::consume_key_press(ctx, egui::Key::Tab);
                return true;
            }
            if pressed(egui::Key::ArrowDown) {
                self.cycle_switcher(1);
                return true;
            }
            if pressed(egui::Key::ArrowUp) {
                self.cycle_switcher(-1);
                return true;
            }
            if !cmd {
                self.commit_switcher();
            }
            return true;
        }
        if forward || back {
            if forward {
                consume("next_tab");
            } else {
                consume("prev_tab");
            }
            Self::consume_key_press(ctx, egui::Key::Tab);
            self.open_switcher(back);
            return true;
        }
        false
    }

    /// Drop every press/release of `key` from this frame's input.
    fn consume_key_press(ctx: &egui::Context, key: egui::Key) {
        ctx.input_mut(|i| {
            i.events
                .retain(|e| !matches!(e, egui::Event::Key { key: k, .. } if *k == key));
        });
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // While the settings page waits for a new chord, the key press
        // belongs to the rebind control.
        if settings_view::capturing(ctx) {
            return;
        }
        let (cmd, shift, alt) =
            ctx.input(|i| (i.modifiers.command, i.modifiers.shift, i.modifiers.alt));
        if self.handle_tab_switcher(ctx, cmd) {
            return;
        }
        let pressed = |key: egui::Key| ctx.input(|i| i.key_pressed(key));
        let keys = crate::keymap::Keymap::from_settings(&self.settings);
        let hit = |id: &str| keys.hit(id, cmd, shift, alt, |key| pressed(key));
        let consume = |id: &str| match keys.chord(id) {
            Some(chord) => {
                Self::consume_shortcut(ctx, chord.key, chord.ctrl, chord.shift, chord.alt)
            }
            None => false,
        };

        // VS Code's two-key chords: Ctrl+K arms the sequence, and whatever is
        // pressed next is consumed here so it cannot fire its own shortcut.
        // Both half-sequences can land in one frame when typing fast.
        let chord_key = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if *key != egui::Key::K => Some((*key, modifiers.command)),
                _ => None,
            })
        });
        if hit("nav_back") {
            self.nav_history(false);
            return;
        }
        if hit("nav_forward") {
            self.nav_history(true);
            return;
        }
        if cmd && !shift && !alt && pressed(egui::Key::K) {
            match chord_key {
                Some((key, key_cmd)) => {
                    Self::consume_chord_key(ctx, key);
                    self.run_chord(key, key_cmd);
                }
                None => self.chord_at = Some(std::time::Instant::now()),
            }
            return;
        }
        if let Some(at) = self.chord_at {
            let expired = at.elapsed() > Duration::from_millis(5000);
            let any_key = ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
            });
            if !expired && any_key {
                if let Some((key, key_cmd)) = chord_key {
                    self.chord_at = None;
                    Self::consume_chord_key(ctx, key);
                    self.run_chord(key, key_cmd);
                    return;
                }
            }
            if expired || any_key {
                self.chord_at = None;
            }
        }
        if hit("find_references") {
            self.find_references();
        }
        if hit("goto_definition") {
            self.goto_definition();
        }
        if !cmd && !shift && !alt && pressed(egui::Key::F2) {
            self.rename_symbol();
        }
        if cmd && !shift && !alt && pressed(egui::Key::I) {
            Self::consume_key_press(ctx, egui::Key::I);
            self.show_hover();
        }
        if cmd && !shift && !alt && pressed(egui::Key::Period) {
            Self::consume_key_press(ctx, egui::Key::Period);
            self.quick_fix();
        }
        if cmd && shift && !alt && pressed(egui::Key::Space) {
            Self::consume_key_press(ctx, egui::Key::Space);
            self.signature_help();
        }
        if self.api_open
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.api_open = false;
        }
        if consume("format_document") {
            self.format_active();
        }
        if hit("edit_with_ai") {
            self.begin_ai_edit();
        }
        if hit("workspace_symbols") {
            self.open_palette(PaletteMode::Workspace);
        } else if hit("go_to_symbol") {
            self.open_palette(PaletteMode::Symbols);
        } else if hit("command_palette") || pressed(egui::Key::F1) {
            self.open_palette(PaletteMode::Commands);
        } else if hit("quick_open") {
            self.open_palette(PaletteMode::Files);
        }
        if hit("workspace_search") {
            self.sidebar_open = true;
            self.sidebar_view = SidebarView::Search;
            self.search.focus = true;
        }
        if hit("explorer") {
            self.sidebar_open = true;
            self.set_sidebar_view(SidebarView::Files);
        }
        if hit("git_view") {
            self.sidebar_open = true;
            self.set_sidebar_view(SidebarView::Git);
        }
        if hit("api_panel") {
            self.api_open = !self.api_open;
        }
        if hit("select_theme") {
            self.open_palette(PaletteMode::Themes);
        }
        if hit("split_editor") {
            self.toggle_split();
        }
        if hit("problems") {
            self.toggle_problems();
        }
        if hit("toggle_breakpoint") {
            self.toggle_breakpoint_at_cursor();
        }
        if hit("debug_start") {
            self.debug_start_or_continue();
        }
        if hit("debug_step_over") {
            self.debug_step_over();
        }
        if hit("debug_step_out") {
            self.debug_step_out();
        }
        if hit("debug_stop") {
            self.debug_stop();
        }
        if Self::consume_shortcut(ctx, egui::Key::R, true, true, false) {
            self.run_test_at_cursor(ctx);
        }
        if Self::consume_shortcut(ctx, egui::Key::R, true, true, true) {
            self.run_all_tests(ctx);
        }
        if cmd && pressed(egui::Key::Num1) && self.second.is_some() && self.open_on_right {
            self.focus_second();
        }
        if cmd && pressed(egui::Key::Num2) && self.second.is_some() && !self.open_on_right {
            self.focus_second();
        }
        if hit("reopen_closed") {
            self.reopen_closed();
        }
        if hit("pin_tab") {
            self.toggle_pin_active();
        }
        if hit("save_all") {
            self.save_all();
        }
        if hit("go_to_line") {
            self.goto = Some(String::new());
        }
        if hit("zoom_in") {
            self.zoom_font(1.0);
        }
        if hit("zoom_out") {
            self.zoom_font(-1.0);
        }
        if hit("reset_zoom") {
            self.zoom_font(-1000.0);
        }
        if hit("open_folder") {
            self.choose_folder();
        }
        if hit("save_as") {
            self.save_as_active();
        }
        if hit("new_file") {
            self.new_untitled();
        }
        // F11 steps into a call while the debugger is paused; otherwise it is
        // the full-screen toggle (the two share the chord like VS Code does).
        if !cmd && !shift && !alt && pressed(egui::Key::F11) && self.debug.is_stopped() {
            self.debug_step_into();
        } else if hit("toggle_fullscreen") {
            self.toggle_fullscreen();
        }
        if hit("toggle_sidebar") {
            self.sidebar_open = !self.sidebar_open;
        }
        if hit("toggle_terminal") {
            self.toggle_terminal();
        }
        if hit("split_terminal") {
            self.toggle_terminal_split();
        }
        if self.terminal.visible && self.terminal.input_focused {
            if hit("prev_prompt") {
                self.terminal
                    .jump_prompt(crate::terminal::PromptStep::Previous);
            }
            if hit("next_prompt") {
                self.terminal.jump_prompt(crate::terminal::PromptStep::Next);
            }
            if hit("run_last_command") {
                self.terminal.reset_prompt_jump();
                self.terminal.run_last();
            }
            if hit("copy_last_command_output") {
                if let Some(text) = self.terminal.last_output() {
                    ctx.copy_text(text);
                }
            }
        }
        if hit("toggle_agent") {
            self.agent_open = !self.agent_open;
        }
        if hit("settings") {
            self.settings_tab.open();
        }
        if consume("word_wrap") {
            self.toggle_word_wrap();
        }
        if consume("toggle_minimap") {
            self.toggle_minimap();
        }
        if hit("close_tab") {
            if let Some(idx) = self.settings_tab.close_tab_shortcut(self.active) {
                self.request_close(idx);
            }
        }
        if hit("save") {
            self.save_active();
        }
        if cmd && alt && pressed(egui::Key::N) {
            self.agent_open = true;
            self.agent_cmd.send(Cmd::NewSession);
        }
        if cmd && pressed(egui::Key::PageDown) {
            self.cycle_editor_tab(1);
        }
        if cmd && pressed(egui::Key::PageUp) {
            self.cycle_editor_tab(-1);
        }
    }

    fn menu_popup<R>(
        ui: &mut Ui,
        theme: &crate::theme::Theme,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        crate::ui::sidebar::style_menu(ui, theme);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);
        add(ui)
    }

    // ---------------------------------------------------------------- menus
    /// VS Code's menu bar: the same menus, in the same order, with the same
    /// items wherever OxiCode can act on them.
    fn menu_bar(&mut self, ui: &mut Ui) {
        let theme = *theme::active();
        let gap = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing = egui::vec2(2.0, 0.0);
        {
            let style = ui.style_mut();
            style.spacing.button_padding = egui::vec2(6.0, 3.0);
            style
                .text_styles
                .insert(egui::TextStyle::Button, theme::ui_font(12.0));
            style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
            style.visuals.widgets.hovered.weak_bg_fill = theme.wash(12);
            style.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
            style.visuals.widgets.active.weak_bg_fill = theme.wash(18);
            style.visuals.widgets.active.bg_stroke = Stroke::NONE;
        }
        self.menu_file(ui, &theme);
        self.menu_edit(ui, &theme);
        self.menu_selection(ui, &theme);
        self.menu_view(ui, &theme);
        self.menu_go(ui, &theme);
        self.menu_run(ui, &theme);
        self.menu_terminal(ui, &theme);
        self.menu_help(ui, &theme);
        ui.spacing_mut().item_spacing = gap;
    }

    fn menu_file(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("File", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                if crate::ui::menu_item(ui, theme, "New Text File", "Ctrl+N", true) {
                    self.new_untitled();
                    ui.close();
                }
                let can_create = self.workspace.is_some();
                if crate::ui::menu_item(ui, theme, "New File…", "", can_create) {
                    self.start_creation(false);
                    ui.close();
                }
                crate::ui::menu_item(ui, theme, "New Window", "Ctrl+Shift+N", false);
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Open File…", "Ctrl+O", true) {
                    self.open_file_dialog();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Open Folder…", "Ctrl+K Ctrl+O", true) {
                    self.choose_folder();
                    ui.close();
                }
                let recents: Vec<PathBuf> = self
                    .settings
                    .recent_folders
                    .iter()
                    .take(10)
                    .map(PathBuf::from)
                    .collect();
                ui.menu_button("Open Recent", |ui| {
                    crate::ui::sidebar::style_menu(ui, theme);
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);
                    if recents.is_empty() {
                        crate::ui::menu_item(ui, theme, "No recent folders", "", false);
                    }
                    for path in recents {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path.display().to_string());
                        if crate::ui::menu_item(ui, theme, &name, "", true) {
                            self.set_workspace(path, true);
                            ui.close();
                        }
                    }
                });
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Save", "Ctrl+S", self.active.is_some()) {
                    self.save_active();
                    ui.close();
                }
                if crate::ui::menu_item(
                    ui,
                    theme,
                    "Save As…",
                    "Ctrl+Shift+S",
                    self.active.is_some(),
                ) {
                    self.save_as_active();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Save All", "Ctrl+K S", !self.open.is_empty()) {
                    self.save_all();
                    ui.close();
                }
                let autosave = self.settings.autosave;
                let label = if autosave {
                    "Auto Save ✓"
                } else {
                    "Auto Save"
                };
                if crate::ui::menu_item(ui, theme, label, "", true) {
                    self.settings.autosave = !autosave;
                    self.save_user_settings();
                    self.toast(
                        format!("Auto Save {}", if autosave { "off" } else { "on" }),
                        false,
                    );
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Revert File", "", self.active.is_some()) {
                    if let Some(idx) = self.active {
                        self.revert_tab(idx);
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "File History…", "", self.active.is_some()) {
                    self.open_file_history();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Open Trash…", "", true) {
                    self.trash.open();
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Close Editor", "Ctrl+W", self.active.is_some())
                {
                    if let Some(idx) = self.active {
                        self.request_close(idx);
                    }
                    ui.close();
                }
                let has_folder = self.workspace.is_some();
                if crate::ui::menu_item(ui, theme, "Close Folder", "Ctrl+K F", has_folder) {
                    self.close_folder();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Close Window", "Alt+F4", true) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if crate::ui::menu_item(ui, theme, "Exit", "", true) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }

    fn menu_edit(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("Edit", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                let editing = self.active.is_some();
                if crate::ui::menu_item(ui, theme, "Undo", "Ctrl+Z", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.undo();
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Redo", "Ctrl+Y", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.redo();
                    }
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Cut", "Ctrl+X", editing) {
                    if let Some(b) = self.active_buffer() {
                        if b.has_selection() {
                            let text = b.selected_text();
                            ui.ctx().copy_text(text);
                            b.delete_selection();
                        } else {
                            let text = format!("{}\n", b.line(b.cursor.line));
                            ui.ctx().copy_text(text);
                            b.delete_line();
                        }
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Copy", "Ctrl+C", editing) {
                    if let Some(b) = self.active_buffer() {
                        let text = if b.has_selection() {
                            b.selected_text()
                        } else {
                            format!("{}\n", b.line(b.cursor.line))
                        };
                        ui.ctx().copy_text(text);
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Paste", "Ctrl+V", editing) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Find", "Ctrl+F", editing) {
                    self.show_find(false);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Replace", "Ctrl+H", editing) {
                    self.show_find(true);
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Find in Files", "Ctrl+Shift+F", true) {
                    self.sidebar_open = true;
                    self.set_sidebar_view(SidebarView::Search);
                    self.search.focus = true;
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Replace in Files", "Ctrl+Shift+H", true) {
                    self.sidebar_open = true;
                    self.set_sidebar_view(SidebarView::Search);
                    self.search.focus = true;
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Toggle Line Comment", "Ctrl+/", editing) {
                    self.comment_active_toggle();
                    ui.close();
                }
                crate::ui::menu_item(ui, theme, "Toggle Block Comment", "Shift+Alt+A", false);
            });
        });
    }

    fn menu_selection(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("Selection", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                let editing = self.active.is_some();
                if crate::ui::menu_item(ui, theme, "Select All", "Ctrl+A", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.select_all();
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Expand Line Selection", "Ctrl+L", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.select_line();
                    }
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Copy Line Up", "Shift+Alt+Up", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.duplicate_line_up();
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Copy Line Down", "Shift+Alt+Down", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.duplicate_line();
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Move Line Up", "Alt+Up", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.move_lines(false);
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Move Line Down", "Alt+Down", editing) {
                    if let Some(b) = self.active_buffer() {
                        b.move_lines(true);
                    }
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                crate::ui::menu_item(ui, theme, "Add Cursor Above", "Ctrl+Alt+Up", false);
                crate::ui::menu_item(ui, theme, "Add Cursor Below", "Ctrl+Alt+Down", false);
                if crate::ui::menu_item(ui, theme, "Add Next Occurrence", "Ctrl+D", editing) {
                    if let Some(b) = self.active_buffer() {
                        editor_view::select_next_occurrence(b);
                    }
                    ui.close();
                }
                crate::ui::menu_item(ui, theme, "Select All Occurrences", "Ctrl+Shift+L", false);
                crate::ui::menu_gap(ui);
                crate::ui::menu_item(ui, theme, "Column Selection Mode", "", false);
            });
        });
    }

    fn menu_view(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("View", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                if crate::ui::menu_item(ui, theme, "Command Palette…", "Ctrl+Shift+P", true) {
                    self.open_palette(PaletteMode::Commands);
                    ui.close();
                }
                let preview = self.preview.open;
                if crate::ui::menu_item(
                    ui,
                    theme,
                    if preview { "Preview ✓" } else { "Preview" },
                    "Ctrl+K V",
                    true,
                ) {
                    self.preview.toggle();
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                ui.menu_button("Appearance", |ui| {
                    crate::ui::sidebar::style_menu(ui, theme);
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);
                    if crate::ui::menu_item(ui, theme, "Full Screen", "F11", true) {
                        self.toggle_fullscreen();
                        ui.close();
                    }
                    if crate::ui::menu_item(ui, theme, "Zen Mode", "Ctrl+K Z", true) {
                        self.toggle_zen();
                        ui.close();
                    }
                    let side = self.sidebar_open;
                    if crate::ui::menu_item(
                        ui,
                        theme,
                        if side { "Side Bar ✓" } else { "Side Bar" },
                        "Ctrl+B",
                        true,
                    ) {
                        self.sidebar_open = !side;
                        ui.close();
                    }
                    let panel = self.agent_open;
                    if crate::ui::menu_item(
                        ui,
                        theme,
                        if panel { "Panel ✓" } else { "Panel" },
                        "Ctrl+J",
                        true,
                    ) {
                        self.agent_open = !panel;
                        ui.close();
                    }
                    ui.menu_button("Editor Layout", |ui| {
                        crate::ui::sidebar::style_menu(ui, theme);
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 1.0);
                        let split = self.second.is_some();
                        if crate::ui::menu_item(
                            ui,
                            theme,
                            if split {
                                "Split Editor ✓"
                            } else {
                                "Split Editor"
                            },
                            "Ctrl+\\",
                            true,
                        ) {
                            self.toggle_split();
                            ui.close();
                        }
                        if crate::ui::menu_item(ui, theme, "Single Column", "", split) {
                            self.toggle_split();
                            ui.close();
                        }
                        let below = self.settings.split_below;
                        if crate::ui::menu_item(
                            ui,
                            theme,
                            if below {
                                "Stack Below ✓"
                            } else {
                                "Stack Below"
                            },
                            "",
                            true,
                        ) {
                            self.settings.split_below = !below;
                            self.save_user_settings();
                            ui.close();
                        }
                    });
                });
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Explorer", "Ctrl+Shift+E", true) {
                    self.sidebar_open = true;
                    self.set_sidebar_view(SidebarView::Files);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Search", "Ctrl+Shift+F", true) {
                    self.sidebar_open = true;
                    self.set_sidebar_view(SidebarView::Search);
                    self.search.focus = true;
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Source Control", "Ctrl+Shift+G", true) {
                    self.sidebar_open = true;
                    self.set_sidebar_view(SidebarView::Git);
                    self.refresh_git();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "API Client", "Ctrl+Shift+A", true) {
                    self.api_open = true;
                    ui.close();
                }
                crate::ui::menu_item(ui, theme, "Run", "Ctrl+Shift+D", false);
                crate::ui::menu_item(ui, theme, "Extensions", "Ctrl+Shift+X", false);
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Terminal", "Ctrl+`", true) {
                    self.toggle_terminal();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Problems", "Ctrl+Shift+M", true) {
                    self.toggle_problems();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Test Results", "", true) {
                    self.toggle_tests();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Run Test at Cursor", "Ctrl+Shift+R", true) {
                    let ctx = ui.ctx().clone();
                    self.run_test_at_cursor(&ctx);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Run All Tests", "Ctrl+Shift+Alt+R", true) {
                    let ctx = ui.ctx().clone();
                    self.run_all_tests(&ctx);
                    ui.close();
                }
                crate::ui::menu_item(ui, theme, "Output", "Ctrl+Shift+U", false);
                crate::ui::menu_item(ui, theme, "Debug Console", "Ctrl+Shift+Y", false);
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Fold Region", "Ctrl+Shift+[", true) {
                    self.fold_active(FoldAction::Here);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Unfold Region", "Ctrl+Shift+]", true) {
                    self.fold_active(FoldAction::UnfoldHere);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Fold All", "Ctrl+K Ctrl+0", true) {
                    self.fold_active(FoldAction::All);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Unfold All", "Ctrl+K Ctrl+J", true) {
                    self.fold_active(FoldAction::UnfoldAll);
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                let wrap = self.settings.word_wrap;
                if crate::ui::menu_item(
                    ui,
                    theme,
                    if wrap { "Word Wrap ✓" } else { "Word Wrap" },
                    "Alt+Z",
                    true,
                ) {
                    self.toggle_word_wrap();
                    ui.close();
                }
            });
        });
    }

    fn menu_go(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("Go", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                let back = self.can_nav(false);
                let forward = self.can_nav(true);
                if crate::ui::menu_item(ui, theme, "Back", "Alt+Left", back) {
                    self.nav_history(false);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Forward", "Alt+Right", forward) {
                    self.nav_history(true);
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Go to File…", "Ctrl+P", true) {
                    self.open_palette(PaletteMode::Files);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Go to Symbol in Workspace…", "Ctrl+T", true) {
                    self.open_palette(PaletteMode::Workspace);
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Go to Symbol in File…", "Ctrl+Shift+O", true)
                {
                    self.open_palette(PaletteMode::Symbols);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Go to Definition", "F12", true) {
                    self.goto_definition();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Go to References", "Shift+F12", true) {
                    self.find_references();
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Go to Line/Column…", "Ctrl+G", true) {
                    self.goto = Some(String::new());
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                let many = self.open.len() > 1;
                if crate::ui::menu_item(ui, theme, "Go to Next Editor", "Ctrl+PageDown", many) {
                    if let Some(idx) = self.active {
                        self.active = Some((idx + 1) % self.open.len());
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Go to Previous Editor", "Ctrl+PageUp", many) {
                    if let Some(idx) = self.active {
                        self.active = Some((idx + self.open.len() - 1) % self.open.len());
                    }
                    ui.close();
                }
            });
        });
    }

    fn menu_run(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("Run", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                crate::ui::menu_item(ui, theme, "Start Debugging", "F5", false);
                crate::ui::menu_item(ui, theme, "Run Without Debugging", "Ctrl+F5", false);
                crate::ui::menu_item(ui, theme, "Stop Debugging", "Shift+F5", false);
                crate::ui::menu_gap(ui);
                crate::ui::menu_item(ui, theme, "Open Configurations", "", false);
                crate::ui::menu_item(ui, theme, "Add Configuration…", "", false);
                crate::ui::menu_gap(ui);
                crate::ui::menu_item(ui, theme, "Toggle Breakpoint", "F9", false);
                crate::ui::menu_item(ui, theme, "New Breakpoint", "", false);
            });
        });
    }

    fn menu_terminal(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("Terminal", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                if crate::ui::menu_item(ui, theme, "New Terminal", "Ctrl+Shift+`", true) {
                    if !self.terminal.visible {
                        self.toggle_terminal();
                    }
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Split Terminal", "Ctrl+Shift+5", true) {
                    self.toggle_terminal_split();
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Run Task…", "", true) {
                    self.open_task_palette();
                    ui.close();
                }
                crate::ui::menu_item(ui, theme, "Run Build Task…", "", false);
                crate::ui::menu_item(ui, theme, "Show Running Terminals and Tasks", "", false);
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Toggle Terminal", "Ctrl+`", true) {
                    self.toggle_terminal();
                    ui.close();
                }
            });
        });
    }

    fn menu_help(&mut self, ui: &mut Ui, theme: &crate::theme::Theme) {
        ui.menu_button("Help", |ui| {
            Self::menu_popup(ui, theme, |ui| {
                if crate::ui::menu_item(ui, theme, "Welcome", "", true) {
                    self.close_all_tabs();
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Documentation", "", true) {
                    let url = "https://github.com/slickmagic19/OxiCode#readme";
                    self.open_external_link(url);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Release Notes", "", true) {
                    let url = crate::update::releases_page(crate::update::REPO);
                    self.open_external_link(&url);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "Keyboard Shortcuts", "Ctrl+K Ctrl+R", true) {
                    self.open_palette(PaletteMode::Commands);
                    ui.close();
                }
                crate::ui::menu_gap(ui);
                if crate::ui::menu_item(ui, theme, "Check for Updates", "", true) {
                    self.updater.check();
                    self.toast("Checking for updates…", false);
                    ui.close();
                }
                if crate::ui::menu_item(ui, theme, "About OxiCode", "", true) {
                    self.settings_tab.open();
                    self.settings_page = settings_view::Page::Application;
                    ui.close();
                }
            });
        });
    }

    /// The focused editor's buffer, when there is one.
    fn active_buffer(&mut self) -> Option<&mut crate::editor::Buffer> {
        let idx = self.active?;
        self.open.get_mut(idx).map(|f| &mut f.buffer)
    }

    fn show_find(&mut self, replace: bool) {
        if let Some(idx) = self.active {
            let view = &mut self.open[idx].view;
            view.find_open = true;
            view.replace_open = replace;
            view.find_focus = true;
        }
    }

    fn comment_active_toggle(&mut self) {
        if let Some(idx) = self.active {
            self.open[idx].buffer.toggle_comment();
            self.open[idx].preview = false;
        }
    }

    /// Ctrl+N: an empty buffer that asks where to save when it is saved first.
    fn new_untitled(&mut self) {
        let file = OpenFile::new(crate::editor::Buffer::empty());
        editor_view::place_tab(&mut self.open, &mut self.active, file);
        self.toast("New file — save it to pick a location", false);
    }

    /// Save As: always asks for a path, and names the tab from it.
    fn save_as_active(&mut self) {
        let Some(idx) = self.active else {
            return;
        };
        let suggested = self.open[idx]
            .buffer
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "untitled".to_string());
        let start_dir = self.open[idx]
            .buffer
            .path
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .or_else(|| self.workspace.clone())
            .unwrap_or_default();
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save file")
            .set_file_name(&suggested)
            .set_directory(start_dir)
            .save_file()
        else {
            return;
        };
        self.open[idx].buffer.path = Some(path.clone());
        self.open[idx].preview = false;
        if self.save_tab(idx) {
            self.tree.invalidate();
            if let Some(root) = self.workspace.clone() {
                if path.starts_with(&root) {
                    self.ensure_index();
                }
            }
        }
    }

    fn open_file_dialog(&mut self) {
        let start = self.workspace.clone().unwrap_or_default();
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open file in OxiCode")
            .set_directory(start)
            .pick_file()
        {
            self.open_file(path, None, None);
        }
    }

    fn close_folder(&mut self) {
        if self.open.iter().any(|f| f.buffer.dirty) {
            self.toast("Save your changes before closing the folder", true);
            return;
        }
        if let Some(root) = self.workspace.clone() {
            crate::logging::info(format!("Workspace closed: {}", root.display()));
        }
        self.open.clear();
        self.active = None;
        if let Some(pane) = self.second.as_mut() {
            pane.open.clear();
            pane.active = None;
        }
        self.workspace = None;
        self.extra_roots.clear();
        self.index.clear();
        self.symbol_index = crate::symbols::SymbolIndex::default();
        self.symbol_index_root = None;
        self.ws_symbols.clear();
        self.ws_symbols_pending = false;
        self.tree = crate::ui::explorer::TreeState::default();
        self.remember_open_files();
        self.ensure_title(&egui::Context::default());
    }

    /// The word the caret sits on or beside, for F12 and Shift+F12.
    fn word_at_caret(&self) -> Option<String> {
        let file = self.active.and_then(|idx| self.open.get(idx))?;
        let line = file.buffer.line(file.buffer.cursor.line);
        let chars: Vec<char> = line.chars().collect();
        let mut start = file.buffer.cursor.col.min(chars.len());
        while start > 0 && crate::util::is_word_char(chars[start - 1]) {
            start -= 1;
        }
        let mut end = file.buffer.cursor.col.min(chars.len());
        while end < chars.len() && crate::util::is_word_char(chars[end]) {
            end += 1;
        }
        if start == end {
            return None;
        }
        let word: String = chars[start..end].iter().collect();
        if word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return None;
        }
        Some(word)
    }

    /// F12: ask the language server first, falling back to the built-in
    /// symbol index when no server answers.
    fn goto_definition(&mut self) {
        if self.try_lsp_definition() {
            return;
        }
        self.goto_definition_builtin();
    }

    /// Jump to the definition of the word under the caret. The open buffer's
    /// own outline wins, then the workspace symbol index ranked by same
    /// language and nearest path.
    fn goto_definition_builtin(&mut self) {
        let Some(word) = self.word_at_caret() else {
            return;
        };
        let Some(idx) = self.active else {
            return;
        };
        let same = {
            let Some(file) = self.open.get(idx) else {
                return;
            };
            let lines: Vec<&str> = (0..file.buffer.line_count())
                .map(|i| file.buffer.line(i))
                .collect();
            crate::symbols::definition_in_lines(file.buffer.path.as_deref(), &lines, &word)
        };
        if let Some(def) = same {
            self.goto(idx, def.line, 1);
            return;
        }
        let (current_rel, current_lang) =
            match self.open.get(idx).and_then(|f| f.buffer.path.as_ref()) {
                Some(path) => (Some(self.rel_key(path)), crate::lang::detect(path)),
                None => (None, crate::lang::Lang::Plain),
            };
        if self.workspace.is_some()
            && (self.ws_symbols_pending
                || self.symbol_index_root.as_deref() != self.workspace.as_deref())
        {
            self.ensure_workspace_symbols();
            self.toast("Indexing symbols — try again in a moment", false);
            return;
        }
        if let Some(def) =
            self.symbol_index
                .find_definition(&word, current_rel.as_deref(), current_lang)
        {
            if let Some(root) = self.workspace.clone() {
                self.open_file(root.join(&def.rel), Some(def.line), Some(1));
                return;
            }
        }
        self.toast(format!("No definition found for {word}"), true);
    }

    /// Shift+F12: ask the language server first, then fall back to the
    /// project-wide word scan.
    fn find_references(&mut self) {
        if self.try_lsp_references() {
            return;
        }
        self.find_references_builtin();
    }

    /// Collect word-boundary usages across the workspace and show them in a
    /// palette-style list.
    fn find_references_builtin(&mut self) {
        let Some(word) = self.word_at_caret() else {
            return;
        };
        let Some(root) = self.workspace.clone() else {
            self.toast("Open a folder to find references", true);
            return;
        };
        let local = self
            .active
            .and_then(|idx| self.open.get(idx))
            .and_then(|f| {
                f.buffer
                    .path
                    .as_deref()
                    .map(|p| (self.rel_key(p), f.buffer.text()))
            });
        let mut refs =
            crate::symbols::collect_references(&root, &word, crate::symbols::MAX_REFERENCES);
        if let Some((rel, text)) = local {
            // The open buffer may hold unsaved edits the disk scan misses.
            refs.retain(|r| r.rel != rel);
            let mut local_refs = Vec::new();
            crate::symbols::references_in_text(&rel, &word, &text, &mut local_refs);
            local_refs.append(&mut refs);
            refs = local_refs;
            refs.truncate(crate::symbols::MAX_REFERENCES);
        }
        if refs.is_empty() {
            self.toast(format!("No references to {word}"), true);
            return;
        }
        self.reference_items = refs
            .into_iter()
            .map(|r| palette::ReferenceItem {
                rel: r.rel,
                line: r.line,
                col: r.col,
                snippet: r.snippet,
            })
            .collect();
        self.references.open = true;
        self.references.title = word;
        self.references.selected = 0;
        self.references.focus = true;
    }

    /// Shift+Alt+F: format the focused buffer in place.
    fn format_active(&mut self) {
        if self.settings_tab.active {
            return;
        }
        let Some(idx) = self.active else {
            return;
        };
        let Some(path) = self.open[idx].buffer.path.clone() else {
            self.toast("Save the file before formatting it", true);
            return;
        };
        match format_source(&path, &self.open[idx].buffer.text()) {
            Ok(text) => {
                self.open[idx].buffer.replace_all_text(&text);
                self.toast("Formatted", false);
            }
            Err(e) => self.toast(e, true),
        }
    }

    /// Format only the lines the selection touches, leaving the rest alone.
    fn format_selection(&mut self) {
        if self.settings_tab.active {
            return;
        }
        let Some(idx) = self.active else {
            return;
        };
        let Some(path) = self.open[idx].buffer.path.clone() else {
            self.toast("Save the file before formatting it", true);
            return;
        };
        let Some((start, end)) = self.open[idx].buffer.selection() else {
            self.toast("Select the code to format first", true);
            return;
        };
        let last_line = if end.col == 0 && end.line > start.line {
            end.line - 1
        } else {
            end.line
        };
        let text = self.open[idx].buffer.text();
        match format_range(&path, &text, start.line, last_line) {
            Ok(next) if next != text => {
                self.open[idx].buffer.replace_all_text(&next);
                self.open[idx].preview = false;
                self.toast("Formatted selection", false);
            }
            Ok(_) => self.toast("Selection is already formatted", false),
            Err(e) => self.toast(e, true),
        }
    }

    /// Run the workspace's linters on a background thread and fold their
    /// findings into the Problems panel.
    fn run_lint(&mut self) {
        let Some(ws) = self.workspace.clone() else {
            self.toast("Open a folder before running lint", true);
            return;
        };
        if self.lint_running {
            self.toast("Lint is already running", false);
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.lint_rx = Some(rx);
        self.lint_running = true;
        self.problems_open = true;
        self.toast("Running workspace lint…", false);
        std::thread::spawn(move || {
            let _ = tx.send(crate::lint::lint_workspace_detailed(&ws));
        });
    }

    fn poll_lint(&mut self) {
        let received = match &self.lint_rx {
            Some(rx) => match rx.try_recv() {
                Ok(outcome) => Some(Some(outcome)),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
            },
            None => None,
        };
        match received {
            Some(Some(outcome)) => {
                self.lint_rx = None;
                self.lint_running = false;
                let count = outcome.diagnostics.len();
                self.lint_problems = outcome.diagnostics;
                if outcome.notes.is_empty() {
                    self.toast(
                        format!(
                            "Lint found {count} problem{}",
                            if count == 1 { "" } else { "s" }
                        ),
                        false,
                    );
                } else {
                    self.toast(outcome.notes.join(" · "), true);
                }
            }
            Some(None) => {
                self.lint_rx = None;
                self.lint_running = false;
            }
            None => {}
        }
    }

    /// Ctrl+= / Ctrl+- / Ctrl+0: step the editor font, `-1000` resets it.
    fn zoom_font(&mut self, delta: f32) {
        let next = if delta <= -1000.0 {
            12.5
        } else {
            (self.settings.mono_size + delta).clamp(10.0, 22.0)
        };
        if (next - self.settings.mono_size).abs() > f32::EPSILON {
            self.settings.mono_size = next;
            self.save_user_settings();
        }
    }

    fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        // The viewport command needs the live context; handle_shortcuts has it,
        // the menu does not, so queue it and send it from the next frame.
        self.want_fullscreen = Some(self.fullscreen);
    }

    /// Zen mode hides the chrome and puts it back the way it was.
    fn toggle_zen(&mut self) {
        self.zen = !self.zen;
        if self.zen {
            self.zen_saved = (self.sidebar_open, self.agent_open);
            self.sidebar_open = false;
            self.agent_open = false;
        } else {
            self.sidebar_open = self.zen_saved.0;
            self.agent_open = self.zen_saved.1;
        }
    }

    /// Auto Save: write dirty buffers once typing pauses.
    fn autosave_tick(&mut self) {
        if !self.settings.autosave {
            self.autosave_at = None;
            return;
        }
        let any_dirty = self
            .open
            .iter()
            .any(|f| f.buffer.dirty && f.buffer.path.is_some());
        if !any_dirty {
            self.autosave_at = None;
            return;
        }
        let now = std::time::Instant::now();
        let since = *self.autosave_at.get_or_insert(now);
        if now.duration_since(since) > Duration::from_millis(1200) {
            let dirty: Vec<usize> = self
                .open
                .iter()
                .enumerate()
                .filter(|(_, f)| f.buffer.dirty && f.buffer.path.is_some())
                .map(|(i, _)| i)
                .collect();
            for idx in dirty {
                self.save_tab(idx);
            }
            self.autosave_at = None;
        }
    }

    fn handle_palette(&mut self, ctx: &egui::Context) {
        // Typing "Run Task" in the command palette hands over to the task
        // picker; the palette itself stays owned by its own module.
        if self.palette.open
            && self.palette.mode == PaletteMode::Commands
            && self
                .palette
                .query
                .trim()
                .to_lowercase()
                .contains("run task")
        {
            self.palette.open = false;
            self.palette.query.clear();
            self.open_task_palette();
            return;
        }
        // "Insert Snippet…" in the command palette opens the snippet picker.
        if self.palette.open
            && self.palette.mode == PaletteMode::Commands
            && self.palette.query.trim().to_lowercase().contains("snippet")
        {
            self.palette.open = false;
            self.palette.query.clear();
            self.open_snippet_palette();
            return;
        }
        if self.palette.open && self.palette.mode == PaletteMode::Recent {
            let items: Vec<palette::RecentWorkspaceItem> = self
                .settings
                .recent_workspaces
                .iter()
                .map(|w| palette::RecentWorkspaceItem {
                    name: w.name(),
                    path: w.path_label(),
                    detail: if w.open_files.is_empty() {
                        String::new()
                    } else {
                        format!("{} tabs", w.open_files.len())
                    },
                })
                .collect();
            if let Some(action) =
                palette::show_recent(ctx, &mut self.palette, &items, theme::active())
            {
                match action {
                    palette::RecentAction::Open(i) => self.switch_to_recent_workspace(i),
                    palette::RecentAction::Remove(i) => self.remove_recent_workspace(i),
                    palette::RecentAction::Close => {}
                }
            }
            return;
        }
        let symbols = self.active_symbols();
        if let Some(action) = palette::show(
            ctx,
            &mut self.palette,
            &self.index,
            &self.settings.recent_files,
            &symbols,
            &self.ws_symbols,
            theme::active(),
        ) {
            match action {
                PaletteAction::OpenFile(rel) => {
                    if let Some(path) = self.resolve_workspace_path(&rel) {
                        self.open_file(path, None, None);
                    }
                }
                PaletteAction::Command(palette::Command::RunTestAtCursor) => {
                    self.run_test_at_cursor(ctx)
                }
                PaletteAction::Command(palette::Command::RunAllTests) => self.run_all_tests(ctx),
                PaletteAction::Command(cmd) => self.run_command(cmd, ctx),
                PaletteAction::Theme(choice) => self.select_theme(choice, ctx),
                PaletteAction::GotoLine(line) => {
                    if let Some(idx) = self.active {
                        self.goto(idx, line, 1);
                    }
                }
                PaletteAction::GotoInFile(path, line) => {
                    if let Some(full) = self.resolve_workspace_path(&path) {
                        self.open_file(full, Some(line), Some(1));
                    }
                }
            }
        }
    }

    fn handle_references(&mut self, ctx: &egui::Context) {
        if !self.references.open {
            return;
        }
        if let Some(hit) = palette::show_references(
            ctx,
            &mut self.references,
            &self.reference_items,
            theme::active(),
        ) {
            if let Some(item) = self.reference_items.get(hit).cloned() {
                if let Some(path) = self.resolve_workspace_path(&item.rel) {
                    self.open_file(path, Some(item.line), Some(item.col + 1));
                }
            }
        }
    }

    /// Symbols of the focused editor, rebuilt only while the palette is open on
    /// them so an idle editor costs nothing.
    fn active_symbols(&self) -> Vec<palette::OutlineSymbol> {
        if self.palette.mode != PaletteMode::Symbols {
            return Vec::new();
        }
        let Some(file) = self.active.and_then(|idx| self.open.get(idx)) else {
            return Vec::new();
        };
        let lines: Vec<&str> = (0..file.buffer.line_count())
            .map(|i| file.buffer.line(i))
            .collect();
        match file.buffer.path.as_deref() {
            Some(path) => palette::file_outline_for(path, &lines),
            None => palette::file_outline(&lines),
        }
    }

    fn run_command(&mut self, cmd: palette::Command, ctx: &egui::Context) {
        use palette::Command as C;
        match cmd {
            C::OpenFolder => self.choose_folder(),
            C::OpenRecentWorkspace => self.open_palette(PaletteMode::Recent),
            C::RunTestAtCursor | C::RunAllTests => {}
            C::Save => self.save_active(),
            C::SaveAll => self.save_all(),
            C::ReopenTab => self.reopen_closed(),
            C::PinTab => self.toggle_pin_active(),
            C::GotoLine => self.goto = Some(String::new()),
            C::GotoSymbol => self.open_palette(PaletteMode::Symbols),
            C::GotoDefinition => self.goto_definition(),
            C::FindReferences => self.find_references(),
            C::ShowHover => self.show_hover(),
            C::RenameSymbol => self.rename_symbol(),
            C::QuickFix => self.quick_fix(),
            C::SignatureHelp => self.signature_help(),
            C::FormatDocument => self.format_active(),
            C::FormatSelection => self.format_selection(),
            C::RunLint => self.run_lint(),
            C::FindInFile => {
                if let Some(idx) = self.active {
                    self.open[idx].view.find_open = true;
                    self.open[idx].view.replace_open = false;
                    self.open[idx].view.find_focus = true;
                }
            }
            C::ReplaceInFile => {
                if let Some(idx) = self.active {
                    self.open[idx].view.find_open = true;
                    self.open[idx].view.replace_open = true;
                    self.open[idx].view.find_focus = true;
                }
            }
            C::CloseAllTabs => self.close_all_tabs(),
            C::TrimWhitespace => self.trim_active(),
            C::CommentLines => self.comment_active(true),
            C::UncommentLines => self.comment_active(false),
            C::FoldRegion => self.fold_active(FoldAction::Here),
            C::UnfoldRegion => self.fold_active(FoldAction::UnfoldHere),
            C::FoldAll => self.fold_active(FoldAction::All),
            C::UnfoldAll => self.fold_active(FoldAction::UnfoldAll),
            C::ToggleComment => {
                if let Some(idx) = self.active {
                    self.open[idx].buffer.toggle_comment();
                    self.open[idx].preview = false;
                }
            }
            C::SplitEditor => self.toggle_split(),
            C::GoToNextEditor => self.cycle_editor_tab(1),
            C::GoToPreviousEditor => self.cycle_editor_tab(-1),
            C::CloseTab => {
                // Settings is a tab of its own: close it before the files
                // underneath, the way VS Code does.
                if let Some(idx) = self.settings_tab.close_tab_shortcut(self.active) {
                    self.request_close(idx);
                }
            }
            C::ToggleSidebar => self.sidebar_open = !self.sidebar_open,
            C::ToggleAgent => self.agent_open = !self.agent_open,
            C::ToggleTerminal => self.toggle_terminal(),
            C::SplitTerminal => self.toggle_terminal_split(),
            C::FindInTerminal => {
                if !self.terminal.visible {
                    self.toggle_terminal();
                }
                let pane = self.terminal.focused_pane();
                self.terminal.search_in_mut(pane).open();
            }
            C::RunLastCommand => {
                if !self.terminal.visible {
                    self.toggle_terminal();
                }
                self.terminal.reset_prompt_jump();
                if !self.terminal.run_last() {
                    self.toast("No terminal command to re-run".to_string(), true);
                }
            }
            C::CopyLastCommandOutput => match self.terminal.last_output() {
                Some(text) => {
                    ctx.copy_text(text);
                    self.toast("Copied last command output".to_string(), false);
                }
                None => self.toast("No terminal output to copy".to_string(), true),
            },
            C::PreviousPrompt => {
                if !self.terminal.visible {
                    self.toggle_terminal();
                }
                self.terminal
                    .jump_prompt(crate::terminal::PromptStep::Previous);
            }
            C::NextPrompt => {
                if !self.terminal.visible {
                    self.toggle_terminal();
                }
                self.terminal.jump_prompt(crate::terminal::PromptStep::Next);
            }
            C::ToggleWrap => self.toggle_word_wrap(),
            C::ToggleMinimap => self.toggle_minimap(),
            C::MarkdownPreview => self.preview.toggle(),
            C::ShowGit => {
                self.sidebar_open = true;
                self.sidebar_view = SidebarView::Git;
                self.refresh_git();
            }
            C::ManagePromptTemplates => {
                self.agent_ui.templates_open = true;
                self.agent_open = true;
            }
            C::SelectTheme => self.open_palette(PaletteMode::Themes),
            C::EditWithAi => self.begin_ai_edit(),
            C::ToggleInlineChanges => {
                self.inline_changes = !self.inline_changes;
                self.inline_key = None;
                self.toast(
                    format!(
                        "Inline changes {}",
                        if self.inline_changes { "on" } else { "off" }
                    ),
                    false,
                );
            }
            C::StashChanges => {
                self.sidebar_open = true;
                self.sidebar_view = SidebarView::Git;
                self.refresh_git();
                self.git.stashes_open = true;
                self.git.stash_prompt_open = true;
                self.git.focus_stash_message = true;
            }
            C::PopStash => {
                if self.git_action(|root| crate::git::stash_pop(root, 0)) {
                    self.inline_key = None;
                    self.toast("Popped stash@{0}", false);
                }
            }
            C::GenerateCommitMessage => {
                self.sidebar_open = true;
                self.sidebar_view = SidebarView::Git;
                self.refresh_git();
                self.generate_commit_message();
            }
            C::PushOpenPr => {
                self.sidebar_open = true;
                self.sidebar_view = SidebarView::Git;
                self.refresh_git();
                self.push_branch(true);
            }
            C::OpenPullRequests => self.open_pull_requests(),
            C::ToggleFullAuto => {
                self.settings.full_auto = !self.settings.full_auto;
                self.save_user_settings();
                self.toast(
                    format!(
                        "Full auto approvals {}",
                        if self.settings.full_auto { "on" } else { "off" }
                    ),
                    false,
                );
            }
            C::Settings => self.settings_tab.open(),
            C::SettingsJson => self.open_settings_json(),
            C::WorkspaceSettingsJson => self.open_workspace_settings_json(),
            C::OpenTrash => self.trash.open(),
            C::FileHistory => self.open_file_history(),
            C::NewSession => {
                self.agent_open = true;
                self.agent_cmd.send(Cmd::NewSession);
            }
            C::RefreshAgent => self.agent_cmd.send(Cmd::Refresh),
            C::RestartAgent => {
                self.agent.status = crate::agent::AgentStatus::Starting;
                self.agent_cmd.send(Cmd::Restart);
            }
            C::DebugStart => self.debug_start_or_continue(),
            C::DebugContinue => self.debug_continue(),
            C::DebugStepOver => self.debug_step_over(),
            C::DebugStepInto => self.debug_step_into(),
            C::DebugStepOut => self.debug_step_out(),
            C::DebugPause => self.debug_pause(),
            C::DebugStop => self.debug_stop(),
            C::ToggleBreakpoint => self.toggle_breakpoint_at_cursor(),
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            if path.is_dir() {
                self.set_workspace(path, true);
            } else {
                self.open_file(path, None, None);
            }
        }
    }

    /// The model a conversation runs on: its own pick wins, otherwise the
    /// saved default. A per-session empty choice means Auto (server default).
    fn model_for_session(&self, session: Option<&str>) -> Option<crate::config::ModelChoice> {
        let picked = session
            .and_then(|id| self.agent.store.find(id))
            .and_then(|rec| rec.model.clone());
        match picked {
            Some(m) if m.provider_id.is_empty() && m.model_id.is_empty() => None,
            Some(m) => Some(m),
            None => self.settings.model.clone(),
        }
    }

    fn active_session_model(&self) -> Option<crate::config::ModelChoice> {
        self.model_for_session(self.agent.active.as_deref())
    }

    fn sync_pending_to_panes(&mut self) {
        let edits = self.pending_edits.edits().to_vec();
        self.agent_ui.pending_edits = edits.clone();
        if let Some(second) = self.agent_ui.second.as_deref_mut() {
            second.pending_edits = edits;
        }
    }

    /// Draw the prompt-templates manager window and persist its edits.
    fn show_templates_manager(&mut self, ctx: &egui::Context) {
        if !self.agent_ui.templates_open {
            return;
        }
        let changed = agent_panel::templates_manager(
            ctx,
            &mut self.agent_ui.templates,
            &mut self.agent_ui.templates_draft,
            &mut self.agent_ui.templates_open,
            theme::active(),
        );
        if changed {
            crate::config::save_templates(&self.agent_ui.templates);
        }
    }

    /// Whether the selected model can actually see images; clipboard pictures
    /// only go over as file parts when it can.
    fn model_reads_images(&self) -> bool {
        let model = self.active_session_model();
        let Some(model) = model.as_ref() else {
            return false;
        };
        self.agent
            .models
            .iter()
            .find(|m| m.provider_id == model.provider_id && m.model_id == model.model_id)
            .map(|m| m.vision)
            // A model the catalog has not listed yet is not a model that cannot
            // see: send the pixels and let the provider decide.
            .unwrap_or(true)
    }

    /// The reasoning variant to send with the next prompt: the saved choice,
    /// only while the selected model actually offers it.
    fn reasoning_variant(&self) -> Option<String> {
        let want = self.settings.reasoning.clone()?;
        let active = self.active_session_model();
        let model = active.as_ref()?;
        let offered = self
            .agent
            .models
            .iter()
            .find(|m| m.provider_id == model.provider_id && m.model_id == model.model_id)
            .map(|m| m.variants.iter().any(|v| v.eq_ignore_ascii_case(&want)))
            .unwrap_or(false);
        offered.then_some(want)
    }

    /// The chrome row, shaped like VS Code's custom title bar: brand mark,
    /// menus, back and forward, the command centre, the layout toggles and the
    /// window buttons. Dragging anywhere on it moves the window.
    fn titlebar(&mut self, ui: &mut Ui) {
        let theme = *theme::active();
        let rect = ui.max_rect();
        // The strip's own centre, not the panel's inner rect: the panel insets
        // a few pixels at the top, which put the menus and the mark on
        // different lines.
        let cy = rect.bottom() - space::TITLEBAR * 0.5;
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));

        // The row itself carries the window; controls added after it win the
        // pointer, so dragging from a button still moves the window.
        let bg = ui.interact(rect, Id::unique("titlebar-drag"), Sense::click_and_drag());
        if bg.drag_started() {
            if maximized {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                self.restore_drag = true;
            } else {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        } else if self.restore_drag && bg.dragged() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            self.restore_drag = false;
        } else if !bg.dragged() {
            self.restore_drag = false;
        }
        if bg.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }

        // Window buttons, flush in the corner.
        let mut right = rect.right();
        if window_button(ui, rect, &mut right, WinButton::Close, &theme) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if window_button(ui, rect, &mut right, WinButton::Maximize(maximized), &theme) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        if window_button(ui, rect, &mut right, WinButton::Minimize, &theme) {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        ui.painter().line_segment(
            [
                pos2(right - space::XS, cy - 8.0),
                pos2(right - space::XS, cy + 8.0),
            ],
            Stroke::new(1.0, theme.border_soft),
        );

        // Layout toggles, right to left.
        let icon = 26.0;
        let mut rx = right - space::M;
        let mut toggle = |ui: &mut Ui, icon_kind: Icon, tip: &str| {
            rx -= icon;
            chrome_icon(
                ui,
                egui::Rect::from_min_size(pos2(rx, cy - icon / 2.0), vec2(icon, icon)),
                icon_kind,
                tip,
            )
        };
        let settings_resp = toggle(ui, Icon::Sliders, "Settings (Ctrl+,)");
        let agent_resp = toggle(
            ui,
            Icon::PanelRight,
            if self.agent_open {
                "Hide agent (Ctrl+`)"
            } else {
                "Show agent (Ctrl+`)"
            },
        );
        if self.agent.ready() && self.agent_open {
            ui.painter().circle_filled(
                agent_resp.rect.right_top() + vec2(-4.0, 4.0),
                2.6,
                theme.accent,
            );
        }
        let sidebar_resp = toggle(
            ui,
            Icon::PanelLeft,
            if self.sidebar_open {
                "Hide sidebar (Ctrl+B)"
            } else {
                "Show sidebar (Ctrl+B)"
            },
        );
        let cluster_left = rx;

        // Brand mark, then the menus.
        let mark = 18.0;
        let mark_rect = egui::Rect::from_min_size(
            pos2(rect.left() + space::S, cy - mark / 2.0),
            vec2(mark, mark),
        );
        icons::logo(ui.painter(), mark_rect, theme.text);

        // A menu button carries a little padding under its label, so the row
        // sits a pixel low unless it is nudged back onto the optical line.
        let menu_rect = egui::Rect::from_min_size(
            pos2(mark_rect.right() + space::M, cy - 13.0),
            vec2(360.0, 24.0),
        );
        let mut menu_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(menu_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        self.menu_bar(&mut menu_ui);
        let menu_right = menu_ui.min_rect().right();

        // Back and forward share one pill.
        let nav_w = 46.0;
        let nav_rect =
            egui::Rect::from_min_size(pos2(menu_right + space::S, cy - 11.0), vec2(nav_w, 22.0));
        ui.painter().rect_filled(
            nav_rect,
            egui::CornerRadius::same(space::RADIUS_S),
            theme.surface,
        );
        let back_ok = self.can_nav(false);
        let forward_ok = self.can_nav(true);
        let arrow = |ui: &mut Ui, forward: bool, enabled: bool| {
            let left = if forward {
                nav_rect.center().x
            } else {
                nav_rect.left()
            };
            let r = egui::Rect::from_min_size(
                pos2(left, nav_rect.top()),
                vec2(nav_rect.width() / 2.0, nav_rect.height()),
            );
            let resp = ui.interact(
                r,
                Id::unique(if forward { "nav-forward" } else { "nav-back" }),
                Sense::click(),
            );
            let color = if !enabled {
                theme.text_disabled
            } else if resp.hovered() {
                theme.text
            } else {
                theme.text_dim
            };
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(r.center(), vec2(14.0, 14.0)),
                if forward {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronLeft
                },
                color,
                1.2,
            );
            let tip = if forward {
                "Forward (Alt+Right)"
            } else {
                "Back (Alt+Left)"
            };
            let resp = resp.on_hover_text(RichText::new(tip).size(11.0).color(theme.text_dim));
            resp.clicked() && enabled
        };
        if arrow(ui, false, back_ok) {
            self.nav_history(false);
        }
        if arrow(ui, true, forward_ok) {
            self.nav_history(true);
        }

        // Command centre: the active file, else the folder, centred on the
        // window between the menus and the toggles.
        let left_limit = nav_rect.right() + space::M;
        let right_limit = cluster_left - space::M;
        let middle = rect.center().x;
        let half_room = (middle - left_limit).min(right_limit - middle);
        if half_room > 70.0 {
            let w = (half_room * 2.0).min(600.0);
            let pill = egui::Rect::from_min_size(pos2(middle - w / 2.0, cy - 11.0), vec2(w, 22.0));
            let hovered = ui.rect_contains_pointer(pill);
            ui.painter().rect_filled(
                pill,
                egui::CornerRadius::same(space::RADIUS_S),
                if hovered {
                    theme.surface_hi
                } else {
                    theme.surface
                },
            );
            ui.painter().rect_stroke(
                pill,
                egui::CornerRadius::same(space::RADIUS_S),
                Stroke::new(
                    1.0,
                    if hovered {
                        theme.border_strong
                    } else {
                        theme.border
                    },
                ),
                egui::StrokeKind::Inside,
            );
            // The magnifier and the label travel together in the middle of the
            // pill, the way VS Code's command centre reads.
            let label = self.command_center_label();
            let budget = (pill.width() - 40.0).max(0.0);
            let text = design::ellipsize(&label, budget, 6.2);
            let galley = ui
                .painter()
                .layout_no_wrap(text, theme::ui_font(12.0), theme.text_faint);
            let group = galley.size().x + 18.0;
            let start = pill.center().x - group / 2.0;
            icons::paint(
                ui.painter(),
                egui::Rect::from_min_size(pos2(start, cy - 6.0), vec2(12.0, 12.0)),
                Icon::Search,
                theme.text_faint,
                1.3,
            );
            ui.painter().galley(
                pos2(start + 18.0, cy - galley.size().y * 0.5),
                galley,
                if hovered {
                    theme.text_dim
                } else {
                    theme.text_faint
                },
            );
            let resp = ui.interact(pill, Id::unique("titlebar-search"), Sense::click());
            if resp.clicked() {
                self.open_palette(PaletteMode::Files);
            }
        }

        ui.painter().line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );

        if settings_resp.clicked() {
            self.settings_tab.open();
        }
        if agent_resp.clicked() {
            self.agent_open = !self.agent_open;
        }
        if sidebar_resp.clicked() {
            self.sidebar_open = !self.sidebar_open;
        }
    }

    /// Zen hides the chrome, but a frameless window still needs a way to move
    /// and close itself, so a strip appears when the pointer reaches the top.
    fn zen_chrome(&mut self, ctx: &egui::Context) {
        let screen = ctx.content_rect();
        let row = egui::Rect::from_min_size(screen.min, vec2(screen.width(), space::TITLEBAR));
        let near_top = ctx
            .pointer_latest_pos()
            .is_some_and(|p| row.expand2(vec2(0.0, 8.0)).contains(p));
        if !near_top {
            return;
        }
        let theme = *theme::active();
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        egui::Area::new(Id::unique("zen-chrome"))
            .fixed_pos(row.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_size(row.size());
                let bg = ui.interact(row, Id::unique("zen-drag"), Sense::click_and_drag());
                if bg.drag_started() {
                    if maximized {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    } else {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                }
                if bg.double_clicked() {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                ui.painter()
                    .rect_filled(row, egui::CornerRadius::ZERO, theme.panel);
                let mut right = row.right();
                if window_button(ui, row, &mut right, WinButton::Close, &theme) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if window_button(ui, row, &mut right, WinButton::Maximize(maximized), &theme) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                if window_button(ui, row, &mut right, WinButton::Minimize, &theme) {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            });
    }

    /// A frameless window has no OS resize frame, so the outer few pixels of
    /// each edge start the same resize the frame used to.
    fn window_frame_edges(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            return;
        }
        let Some(p) = ctx.pointer_latest_pos() else {
            return;
        };
        let rect = ctx.content_rect();
        const EDGE: f32 = 5.0;
        let left = p.x - rect.left() < EDGE;
        let right = rect.right() - p.x < EDGE;
        let top = p.y - rect.top() < EDGE;
        let bottom = rect.bottom() - p.y < EDGE;
        let edge = match (left, right, top, bottom) {
            (true, _, true, _) => Some((
                egui::ResizeDirection::NorthWest,
                egui::CursorIcon::ResizeNwSe,
            )),
            (_, true, true, _) => Some((
                egui::ResizeDirection::NorthEast,
                egui::CursorIcon::ResizeNeSw,
            )),
            (true, _, _, true) => Some((
                egui::ResizeDirection::SouthWest,
                egui::CursorIcon::ResizeNeSw,
            )),
            (_, true, _, true) => Some((
                egui::ResizeDirection::SouthEast,
                egui::CursorIcon::ResizeNwSe,
            )),
            (true, _, _, _) => Some((
                egui::ResizeDirection::West,
                egui::CursorIcon::ResizeHorizontal,
            )),
            (_, true, _, _) => Some((
                egui::ResizeDirection::East,
                egui::CursorIcon::ResizeHorizontal,
            )),
            (_, _, true, _) => Some((
                egui::ResizeDirection::North,
                egui::CursorIcon::ResizeVertical,
            )),
            (_, _, _, true) => Some((
                egui::ResizeDirection::South,
                egui::CursorIcon::ResizeVertical,
            )),
            _ => None,
        };
        if let Some((direction, cursor)) = edge {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.any_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
            }
        }
    }

    /// What the command centre reads: the active tab, else the open folder.
    fn command_center_label(&self) -> String {
        self.active
            .and_then(|idx| self.open.get(idx))
            .and_then(|file| file.buffer.path.as_ref())
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .or_else(|| {
                self.workspace
                    .as_ref()
                    .and_then(|root| root.file_name())
                    .map(|name| name.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "Search files".to_string())
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let theme = theme::active();
        let full = ui.available_rect_before_wrap();

        let rail_rect =
            egui::Rect::from_min_max(full.min, pos2(full.left() + sidebar::RAIL_W, full.bottom()));
        let mut rail_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rail_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let rail_view = if self.api_open {
            SidebarView::Api
        } else {
            self.sidebar_view
        };
        let (view, rail_event) = sidebar::rail(
            &mut rail_ui,
            rail_view,
            theme,
            &self.settings.recent_folders,
        );
        if let Some(view) = view {
            if view == SidebarView::Api {
                self.api_open = true;
            } else {
                self.api_open = false;
                self.set_sidebar_view(view);
            }
        }
        match rail_event {
            Some(sidebar::RailEvent::OpenFolder) => self.choose_folder(),
            Some(sidebar::RailEvent::OpenRecent(path)) => self.set_workspace(path, true),
            None => {}
        }

        let body =
            egui::Rect::from_min_max(pos2(rail_rect.right(), full.top()), full.right_bottom());
        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut body_ui;
        ui.set_width(body.width());

        let header = sidebar::header(ui, self.sidebar_view.title(), theme);
        let mut actions = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(header)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        actions.add_space(8.0);
        match self.sidebar_view {
            SidebarView::Files => {
                if sidebar::action(&mut actions, Icon::Collapse, "Collapse folders", theme)
                    .clicked()
                {
                    self.tree.collapse_all();
                }
                if sidebar::action(&mut actions, Icon::Refresh, "Refresh explorer", theme).clicked()
                {
                    self.tree.invalidate();
                    self.index.clear();
                    self.index_pending = false;
                    self.ensure_index();
                    if self.tests_open {
                        self.refresh_test_tree();
                    }
                }
                if sidebar::action(&mut actions, Icon::FolderPlus, "New folder", theme).clicked() {
                    self.start_creation(true);
                }
                if sidebar::action(&mut actions, Icon::FilePlus, "New file", theme).clicked() {
                    self.start_creation(false);
                }
            }
            SidebarView::Search => {
                if sidebar::action(&mut actions, Icon::Refresh, "Search again", theme).clicked() {
                    self.search.focus = true;
                    self.run_search();
                }
            }
            SidebarView::Git => {
                if sidebar::action(&mut actions, Icon::Refresh, "Refresh status", theme).clicked() {
                    self.refresh_git();
                }
            }
            SidebarView::Api => {}
        }
        ui.add_space(4.0);

        if self.workspace.is_none() {
            ui.add_space(space::XL);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                icons::paint(
                    ui.painter(),
                    rect,
                    Icon::Folder,
                    theme::active().text_disabled,
                    1.1,
                );
                ui.add_space(space::S);
                ui.label(
                    RichText::new("No folder open")
                        .size(11.5)
                        .color(theme::active().text_faint),
                );
                ui.add_space(space::S);
                if crate::ui::primary_button(ui, "Open Folder", None, theme::active()).clicked() {
                    self.choose_folder();
                }
            });
            let recents: Vec<(usize, String, String)> = self
                .settings
                .recent_workspaces
                .iter()
                .enumerate()
                .map(|(i, w)| (i, w.name(), w.path_label()))
                .collect();
            if !recents.is_empty() {
                ui.add_space(space::L);
                ui.horizontal(|ui| {
                    ui.add_space(sidebar::PAD);
                    ui.label(
                        RichText::new("RECENT WORKSPACES")
                            .size(9.5)
                            .color(theme.text_disabled),
                    );
                });
                ui.add_space(2.0);
                let mut switch: Option<usize> = None;
                let mut remove: Option<usize> = None;
                for (idx, name, path) in &recents {
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(
                            rect.shrink2(vec2(4.0, 0.0)),
                            CornerRadius::same(4),
                            theme.wash(10),
                        );
                    }
                    let text_w = (rect.width() - sidebar::PAD * 2.0 - 22.0).max(40.0);
                    ui.painter().text(
                        pos2(rect.left() + sidebar::PAD, rect.top() + 11.0),
                        egui::Align2::LEFT_CENTER,
                        design::ellipsize(name, text_w, 6.2),
                        theme::ui_font(12.0),
                        theme.text,
                    );
                    ui.painter().text(
                        pos2(rect.left() + sidebar::PAD, rect.top() + 25.0),
                        egui::Align2::LEFT_CENTER,
                        design::ellipsize(path, text_w, 5.4),
                        theme::ui_font(10.0),
                        theme.text_faint,
                    );
                    let x_rect = egui::Rect::from_center_size(
                        pos2(rect.right() - 15.0, rect.center().y),
                        vec2(18.0, 18.0),
                    );
                    let x_resp = ui.interact(
                        x_rect,
                        ui.scope_id().with(("welcome-recent-remove", idx)),
                        Sense::click(),
                    );
                    if x_resp.hovered() {
                        ui.painter()
                            .rect_filled(x_rect, CornerRadius::same(3), theme.wash(14));
                    }
                    ui.painter().text(
                        x_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "×",
                        theme::ui_font(12.0),
                        if x_resp.hovered() {
                            theme.text
                        } else {
                            theme.text_faint
                        },
                    );
                    if x_resp.clicked() {
                        remove = Some(*idx);
                    } else if resp.clicked() {
                        switch = Some(*idx);
                    }
                }
                if let Some(i) = switch {
                    self.switch_to_recent_workspace(i);
                }
                if let Some(i) = remove {
                    self.remove_recent_workspace(i);
                }
            }
            return;
        }

        match self.sidebar_view {
            SidebarView::Files => {
                let active = self
                    .active
                    .and_then(|i| self.open.get(i))
                    .and_then(|f| f.buffer.path.clone());
                let names: Vec<String> = self
                    .open
                    .iter()
                    .map(|f| {
                        f.buffer
                            .path
                            .as_deref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Untitled".into())
                    })
                    .collect();
                let editors: Vec<EditorRef<'_>> = self
                    .open
                    .iter()
                    .zip(&names)
                    .filter_map(|(f, name)| {
                        f.buffer.path.as_deref().map(|path| EditorRef {
                            path,
                            name,
                            dirty: f.buffer.dirty,
                        })
                    })
                    .collect();
                let roots = self.roots();
                if !roots.is_empty() {
                    let mut creating = self.creating.take();
                    let outcome = explorer::show_roots(
                        ui,
                        &roots,
                        &mut self.tree,
                        explorer::TreeStyle {
                            theme: theme::active(),
                            active: active.as_deref(),
                            show_editors: self.settings.open_editors,
                        },
                        &editors,
                        &mut creating,
                    );
                    self.creating = creating;
                    if let Some(action) = outcome.action {
                        self.handle_fs_action(ui.ctx(), action);
                    }
                    match outcome.create {
                        Some(CreateAction::Cancel) => self.creating = None,
                        Some(CreateAction::Submit) => self.submit_creation(),
                        None => {}
                    }
                }
            }
            SidebarView::Api => {
                ui.label(
                    egui::RichText::new("The API client opens in the editor area.")
                        .size(11.5)
                        .color(theme::active().text_faint),
                );
            }
            SidebarView::Search => {
                let roots = self.roots();
                let outcome =
                    explorer::show_search_roots(ui, &mut self.search, &roots, theme::active());
                if outcome.run {
                    self.run_search();
                }
                if outcome.preview {
                    self.preview_replace();
                }
                if outcome.apply {
                    self.apply_replace();
                }
                if let Some(hit) = outcome.open {
                    self.open_preview(hit.path, Some(hit.line), Some(hit.col));
                    if let Some(idx) = self.active {
                        self.goto_span(idx, hit.line, hit.col, hit.len);
                    }
                }
            }
            SidebarView::Git => {
                let outcome = crate::ui::git_view::show(ui, &mut self.git, theme::active());
                if outcome.refresh {
                    self.refresh_git();
                }
                if outcome.stage_all {
                    self.git_action(crate::git::stage_all);
                }
                if outcome.unstage_all {
                    self.git_action(crate::git::unstage_all);
                }
                if outcome.commit {
                    let message = self.git.message.clone();
                    let result = self
                        .workspace
                        .clone()
                        .ok_or_else(|| "No folder open".to_string())
                        .and_then(|root| crate::git::commit(&root, &message));
                    match result {
                        Ok(()) => {
                            self.git.message.clear();
                            self.git.commit_ai = crate::ui::git_view::AiState::Idle;
                            self.toast("Committed".to_string(), false);
                            self.refresh_git();
                        }
                        Err(err) => self.toast(err, true),
                    }
                }
                if let Some(rel) = outcome.stage {
                    self.git_action(|root| crate::git::stage_path(root, &rel));
                }
                if let Some(rel) = outcome.unstage {
                    self.git_action(|root| crate::git::unstage_path(root, &rel));
                }
                if let Some(rel) = outcome.open {
                    if let Some(root) = self.workspace.clone() {
                        self.open_preview(root.join(rel), None, None);
                    }
                }
                if let Some(rel) = outcome.discard {
                    self.pending_discard = Some(rel);
                }
                if let Some(rel) = outcome.diff {
                    if let Some(root) = self.workspace.clone() {
                        match crate::git::combined_diff(&root, &rel) {
                            Ok(text) => {
                                self.diff_ui = crate::ui::git_view::DiffUi::default();
                                self.diff_view = Some((rel, text));
                            }
                            Err(err) => self.toast(err, true),
                        }
                    }
                }
                if let Some(branch) = outcome.checkout {
                    if self.git_action(|root| crate::git::checkout_branch(root, &branch)) {
                        self.toast(format!("Switched to {branch}"), false);
                    }
                }
                if let Some(branch) = outcome.create_branch {
                    if self.git_action(|root| crate::git::create_branch(root, &branch)) {
                        self.git.new_branch.clear();
                        self.git.branch_menu_open = false;
                        self.toast(format!("Created branch {branch}"), false);
                    }
                }
                if outcome.pull {
                    self.git_action_msg(crate::git::pull, "Pulled");
                }
                if outcome.push {
                    self.push_branch(true);
                }
                if outcome.push_open_pr {
                    self.push_branch(true);
                }
                if outcome.open_pull_requests {
                    self.open_pull_requests();
                }
                if outcome.generate_commit_message {
                    self.generate_commit_message();
                }
                if let Some(message) = outcome.stash_push {
                    if self.git_action(|root| crate::git::stash_push(root, &message)) {
                        self.git.stash_message.clear();
                        self.git.stash_prompt_open = false;
                        self.inline_key = None;
                        self.toast("Stashed changes", false);
                    }
                }
                if let Some(index) = outcome.stash_apply {
                    if self.git_action(|root| crate::git::stash_apply(root, index)) {
                        self.inline_key = None;
                        self.toast(format!("Applied stash@{{{index}}}"), false);
                    }
                }
                if let Some(index) = outcome.stash_pop {
                    if self.git_action(|root| crate::git::stash_pop(root, index)) {
                        self.inline_key = None;
                        self.toast(format!("Popped stash@{{{index}}}"), false);
                    }
                }
                if let Some(index) = outcome.stash_drop {
                    if self.git_action(|root| crate::git::stash_drop(root, index)) {
                        self.toast(format!("Dropped stash@{{{index}}}"), false);
                    }
                }
            }
        }
        ui.add_space(space::S);
    }

    fn set_sidebar_view(&mut self, view: SidebarView) {
        if self.sidebar_view == view {
            return;
        }
        self.sidebar_view = view;
        match view {
            SidebarView::Search => self.search.focus = true,
            SidebarView::Git => self.refresh_git(),
            SidebarView::Files | SidebarView::Api => {}
        }
    }

    /// Folder a new entry should land in: the selected folder, the selected
    /// file's folder, or the workspace root.
    fn creation_parent(&self) -> PathBuf {
        match self.tree.selected.as_deref() {
            Some(path) if path.is_dir() => path.to_path_buf(),
            Some(path) => path
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_else(|| path.to_path_buf()),
            None => self.workspace.clone().unwrap_or_default(),
        }
    }

    fn start_creation(&mut self, is_dir: bool) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let parent = self.creation_parent();
        let roots = self.roots();
        let parent = if roots.iter().any(|r| parent.starts_with(r)) {
            parent
        } else {
            root
        };
        self.tree.open.insert(parent.clone());
        self.tree.invalidate();
        self.sidebar_open = true;
        self.sidebar_view = SidebarView::Files;
        self.creating = Some(NewEntry::new(parent, is_dir));
    }

    /// Commit the inline naming row, keeping it open with a message when the
    /// name is rejected.
    fn submit_creation(&mut self) {
        let Some(entry) = self.creating.take() else {
            return;
        };
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let name = entry.name.trim().to_string();
        let reject = |app: &mut Self, mut entry: NewEntry, message: String| {
            entry.error = Some(message);
            entry.focus = true;
            app.creating = Some(entry);
        };
        if name.is_empty() {
            reject(self, entry, "A name is required".into());
            return;
        }
        if name.contains(['/', '\\']) {
            reject(self, entry, "Use a name without slashes".into());
            return;
        }
        if !self.roots().iter().any(|r| entry.parent.starts_with(r)) {
            let _ = root;
            reject(self, entry, "That folder is outside the workspace".into());
            return;
        }
        match fs_ops::create_entry(&entry.parent, &name, entry.is_dir) {
            Ok(path) => {
                self.tree.open.insert(entry.parent.clone());
                self.tree.invalidate();
                self.tree.selected = Some(path.clone());
                if entry.is_dir {
                    self.tree.open.insert(path);
                } else {
                    self.open_file(path, None, None);
                }
                self.reindex_workspace();
            }
            Err(err) => reject(self, entry, err),
        }
    }

    fn tab_strip(&mut self, ui: &mut Ui, pane_rect: egui::Rect) {
        crate::ui::hscroll(ui, "tabs")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let mut close: Option<usize> = None;
                    let mut close_others: Option<usize> = None;
                    let mut pin: Option<usize> = None;
                    let mut pin_toggle: Option<usize> = None;
                    let mut move_other: Option<usize> = None;
                    let mut split = false;
                    let mut tab_rects: Vec<egui::Rect> = Vec::with_capacity(self.open.len());
                    for (idx, file) in self.open.iter().enumerate() {
                        let active = !self.settings_tab.active && self.active == Some(idx);
                        let name = file
                            .buffer
                            .path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Untitled".into());
                        let dirty = file.buffer.dirty;
                        let width = editor_view::tab_slot_width(file, &name);
                        let (rect, resp) = ui
                            .allocate_exact_size(vec2(width, space::TAB), Sense::click_and_drag());
                        tab_rects.push(rect);
                        if resp.drag_started() || (resp.dragged() && self.tab_drag == Some(idx)) {
                            self.tab_drag = Some(idx);
                        }
                        let resp = resp.on_hover_text(&name);
                        if resp.middle_clicked() {
                            close = Some(idx);
                        }
                        if self.tab_drag == Some(idx) {
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(0),
                                Stroke::new(1.0, theme::active().accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let abs = file.buffer.path.clone();
                        resp.context_menu(|ui| {
                            if ui.button("Copy Path").clicked() {
                                if let Some(p) = abs.as_ref() {
                                    ui.ctx().copy_text(p.to_string_lossy().to_string());
                                }
                                ui.close();
                            }
                            if ui.button("Copy Relative Path").clicked() {
                                let rel = abs
                                    .as_ref()
                                    .and_then(|p| {
                                        self.workspace
                                            .as_ref()
                                            .and_then(|root| p.strip_prefix(root).ok())
                                    })
                                    .map(|p| {
                                        p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")
                                    })
                                    .unwrap_or_else(|| name.clone());
                                ui.ctx().copy_text(rel);
                                ui.close();
                            }
                            if ui.button("Reveal in Explorer").clicked() {
                                if let Some(p) = abs.as_ref() {
                                    let mut cmd = std::process::Command::new("explorer");
                                    let arg = format!("/select,{}", p.display());
                                    cmd.arg(arg).spawn().ok();
                                }
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .button(if file.pinned { "Unpin Tab" } else { "Pin Tab" })
                                .clicked()
                            {
                                pin_toggle = Some(idx);
                                ui.close();
                            }
                            if ui.button("Close").clicked() {
                                close = Some(idx);
                                ui.close();
                            }
                            if ui.button("Close Others").clicked() {
                                close_others = Some(idx);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Split Editor").clicked() {
                                split = true;
                                ui.close();
                            }
                            if ui.button("Move to Other Pane").clicked() {
                                move_other = Some(idx);
                                ui.close();
                            }
                        });
                        if active {
                            ui.painter().rect_filled(rect, 0.0, theme::active().bg);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_max(
                                    rect.min,
                                    pos2(rect.right(), rect.top() + 2.0),
                                ),
                                0.0,
                                theme::active().accent,
                            );
                        } else if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, 0.0, Color32::from_white_alpha(4));
                        }
                        if idx + 1 < self.open.len() || !active {
                            ui.painter().line_segment(
                                [
                                    pos2(rect.right() - 0.5, rect.top() + 9.0),
                                    pos2(rect.right() - 0.5, rect.bottom() - 9.0),
                                ],
                                Stroke::new(1.0, theme::active().border_soft),
                            );
                        }
                        if resp.double_clicked() {
                            pin = Some(idx);
                        }
                        editor_view::paint_tab(ui, rect, file, active, &name);
                        let close_rect = egui::Rect::from_center_size(
                            pos2(rect.right() - 16.0, rect.center().y),
                            vec2(18.0, 18.0),
                        );
                        if tab_close_control(ui, idx, close_rect, dirty) {
                            close = Some(idx);
                        }
                        if resp.clicked() {
                            if ui.input(|i| i.modifiers.command) && self.second.is_some() {
                                move_other = Some(idx);
                            } else {
                                self.settings_tab.show_file();
                                self.active = Some(idx);
                                self.want_editor_focus = true;
                            }
                        }
                    }
                    if self.settings_tab.visible {
                        let active = self.settings_tab.active;
                        let idx = self.open.len();
                        let width = editor_view::settings_tab_width();
                        let (rect, resp) = ui
                            .allocate_exact_size(vec2(width, space::TAB), Sense::click_and_drag());
                        let mut close_settings = false;
                        if resp.middle_clicked() {
                            close_settings = true;
                        }
                        let resp = resp.on_hover_text("Settings");
                        resp.context_menu(|ui| {
                            if ui.button("Close").clicked() {
                                close_settings = true;
                                ui.close();
                            }
                        });
                        if active {
                            ui.painter().rect_filled(rect, 0.0, theme::active().bg);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_max(
                                    rect.min,
                                    pos2(rect.right(), rect.top() + 2.0),
                                ),
                                0.0,
                                theme::active().accent,
                            );
                        } else if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, 0.0, Color32::from_white_alpha(4));
                        }
                        if !active {
                            ui.painter().line_segment(
                                [
                                    pos2(rect.right() - 0.5, rect.top() + 9.0),
                                    pos2(rect.right() - 0.5, rect.bottom() - 9.0),
                                ],
                                Stroke::new(1.0, theme::active().border_soft),
                            );
                        }
                        editor_view::paint_settings_tab(ui, rect, active);
                        let close_rect = egui::Rect::from_center_size(
                            pos2(rect.right() - 16.0, rect.center().y),
                            vec2(18.0, 18.0),
                        );
                        if tab_close_control(ui, idx, close_rect, false) {
                            close_settings = true;
                        }
                        if resp.clicked() {
                            self.settings_tab.activate();
                            self.want_editor_focus = false;
                            self.shown_tab = None;
                        }
                        if close_settings {
                            self.settings_tab.close();
                        }
                    }
                    // Finish a tab drag: drop it into the slot under the pointer,
                    // or on an edge of the editor to open it in a split pane.
                    let drag_pointer = ui.input(|i| i.pointer.interact_pos());
                    let hover_side = if self.tab_drag.is_some() {
                        drag_pointer.and_then(|p| palette::split_zone(pane_rect, space::TAB, p))
                    } else {
                        None
                    };
                    self.split_drop = hover_side;
                    if let Some(from) = self.tab_drag {
                        if ui.input(|i| i.pointer.any_released()) {
                            let side = drag_pointer
                                .and_then(|p| palette::split_zone(pane_rect, space::TAB, p));
                            if let Some(side) = side {
                                self.drop_tab_to_split(from, side);
                            } else if let Some(p) = drag_pointer {
                                let to = tab_rects
                                    .iter()
                                    .position(|r| p.x < r.center().x)
                                    .unwrap_or(tab_rects.len().saturating_sub(1));
                                let to = if to > from { to - 1 } else { to };
                                if to != from && from < self.open.len() {
                                    let tab = self.open.remove(from);
                                    let to = to.min(self.open.len());
                                    self.open.insert(to, tab);
                                    if let Some(active) = self.active {
                                        self.active = Some(match active {
                                            a if a == from => to,
                                            a if from < a && to >= a => a - 1,
                                            a if from > a && to <= a => a + 1,
                                            a => a,
                                        });
                                    }
                                    // Pinned tabs stay left-most whatever the drop.
                                    editor_view::sort_pins(&mut self.open, &mut self.active);
                                    self.remember_open_files();
                                }
                            }
                            self.split_drop = None;
                            self.tab_drag = None;
                        }
                    }
                    if split {
                        self.toggle_split();
                    }
                    if let Some(idx) = move_other {
                        self.move_tab_to_other(idx);
                    }
                    if let Some(idx) = pin {
                        if let Some(file) = self.open.get_mut(idx) {
                            file.preview = false;
                        }
                    }
                    if let Some(idx) = pin_toggle {
                        let to = self.open.get(idx).is_some_and(|f| !f.pinned);
                        editor_view::set_pinned(&mut self.open, &mut self.active, idx, to);
                        self.remember_open_files();
                    }
                    if let Some(idx) = close {
                        self.request_close(idx);
                    }
                    // A double-clicked (promoted) tab loses the italic styling at once.
                    if pin.is_some() {
                        ui.ctx().request_repaint();
                    }
                    if let Some(keep) = close_others {
                        self.close_others(keep);
                    }
                });
            });
    }

    /// Closing a pane's last editor collapses that pane, as VS Code does. A
    /// pane created empty stays until it has held editors.
    fn collapse_empty_panes(&mut self) {
        if self.open.is_empty() {
            if self.open_had_tabs {
                let has_other = self.second.as_ref().is_some_and(|p| !p.open.is_empty());
                if has_other {
                    self.focus_second();
                    self.second = None;
                    self.open_on_right = false;
                    self.open_had_tabs = true;
                    self.second_had_tabs = false;
                    return;
                }
                self.open_had_tabs = false;
            }
        } else {
            self.open_had_tabs = true;
        }

        match self.second.as_ref() {
            Some(other) if other.open.is_empty() => {
                self.second = None;
                self.open_on_right = false;
                self.second_had_tabs = false;
            }
            Some(_) => self.second_had_tabs = true,
            None => self.second_had_tabs = false,
        }
    }

    fn editor_area(&mut self, ui: &mut Ui) {
        if self.api_open {
            let action = crate::ui::api_view::show(ui, &mut self.api, theme::active());
            if action.close {
                self.api_open = false;
            }
            return;
        }
        self.collapse_empty_panes();
        self.settings_tab.sync(self.open.len());
        let second_empty = self.second.as_ref().is_none_or(|p| p.open.is_empty());
        if self.open.is_empty() && second_empty && !self.settings_tab.visible {
            return;
        }

        let Some(mut other) = self.second.take() else {
            let rect = ui.available_rect_before_wrap();
            self.editor_rect = rect;
            self.editor_pane(ui, rect, true);
            return;
        };

        let rect = ui.available_rect_before_wrap();
        self.editor_rect = rect;
        let below = self.settings.split_below;
        let ratio = self.split_ratio.clamp(0.2, 0.8);
        let (left, divider, right) = split_rects(rect, ratio, below);
        let focus_left = !self.open_on_right;
        self.editor_pane(ui, if focus_left { left } else { right }, true);
        // The unfocused pane renders through the same code by swapping state in
        // and out, so every tab and editor action works on it unchanged.
        let saved_settings = self.settings_tab;
        self.settings_tab = SettingsTabState::default();
        std::mem::swap(&mut self.open, &mut other.open);
        std::mem::swap(&mut self.active, &mut other.active);
        self.editor_pane(ui, if focus_left { right } else { left }, false);
        std::mem::swap(&mut self.open, &mut other.open);
        std::mem::swap(&mut self.active, &mut other.active);
        self.settings_tab = saved_settings;
        self.second = Some(other);
        self.split_divider(ui, divider, below, rect);
        if std::mem::take(&mut self.want_second_focus) {
            self.focus_second();
        }
    }

    /// Path and symbol trail above the editor: `src › ui › app.rs › OxiApp › menu_bar`.
    /// Enclosing symbols come from the file's outline (outermost to innermost
    /// for the cursor line); symbol crumbs jump to their 1-based line.
    fn breadcrumbs(&mut self, ui: &mut Ui, idx: usize) {
        let theme = theme::active();
        let crumbs = {
            let Some(file) = self.open.get(idx) else {
                return;
            };
            let Some(path) = file.buffer.path.clone() else {
                return;
            };
            let lines: Vec<&str> = (0..file.buffer.line_count())
                .map(|i| file.buffer.line(i))
                .collect();
            let outline = palette::file_outline_for(&path, &lines);
            let line = file.buffer.cursor.line + 1;
            let enclosing = crate::symbols::enclosing_symbols(&outline, line);
            let mut crumbs: Vec<(String, Option<usize>)> = Vec::new();
            for part in self.rel_key(&path).split('/').filter(|p| !p.is_empty()) {
                crumbs.push((part.to_string(), None));
            }
            for sym in enclosing {
                crumbs.push((sym.name, Some(sym.line)));
            }
            crumbs
        };
        if let Some(target) = palette::breadcrumb_bar(ui, &crumbs, theme) {
            self.goto(idx, target, 1);
        }
    }

    /// One pane: its tab strip, hairline and editor.
    fn editor_pane(&mut self, ui: &mut Ui, rect: egui::Rect, focused: bool) {
        // Each pane gets its own id scope, or the two tab strips and editors
        // clash on ScrollArea ids.
        let mut pane_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .id_salt(if focused {
                    "editor-pane-main"
                } else {
                    "editor-pane-side"
                })
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut pane_ui;
        if self.open.is_empty() && !self.settings_tab.active {
            ui.painter().rect_filled(rect, 0.0, theme::active().panel);
            ui.add_space(space::XL);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("This pane is empty")
                        .size(11.5)
                        .color(theme::active().text_faint),
                );
                ui.add_space(space::XS);
                ui.label(
                    RichText::new("Click a file to open it here · Ctrl+\\ merges the split")
                        .size(10.5)
                        .color(theme::active().text_disabled),
                );
            });
            return;
        }
        let frame = Frame::new()
            .fill(theme::active().panel)
            .inner_margin(Margin::symmetric(0, 0));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            // The strip and its hairline close flush under the tabs: any item
            // spacing here would leave a dead band below the tab row.
            let gap = ui.spacing().item_spacing.y;
            ui.spacing_mut().item_spacing.y = 0.0;
            self.tab_strip(ui, rect);
            crate::ui::hline(ui, theme::active());
            ui.spacing_mut().item_spacing.y = gap;
            if self.settings_tab.active {
                self.settings_surface(ui);
                return;
            }
            let Some(idx) = self.active else { return };
            if idx >= self.open.len() {
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            if self.settings.breadcrumbs {
                self.breadcrumbs(ui, idx);
            }
            ui.spacing_mut().item_spacing.y = gap;
            self.refresh_inline_marks();
            let editor_path = self.open[idx].buffer.path.clone();
            let debug_breakpoints: Vec<(u32, bool)> = editor_path
                .as_deref()
                .map(|p| {
                    self.debug
                        .breakpoints
                        .all()
                        .iter()
                        .filter(|b| b.path == p)
                        .map(|b| (b.line, b.enabled))
                        .collect()
                })
                .unwrap_or_default();
            let debug_execution = self.debug.execution.as_ref().and_then(|(p, line)| {
                (editor_path.as_deref() == Some(p.as_path())).then_some(*line as usize)
            });
            let style = EditorStyle {
                font_size: self.settings.mono_size,
                line_numbers: self.settings.show_line_numbers,
                show_indents: self.settings.indent_guides,
                wrap: self.settings.word_wrap,
                rainbow: self.settings.rainbow_brackets,
                sticky: if self.settings.sticky_scroll {
                    self.settings.sticky_lines
                } else {
                    0
                },
                whitespace: self.settings.render_whitespace,
                ruler: self.settings.editor_ruler_column,
                minimap: self.settings.minimap,
                indent: self.settings.indent_width,
                problems: self
                    .merged_problems()
                    .into_iter()
                    .filter(|p| editor_path.as_deref() == Some(p.path.as_path()))
                    .map(|p| (p.line, p.col, p.is_error()))
                    .collect(),
                breakpoints: debug_breakpoints,
                execution_line: debug_execution,
            };
            if let Some(image) = self.open[idx].image.as_mut() {
                if focused && self.preview.open {
                    let whole = ui.available_rect_before_wrap();
                    let s = crate::ui::preview_view::split(whole);
                    ui.painter()
                        .rect_filled(s.divider, 0.0, theme::active().border);
                    let mut left = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(s.editor)
                            .layout(Layout::top_down(Align::Min)),
                    );
                    crate::ui::image_view::show(&mut left, image, theme::active());
                    self.preview_pane(ui, idx, s.preview);
                    return;
                }
                crate::ui::image_view::show(ui, image, theme::active());
                return;
            }
            self.open[idx].view.auto_close = self.settings.auto_close_brackets;
            editor_view::conflict_strip(ui, &mut self.open[idx], theme::active());
            // A tab switch hands the keyboard to the editor that just became
            // active, the way VS Code does, so the arrows work without a click.
            let active_path = self.open[idx].buffer.path.clone();
            if self.shown_tab != active_path {
                self.shown_tab = active_path;
                self.open[idx].view.want_focus = true;
            }
            if self.want_editor_focus {
                self.open[idx].view.want_focus = true;
                self.want_editor_focus = false;
            }
            let split_rect = if focused && self.preview.open {
                let whole = ui.available_rect_before_wrap();
                let s = crate::ui::preview_view::split(whole);
                ui.painter()
                    .rect_filled(s.divider, 0.0, theme::active().border);
                Some(s)
            } else {
                None
            };
            let out = match &split_rect {
                Some(s) => {
                    let mut ed = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(s.editor)
                            .layout(Layout::top_down(Align::Min)),
                    );
                    editor_view::show(&mut ed, &mut self.open[idx], theme::active(), &style)
                }
                None => editor_view::show(ui, &mut self.open[idx], theme::active(), &style),
            };
            if self.open[idx].buffer.dirty {
                self.open[idx].preview = false;
            }
            if out.save {
                self.save_tab(idx);
            }
            if let Some(line) = out.run_test {
                let ctx = ui.ctx().clone();
                self.start_test_at_line(&ctx, idx, Some(line));
            }
            if let Some(line) = out.toggle_breakpoint {
                if let Some(path) = self.open[idx].buffer.path.clone() {
                    self.debug.toggle_breakpoint(&path, line as u32);
                }
            }
            if let Some(cmd) = out.command {
                // Menu picks that need more than the buffer: they run here so
                // the editor stays ignorant of panels, tabs and the disk.
                match cmd {
                    EditorCommand::Palette => self.open_palette(PaletteMode::Commands),
                    EditorCommand::Goto => self.goto = Some(String::new()),
                    EditorCommand::SplitEditor => self.toggle_split(),
                    EditorCommand::CloseTab => self.request_close(idx),
                    EditorCommand::Revert => self.revert_tab(idx),
                    EditorCommand::CopyPath => {
                        if let Some(path) = self.open[idx].buffer.path.clone() {
                            let text = path.display().to_string();
                            ui.ctx().copy_text(text);
                            self.toast("Copied path", false);
                        }
                    }
                    EditorCommand::ToggleTerminal => self.toggle_terminal(),
                    EditorCommand::GotoDefinition => self.goto_definition(),
                    EditorCommand::InsertSnippet => self.open_snippet_palette(),
                    EditorCommand::RevertChange(line) => self.revert_inline_change(idx, line),
                    EditorCommand::EditWithAi => self.begin_ai_edit(),
                }
            }
            if let Some(action) = out.selection_action {
                self.selection_agent_action(idx, action);
            }
            if focused {
                self.editor_anchor = out.selection_anchor;
            }
            if out.zoom != 0.0 {
                let next = if out.zoom <= -1000.0 {
                    12.5
                } else {
                    (self.settings.mono_size + out.zoom).clamp(10.0, 22.0)
                };
                if (next - self.settings.mono_size).abs() > f32::EPSILON {
                    self.settings.mono_size = next;
                    self.save_user_settings();
                }
            }
            if let Some(s) = split_rect {
                self.preview_pane(ui, idx, s.preview);
            }
        });
        if !focused {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if ui.input(|i| i.pointer.any_pressed()) && rect.contains(pos) {
                    self.want_second_focus = true;
                }
            }
        }
    }

    /// Draw the side-by-side preview for tab `idx` in `rect`, reading the
    /// buffer text live so edits show up as they are typed.
    fn preview_pane(&mut self, ui: &mut Ui, idx: usize, rect: egui::Rect) {
        let Some(file) = self.open.get(idx) else {
            return;
        };
        let path = file.buffer.path.clone();
        let name = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string());
        let text = file.buffer.text();
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min))
                .id_salt("preview-pane"),
        );
        let out = crate::ui::preview_view::show(
            &mut child,
            &name,
            path.as_deref(),
            &text,
            theme::active(),
        );
        if out.close {
            self.preview.close();
        }
        if let Some(target) = out.open_link {
            let mut bases = Vec::new();
            if let Some(ws) = self.workspace.clone() {
                bases.push(ws);
            }
            if let Some(parent) = path.as_deref().and_then(|p| p.parent()) {
                bases.push(parent.to_path_buf());
            }
            self.open_link_target(&target, &bases);
        }
    }

    fn split_divider(&mut self, ui: &mut Ui, rect: egui::Rect, below: bool, whole: egui::Rect) {
        let resp = ui.interact(rect, Id::unique("editor-split-divider"), Sense::drag());
        let hot = resp.hovered() || resp.dragged();
        ui.painter().rect_filled(
            rect,
            0.0,
            if hot {
                theme::active().accent
            } else {
                theme::active().border
            },
        );
        if hot {
            ui.ctx().set_cursor_icon(if below {
                egui::CursorIcon::ResizeVertical
            } else {
                egui::CursorIcon::ResizeHorizontal
            });
        }
        if resp.dragged() {
            let delta = if below {
                ui.input(|i| i.pointer.delta().y)
            } else {
                ui.input(|i| i.pointer.delta().x)
            };
            let span = if below { whole.height() } else { whole.width() };
            if span > 1.0 {
                self.split_ratio = (self.split_ratio + delta / span).clamp(0.2, 0.8);
            }
        }
        if resp.double_clicked() {
            self.split_ratio = 0.5;
        }
    }

    /// Split the editor, or fold the split back into a single pane.
    fn toggle_split(&mut self) {
        if let Some(mut other) = self.second.take() {
            for tab in other.open.drain(..) {
                let duplicate = self
                    .open
                    .iter()
                    .any(|f| f.buffer.path.is_some() && f.buffer.path == tab.buffer.path);
                if !duplicate {
                    self.open.push(tab);
                }
            }
            if self.active.is_none() && !self.open.is_empty() {
                self.active = Some(self.open.len() - 1);
            }
            self.open_had_tabs = !self.open.is_empty();
            self.second_had_tabs = false;
            self.open_on_right = false;
            self.remember_open_files();
            return;
        }
        if self.open.is_empty() {
            return;
        }
        if self.open.len() == 1 {
            // One editor only: show the same file in the new group the way
            // VS Code does, so a split never leaves an empty pane behind.
            let Some(idx) = self.active else {
                return;
            };
            let is_image = self.open[idx].image.is_some();
            let Some(path) = self.open[idx].buffer.path.clone().filter(|_| !is_image) else {
                return;
            };
            let text = self.open[idx].buffer.text();
            let mut copy = OpenFile::new(Buffer::from_text(Some(path), &text));
            self.restore_folds(&mut copy);
            self.second = Some(SecondPane {
                open: vec![copy],
                active: Some(0),
            });
            self.focus_second();
            self.open_had_tabs = true;
            self.second_had_tabs = true;
            return;
        }
        let mut moved = Vec::new();
        if let Some(idx) = self.active {
            if idx < self.open.len() {
                moved.push(self.open.remove(idx));
                self.active = if self.open.is_empty() {
                    None
                } else {
                    Some(idx.min(self.open.len() - 1))
                };
            }
        }
        let active = if moved.is_empty() { None } else { Some(0) };
        self.second = Some(SecondPane {
            open: moved,
            active,
        });
        self.focus_second();
        self.open_had_tabs = true;
        self.second_had_tabs = true;
    }

    /// Open a tab dragged onto a split edge in the other pane, splitting when
    /// the editor is not split yet.
    fn drop_tab_to_split(&mut self, idx: usize, side: palette::SplitSide) {
        let Some(path) = self.open.get(idx).and_then(|f| f.buffer.path.clone()) else {
            return;
        };
        self.move_tab_to_other(idx);
        let in_focused = self
            .open
            .iter()
            .any(|f| f.buffer.path.as_deref() == Some(path.as_path()));
        self.open_on_right = match side {
            palette::SplitSide::Left => !in_focused,
            palette::SplitSide::Right => in_focused,
        };
        self.want_second_focus = false;
        self.want_editor_focus = true;
        self.split_drop = None;
    }

    /// Move the focused pane's state into the second slot, and vice versa.
    fn focus_second(&mut self) {
        let Some(mut other) = self.second.take() else {
            return;
        };
        std::mem::swap(&mut self.open, &mut other.open);
        std::mem::swap(&mut self.active, &mut other.active);
        self.second = Some(other);
        self.open_on_right = !self.open_on_right;
        self.remember_open_files();
    }

    /// Send one tab to the other pane, splitting first if needed.
    fn move_tab_to_other(&mut self, idx: usize) {
        if self.second.is_none() {
            if let Some(i) = self.active {
                if i != idx {
                    self.active = Some(idx);
                }
            }
            self.toggle_split();
            return;
        }
        if idx >= self.open.len() {
            return;
        }
        let tab = self.open.remove(idx);
        if self.active == Some(idx) {
            self.active = if self.open.is_empty() {
                None
            } else {
                Some(idx.min(self.open.len() - 1))
            };
        } else if let Some(a) = self.active {
            if a > idx {
                self.active = Some(a - 1);
            }
        }
        if let Some(other) = self.second.as_mut() {
            other.active = Some(other.open.len());
            other.open.push(tab);
        }
        self.remember_open_files();
    }

    /// Open a path in the second pane, creating the pane when it is missing.
    fn open_file_second(&mut self, path: PathBuf) {
        let text = match fs_ops::read_text(&path) {
            Ok(text) => text,
            Err(e) => {
                self.toast(e, true);
                return;
            }
        };
        let mut buffer = Buffer::from_text(Some(path), &text);
        if crate::fs_ops::skip_highlighting(text.len()) {
            buffer.lang = crate::lang::Lang::Plain;
        }
        let mut tab = OpenFile::new(buffer);
        self.restore_folds(&mut tab);
        if self.second.is_none() {
            self.second = Some(SecondPane {
                open: Vec::new(),
                active: None,
            });
        }
        if let Some(pane) = self.second.as_mut() {
            pane.active = Some(pane.open.len());
            pane.open.push(tab);
        }
        self.second_had_tabs = true;
        self.remember_open_files();
    }

    fn reindex_workspace(&mut self) {
        if self.index.is_empty() && !self.index_pending {
            return;
        }
        let roots = self.roots();
        if !roots.is_empty() {
            let excludes = self.settings.excludes();
            self.index.clear();
            self.index_pending = true;
            let tx = self.jobs_tx.clone();
            std::thread::spawn(move || {
                let files = fs_ops::index_roots(&roots, fs_ops::MAX_INDEX_FILES, &excludes);
                let _ = tx.send(JobResult::Index(files));
            });
        }
    }

    fn handle_fs_action(&mut self, ctx: &egui::Context, action: FsAction) {
        match action {
            FsAction::AddFolder => self.choose_add_folder(),
            FsAction::RemoveRoot(path) => self.remove_root(&path),
            FsAction::OpenFile(path) => {
                if ctx.input(|i| i.modifiers.command) {
                    self.open_file_second(path);
                } else {
                    self.open_preview(path, None, None);
                }
            }
            FsAction::OpenFilePermanent(path) => self.open_file(path, None, None),
            FsAction::NewEntry { parent, is_dir } => {
                self.tree.open.insert(parent.clone());
                self.tree.selected = Some(parent.clone());
                self.sidebar_open = true;
                self.sidebar_view = SidebarView::Files;
                self.creating = Some(NewEntry::new(parent, is_dir));
            }
            FsAction::Rename(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.fs_prompt = Some(FsPrompt {
                    kind: PromptKind::Rename,
                    target: path,
                    value: name,
                });
            }
            FsAction::Delete(path) => {
                self.fs_prompt = Some(FsPrompt {
                    kind: PromptKind::Delete,
                    target: path,
                    value: String::new(),
                });
            }
            FsAction::FileHistory(path) => self.file_history.open(path),
            FsAction::OpenTrash => self.trash.open(),
            FsAction::Reveal(path) => {
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(format!("/select,{}", path.display()))
                        .spawn();
                }
                #[cfg(not(target_os = "windows"))]
                {
                    if let Some(parent) = path.parent() {
                        let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                    }
                }
            }
            FsAction::Refresh => {
                self.tree.invalidate();
                self.index.clear();
                self.reindex_workspace();
                if self.tests_open {
                    self.refresh_test_tree();
                }
            }
            FsAction::CollapseAll => self.tree.collapse_all(),
            FsAction::CloseEditor(path) => self.close_path(&path),
            FsAction::CloseOthers(path) => {
                let keep = self
                    .open
                    .iter()
                    .position(|f| f.buffer.path.as_deref() == Some(path.as_path()));
                if let Some(keep) = keep {
                    for idx in (0..self.open.len()).rev() {
                        if !editor_view::close_others_keeps(&self.open, keep, idx) {
                            self.close_tab(idx);
                        }
                    }
                    self.active = Some(
                        self.open
                            .iter()
                            .position(|f| f.buffer.path.as_deref() == Some(path.as_path()))
                            .unwrap_or(0),
                    );
                }
            }
            FsAction::CopyPath(path) => {
                ctx.copy_text(path.display().to_string());
                self.toast("Path copied", false);
            }
            FsAction::Duplicate(path) => {
                let Some(root) = self.root_of(&path) else {
                    return;
                };
                match fs_ops::duplicate_entry(&root, &path) {
                    Ok(copy) => {
                        let name = copy
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "item".into());
                        self.tree.selected = Some(copy);
                        self.tree.invalidate();
                        self.reindex_workspace();
                        self.toast(format!("Created {name}"), false);
                    }
                    Err(e) => self.toast(e, true),
                }
            }
            FsAction::CompareWith(path) => {
                let Some(root) = self.root_of(&path) else {
                    return;
                };
                let mut files = self.index.clone();
                if files.is_empty() {
                    let roots = self.roots();
                    files = fs_ops::index_roots(&roots, 2000, &self.settings.excludes());
                }
                files.retain(|f| root.join(f) != path);
                self.compare_pick = Some(ComparePick {
                    source: path,
                    query: String::new(),
                    selected: 0,
                    files,
                });
            }
            FsAction::Move { from, to_dir } => {
                let Some(root) = self.root_of(&from) else {
                    return;
                };
                match fs_ops::move_target(&root, &from, &to_dir) {
                    Ok(target) if target == from => {}
                    Ok(target) if target.exists() => {
                        self.move_confirm = Some((from, to_dir));
                    }
                    Ok(_) => self.apply_move(from, to_dir, false),
                    Err(e) => self.toast(e, true),
                }
            }
        }
    }

    /// Move `from` into `to_dir`, rewriting every open tab and the tree state
    /// that pointed into the old location.
    fn apply_move(&mut self, from: PathBuf, to_dir: PathBuf, replace: bool) {
        let Some(root) = self.root_of(&from) else {
            return;
        };
        let result = if replace {
            fs_ops::move_entry_replace(&root, &from, &to_dir)
        } else {
            fs_ops::move_entry(&root, &from, &to_dir)
        };
        match result {
            Ok(new_path) => {
                self.rewrite_paths(&from, &new_path);
                self.tree.selected = Some(new_path.clone());
                self.tree.invalidate();
                self.reindex_workspace();
                let label = new_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "item".into());
                self.toast(format!("Moved to {label}"), false);
            }
            Err(e) => self.toast(e, true),
        }
    }

    /// Point open tabs, MRU entries, expanded folders and closed-tab history at
    /// the new path after `from` moved to `to`.
    fn rewrite_paths(&mut self, from: &std::path::Path, to: &std::path::Path) {
        for file in self
            .open
            .iter_mut()
            .chain(self.second.iter_mut().flat_map(|p| p.open.iter_mut()))
        {
            if let Some(path) = file.buffer.path.as_mut() {
                if let Some(updated) = fs_ops::remap_path(path, from, to) {
                    *path = updated;
                }
            }
        }
        for path in self.mru.iter_mut() {
            if let Some(updated) = fs_ops::remap_path(path, from, to) {
                *path = updated;
            }
        }
        if let Some(path) = self.last_active_path.as_mut() {
            if let Some(updated) = fs_ops::remap_path(path, from, to) {
                *path = updated;
            }
        }
        let expanded: Vec<PathBuf> = self.tree.open.iter().cloned().collect();
        for path in expanded {
            if let Some(updated) = fs_ops::remap_path(&path, from, to) {
                self.tree.open.remove(&path);
                self.tree.open.insert(updated);
            }
        }
        self.closed_tabs.remap(from, to);
        if self.switcher.open {
            self.switcher.open = false;
            self.switcher.order.clear();
            self.switcher_paths.clear();
        }
        self.remember_open_files();
    }

    fn open_compare(&mut self, left: PathBuf, right: PathBuf) {
        let root = self.workspace.clone();
        match (fs_ops::read_text(&left), fs_ops::read_text(&right)) {
            (Ok(a), Ok(b)) => {
                let rel = |p: &std::path::Path| {
                    root.as_ref()
                        .and_then(|r| p.strip_prefix(r).ok())
                        .map(|r| r.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_else(|| p.to_string_lossy().replace('\\', "/"))
                };
                self.compare =
                    crate::ui::diff_view::CompareState::build(rel(&left), rel(&right), &a, &b);
            }
            (Err(e), _) | (_, Err(e)) => self.toast(e, true),
        }
    }

    fn close_path(&mut self, path: &std::path::Path) {
        if let Some(idx) = self
            .open
            .iter()
            .position(|f| f.buffer.path.as_deref() == Some(path))
        {
            self.close_tab(idx);
        }
    }

    /// Query `git blame` for the active file's caret line, cached per line
    /// until the file, its timestamp or the repository head changes.
    fn refresh_blame(&mut self) {
        let Some(idx) = self.active else {
            self.blame = None;
            return;
        };
        let Some(root) = self.workspace.clone() else {
            self.blame = None;
            return;
        };
        let Some(file) = self.open.get(idx) else {
            self.blame = None;
            return;
        };
        if file.image.is_some() || file.buffer.dirty || !self.git.status.repo {
            self.blame = None;
            return;
        }
        let Some(path) = file.buffer.path.clone() else {
            self.blame = None;
            return;
        };
        let Ok(rel) = path.strip_prefix(&root) else {
            self.blame = None;
            return;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let line = file.buffer.cursor.line + 1;
        let mtime = std::fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let head = self
            .git
            .info
            .commits
            .first()
            .map(|c| c.hash.clone())
            .unwrap_or_default();
        let key = (path, mtime, head);
        if self.blame_key.as_ref() != Some(&key) {
            self.blame_key = Some(key);
            self.blame_lines.clear();
        }
        self.blame = match self.blame_lines.get(&line) {
            Some(blame) => Some(blame.clone()),
            None => match crate::git::blame_line(&root, &rel, line) {
                Ok(blame) => {
                    self.blame_lines.insert(line, blame.clone());
                    Some(blame)
                }
                Err(_) => None,
            },
        };
    }

    /// Recomputes the active file's working-tree change markers when its path,
    /// timestamp or HEAD changes. Untracked/unchanged files get no marks.
    fn refresh_inline_marks(&mut self) {
        let Some(idx) = self.active else {
            return;
        };
        if idx >= self.open.len() {
            return;
        }
        if !self.inline_changes {
            if !self.open[idx].view.inline_marks.is_empty() {
                self.open[idx].view.inline_marks.clear();
            }
            self.inline_key = None;
            return;
        }
        let Some(root) = self.workspace.clone() else {
            return;
        };
        if !self.git.status.repo || self.open[idx].image.is_some() {
            if !self.open[idx].view.inline_marks.is_empty() {
                self.open[idx].view.inline_marks.clear();
            }
            return;
        }
        let Some(path) = self.open[idx].buffer.path.clone() else {
            return;
        };
        let Ok(rel) = path.strip_prefix(&root) else {
            self.open[idx].view.inline_marks.clear();
            return;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let mtime = std::fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let head = self
            .git
            .info
            .commits
            .first()
            .map(|c| c.hash.clone())
            .unwrap_or_default();
        let key = (path, mtime, head);
        if self.inline_key.as_ref() == Some(&key) {
            return;
        }
        self.inline_key = Some(key);
        let marks = crate::git::working_diff(&root, &rel)
            .map(|diff| crate::git::line_marks(&diff))
            .unwrap_or_default();
        self.open[idx].view.inline_marks = marks;
    }

    /// Reverts the working-tree hunk containing one inline-marked line.
    fn revert_inline_change(&mut self, idx: usize, line: usize) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let Some(path) = self.open.get(idx).and_then(|f| f.buffer.path.clone()) else {
            return;
        };
        let Ok(rel) = path.strip_prefix(&root) else {
            return;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let result = crate::git::working_diff(&root, &rel).and_then(|diff| {
            let mark = crate::git::line_marks(&diff)
                .into_iter()
                .find(|m| m.line == line)
                .ok_or_else(|| "No change to revert on this line.".to_string())?;
            let hunk = diff
                .hunks
                .get(mark.hunk)
                .ok_or_else(|| "That change is no longer available.".to_string())?;
            crate::git::revert_working_hunk(&root, &rel, hunk)
        });
        match result {
            Ok(()) => {
                self.toast("Reverted change", false);
                self.refresh_git();
                self.inline_key = None;
                self.blame_key = None;
                self.blame = None;
                if let Some(file) = self.open.get_mut(idx) {
                    if !file.buffer.dirty {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            file.buffer.reload(&text);
                        }
                    }
                }
            }
            Err(err) => self.toast(err, true),
        }
    }

    fn statusbar(&mut self, ui: &mut Ui) {
        let mut sign_in = false;
        let mut start_update = false;
        let mut toggle_eol = false;
        self.refresh_blame();
        ui.horizontal_centered(|ui| {
            ui.add_space(space::L);
            let mut shown_path = false;
            if let Some(idx) = self.active {
                if let Some(file) = self.open.get(idx) {
                    let rel = file
                        .buffer
                        .path
                        .as_ref()
                        .map(|p| crate::util::display_path(p, self.workspace.as_deref()))
                        .unwrap_or_default();
                    let label = ui.add(
                        egui::Label::new(
                            RichText::new(rel)
                                .size(11.0)
                                .color(theme::active().text_dim),
                        )
                        .truncate(),
                    );
                    let _ = label;
                    if file.buffer.dirty {
                        ui.label(RichText::new("●").size(9.0).color(theme::active().accent));
                    }
                    if let Some(blame) = &self.blame {
                        ui.add_space(space::M);
                        editor_view::blame_label(ui, blame, theme::active());
                    }
                    shown_path = true;

                    let image_dims = file.image.as_ref().map(|i| i.dimensions());
                    let sel = file.buffer.selection().map(|(s, e)| {
                        let mut count = 0usize;
                        for line in s.line..=e.line {
                            let len = file.buffer.len_of_line(line);
                            let from = if line == s.line { s.col } else { 0 };
                            let to = if line == e.line { e.col } else { len };
                            count += to.saturating_sub(from);
                            if line != e.line {
                                count += 1;
                            }
                        }
                        count
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(space::L);
                        self.agent_badge(ui);
                        sign_in |= self.account_badge(ui);
                        start_update |= self.update_chip(ui);
                        self.usage_badge(ui);
                        ui.add_space(space::M);
                        ui.label(
                            RichText::new(
                                image_dims
                                    .clone()
                                    .unwrap_or_else(|| file.buffer.position_label()),
                            )
                            .size(11.0)
                            .color(theme::active().text_faint),
                        );
                        if let Some(n) = sel.filter(|n| *n > 0) {
                            ui.label(
                                RichText::new(format!("{n} selected"))
                                    .size(11.0)
                                    .color(theme::active().text_faint),
                            );
                        }
                        if self.git.status.repo && !self.git.status.branch.is_empty() {
                            ui.label(
                                RichText::new(&self.git.status.branch)
                                    .size(11.0)
                                    .color(theme::active().text_faint),
                            )
                            .on_hover_text("Current Git branch");
                        }
                        if image_dims.is_none() {
                            ui.label(
                                RichText::new(file.buffer.encoding_label())
                                    .size(11.0)
                                    .color(theme::active().text_faint),
                            );
                            let eol = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(file.buffer.eol_label())
                                            .size(11.0)
                                            .color(theme::active().text_faint),
                                    )
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text(
                                    "Click to switch between LF and CRLF (applied on save)",
                                );
                            if eol.clicked() {
                                toggle_eol = true;
                            }
                        }
                        ui.label(
                            RichText::new(if image_dims.is_some() {
                                "Image"
                            } else {
                                file.buffer.lang.label()
                            })
                            .size(11.0)
                            .color(theme::active().text_faint),
                        );
                    });
                }
            }
            ui.add_space(space::M);
            if crate::ui::problems_view::badge(
                ui,
                &self.merged_problems(),
                self.diag_running || self.lint_running,
                theme::active(),
            ) {
                self.toggle_problems();
            }
            if !shown_path {
                ui.label(
                    RichText::new("Ready")
                        .size(11.0)
                        .color(theme::active().text_faint),
                );
                if self.git.status.repo && !self.git.status.branch.is_empty() {
                    ui.add_space(space::S);
                    ui.label(
                        RichText::new(&self.git.status.branch)
                            .size(11.0)
                            .color(theme::active().text_faint),
                    )
                    .on_hover_text("Current Git branch");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(space::L);
                    self.agent_badge(ui);
                    sign_in |= self.account_badge(ui);
                    start_update |= self.update_chip(ui);
                });
            }
        });
        if start_update {
            // A click has to land the new build in this session, not the next
            // launch: the poll loop installs and closes once it is staged.
            self.updater.start();
            ui.ctx().request_repaint();
        }
        if sign_in {
            self.agent_open = true;
            self.agent.signin.begin();
            self.agent_ui.stick_bottom = true;
            self.agent.signout_error = None;
            self.agent_cmd.send(Cmd::SignIn);
        }
        if toggle_eol {
            if let Some(idx) = self.active {
                if let Some(file) = self.open.get_mut(idx) {
                    file.buffer.toggle_eol();
                }
            }
        }
    }

    /// Who is signed in, at the foot of the window beside the agent state.
    /// Returns `true` when the signed-out chip was clicked.
    fn account_badge(&self, ui: &mut Ui) -> bool {
        let t = theme::active();
        let Some(profile) = self.agent.profile.as_ref() else {
            let (rect, resp) = ui.allocate_exact_size(vec2(66.0, 19.0), egui::Sense::click());
            let hot = resp.hovered();
            ui.painter().rect(
                rect,
                egui::CornerRadius::same(5),
                if hot {
                    t.accent_soft
                } else {
                    egui::Color32::TRANSPARENT
                },
                egui::Stroke::new(1.0, if hot { t.accent_line } else { t.border }),
                egui::StrokeKind::Inside,
            );
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(
                    pos2(rect.left() + 12.0, rect.center().y),
                    vec2(11.0, 11.0),
                ),
                Icon::SignIn,
                t.accent_text,
                1.1,
            );
            ui.painter().text(
                pos2(rect.left() + 22.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                "Sign in",
                theme::ui_font(11.0),
                t.accent_text,
            );
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            return resp
                .on_hover_text(
                    RichText::new("Sign in to Kilo Code")
                        .size(11.0)
                        .color(t.text_dim),
                )
                .clicked();
        };
        let name = if profile.name.is_empty() {
            profile.email.clone()
        } else {
            profile.name.clone()
        };
        let galley = ui
            .painter()
            .layout_no_wrap(name.clone(), theme::ui_font(11.0), t.text_faint);
        let width = galley.size().x.min(120.0) + 26.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 19.0), egui::Sense::hover());
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                pos2(rect.left() + 6.0, rect.center().y),
                vec2(11.0, 11.0),
            ),
            Icon::User,
            t.text_faint,
            1.1,
        );
        ui.painter().text(
            pos2(rect.left() + 15.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            design::ellipsize(&name, width - 20.0, 5.6),
            theme::ui_font(11.0),
            t.text_faint,
        );
        let _ = resp.on_hover_text(
            RichText::new(format!("Signed in as {} · {}", name, profile.email))
                .size(11.0)
                .color(t.text_dim),
        );
        false
    }

    /// The update chip at the foot of the window. One click downloads the new
    /// build, swaps it in and restarts this editor; while that runs the chip
    /// turns into a progress bar so the wait is visible from anywhere.
    fn update_chip(&self, ui: &mut Ui) -> bool {
        let t = theme::active();
        let Some(chip) = crate::ui::update_chip(&self.updater, t) else {
            return false;
        };
        ui.add_space(space::M);
        let font = theme::ui_medium(10.5);
        let galley = ui
            .painter()
            .layout_no_wrap(chip.label.clone(), font.clone(), t.text);
        let width = (galley.size().x + 24.0).max(84.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 19.0), Sense::click());
        if chip.clickable && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let radius = egui::CornerRadius::same((rect.height() * 0.5) as u8);
        match chip.fraction {
            Some(fraction) => {
                crate::ui::progress_track(ui.painter(), rect, t, fraction, chip.color);
                ui.painter()
                    .galley(rect.center() - galley.size() * 0.5, galley, t.text);
            }
            None => {
                let fill = if resp.hovered() {
                    chip.color.gamma_multiply(1.18)
                } else {
                    chip.color
                };
                ui.painter().rect_filled(rect, radius, fill);
                // The galley carries its own colour, so the label on the solid
                // chip is laid out white rather than tinted like a link.
                let white = ui.painter().layout_no_wrap(
                    chip.label.clone(),
                    font.clone(),
                    egui::Color32::WHITE,
                );
                ui.painter().galley(
                    rect.center() - white.size() * 0.5,
                    white,
                    egui::Color32::WHITE,
                );
            }
        }
        let resp = resp.on_hover_text(RichText::new(chip.tip).size(11.0).color(t.text_dim));
        chip.clickable && resp.clicked()
    }

    fn usage_badge(&self, ui: &mut Ui) {
        if !self.settings.show_usage || !self.agent.ready() {
            return;
        }
        let usage = self.agent.usage();
        if usage.total() == 0 && usage.cost <= 0.0 {
            return;
        }
        let tokens = if usage.total() >= 10_000 {
            format!("{:.1}k tok", usage.total() as f64 / 1000.0)
        } else {
            format!("{} tok", usage.total())
        };
        ui.add_space(space::M);
        let label = ui.add(
            egui::Label::new(
                RichText::new(tokens)
                    .size(10.5)
                    .color(theme::active().text_faint),
            )
            .truncate(),
        );
        if usage.cost > 0.0 {
            ui.add_space(space::XS);
            ui.label(
                RichText::new(format!("${:.4}", usage.cost))
                    .size(10.5)
                    .color(theme::active().text_faint),
            );
        }
        let model = self
            .settings
            .model
            .as_ref()
            .map(|m| m.label())
            .unwrap_or_else(|| "Auto".to_string());
        let window = context_window_for(&self.settings.model);
        let used = usage.total();
        let pct = (used as f32 / window as f32 * 100.0).clamp(0.0, 100.0);
        let label = label.on_hover_ui(|ui| {
            let t = theme::active();
            ui.set_width(186.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Context · {pct:.0}%"))
                        .size(10.5)
                        .color(t.text_faint),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            fmt_tokens(used as f64),
                            fmt_tokens(window as f64)
                        ))
                        .size(10.5)
                        .color(t.text_dim),
                    );
                });
            });
            let frac = (used as f32 / window as f32).clamp(0.0, 1.0);
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 4.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(2), t.surface_hi);
            ui.painter().rect_filled(
                egui::Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height())),
                egui::CornerRadius::same(2),
                if frac > 0.9 { t.red } else { t.accent },
            );
            ui.add_space(6.0);
            row(ui, "Input", &fmt_tokens(usage.input as f64));
            row(ui, "Output", &fmt_tokens(usage.output as f64));
            row(ui, "Total", &fmt_tokens(used as f64));
            row(
                ui,
                "Cost",
                &if usage.cost > 0.0 {
                    format!("${:.4}", usage.cost)
                } else {
                    "$0.00".to_string()
                },
            );
            row(ui, "Model", &model);
        });
        let _ = label;
    }

    fn agent_badge(&self, ui: &mut Ui) {
        let (color, text) = match &self.agent.status {
            crate::agent::AgentStatus::Ready { .. } => (
                theme::active().accent,
                if self.agent.is_busy() {
                    "Agent Working"
                } else {
                    "Agent Ready"
                },
            ),
            crate::agent::AgentStatus::Starting => (theme::active().yellow, "Agent Starting"),
            crate::agent::AgentStatus::Offline(_) => (theme::active().red, "Agent Offline"),
        };
        ui.label(
            RichText::new(text)
                .size(11.0)
                .color(theme::active().text_faint),
        );
        let (rect, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, color);
    }

    fn agent_section(&mut self, ui: &mut Ui) {
        self.agent.titles = self.settings.session_titles.clone();
        self.checkpoints.observe(
            self.agent.active.as_deref(),
            &self.agent.messages,
            self.workspace.as_deref(),
        );
        self.agent_ui.turn_checkpoints = self.checkpoints.view_for(self.agent.active.as_deref());
        let staged = self.pending_edits.observe(
            self.agent.active.as_deref(),
            &self.agent.messages,
            self.workspace.as_deref(),
            &self.checkpoints,
        );
        if staged > 0 {
            let paths: Vec<std::path::PathBuf> = self
                .pending_edits
                .edits()
                .iter()
                .map(|e| e.path.clone())
                .collect();
            crate::checkpoints::reload_buffers(&mut self.open, &paths);
        }
        self.agent_ui.pending_edits = self.pending_edits.edits().to_vec();
        if let Some(second) = self.agent_ui.second.as_deref_mut() {
            second.pending_edits = self.pending_edits.edits().to_vec();
        }
        if self.agent_ui.mention_files.is_empty() {
            if let Some(root) = &self.workspace {
                self.agent_ui.mention_files = fs_ops::index_files(root, fs_ops::MAX_INDEX_FILES);
            }
        }
        let session_model = self.active_session_model();
        let actions = agent_panel::show(
            ui,
            &self.agent,
            &mut self.agent_ui,
            theme::active(),
            agent_panel::AgentPrefs {
                model: session_model.as_ref(),
                agent_name: self.settings.agent.as_deref(),
                full_auto: self.settings.full_auto,
                free_only: self.settings.free_agents_only,
                reasoning: self.settings.reasoning.as_deref(),
                pinned: &self.settings.pinned_sessions,
            },
        );
        self.handle_agent_actions(actions);
        self.show_templates_manager(ui.ctx());
        if self.pending_session_focus {
            self.pending_session_focus = false;
            self.agent_ui.focus_composer = true;
        }
        if self.agent_store_dirty && self.agent_store_saved_at.elapsed().as_millis() >= 1200 {
            self.save_agent_store();
        }
    }

    fn open_add_model(&mut self, provider_mode: bool) {
        let providers = crate::model_config::config_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| crate::model_config::providers(&text))
            .unwrap_or_default();
        let current = self
            .settings
            .model
            .as_ref()
            .map(|m| m.provider_id.clone())
            .unwrap_or_default();
        let provider = if provider_mode {
            String::new()
        } else if providers.contains(&current) {
            current
        } else {
            providers.first().cloned().unwrap_or_default()
        };
        let mut state = crate::ui::add_model::AddModelState::new(provider, providers);
        state.provider_mode = provider_mode;
        self.add_model = Some(state);
    }

    fn add_model_modal(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.add_model.take() else {
            return;
        };
        crate::ui::add_model::show(ctx, &mut form);
        if form.close {
            return;
        }
        if form.submit {
            if form.ollama || form.provider.trim().eq_ignore_ascii_case("ollama") {
                let model_id = form.model_id.trim().to_string();
                if model_id.is_empty() {
                    form.error = Some("Enter an Ollama model name, for example qwen2.5-coder:7b.".into());
                    form.submit = false;
                    self.add_model = Some(form);
                    return;
                }
                self.settings.ollama_model = model_id.clone();
                self.settings.model = Some(crate::agent::ollama::choice_for(&model_id));
                self.save_user_settings();
                crate::agent::ollama::probe_async(&self.settings.ollama_base_url);
                self.toast(format!("Using Ollama model {model_id}"), false);
                return;
            }
            let Some(path) = crate::model_config::config_path() else {
                form.error = Some("Could not locate Kilo's config folder.".into());
                form.submit = false;
                self.add_model = Some(form);
                return;
            };
            match crate::model_config::add_provider_model(
                &path,
                &form.provider,
                &form.base_url,
                &form.api_key,
                &form.model_id,
                &form.name,
            ) {
                Ok(()) => {
                    let provider_id = form.provider.trim().to_string();
                    let model_id = form.model_id.trim().to_string();
                    let label = if form.name.trim().is_empty() {
                        model_id.clone()
                    } else {
                        form.name.trim().to_string()
                    };
                    self.settings.model = Some(crate::config::ModelChoice {
                        provider_id,
                        model_id,
                    });
                    self.save_user_settings();
                    self.agent_cmd.send(Cmd::Restart);
                    self.agent.status = crate::agent::AgentStatus::Starting;
                    self.toast(format!("Added {label} — restarting Kilo"), false);
                    return;
                }
                Err(err) => {
                    form.error = Some(err);
                    form.submit = false;
                }
            }
        }
        self.add_model = Some(form);
    }

    // ---------------------------------------------------------------------
    // Language server client
    // ---------------------------------------------------------------------

    fn lsp_root_for(&self, path: &std::path::Path) -> PathBuf {
        self.workspace.clone().unwrap_or_else(|| {
            path.parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."))
        })
    }

    fn lsp_active_context(&self) -> Option<(PathBuf, usize, usize, String)> {
        let idx = self.active?;
        let file = self.open.get(idx)?;
        let path = file.buffer.path.clone()?;
        let line = file.buffer.cursor.line;
        let col = file.buffer.cursor.col;
        let line_text = file.buffer.line(line).to_string();
        Some((path, line, col, line_text))
    }

    fn lsp_prepare(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self
            .open
            .iter()
            .find(|f| f.buffer.path.as_deref() == Some(path))
            .is_some_and(|f| crate::fs_ops::skip_highlighting(f.buffer.text().len()))
        {
            return Err("Language features are off for large files".into());
        }
        let root = self.lsp_root_for(path);
        let result = self.lsp.ensure(&root, path);
        self.sync_lsp_documents();
        result.map(|_| ())
    }

    fn lsp_ensure_active(&mut self) {
        let Some(idx) = self.active else {
            return;
        };
        let Some(path) = self.open.get(idx).and_then(|f| f.buffer.path.clone()) else {
            return;
        };
        let large = self
            .open
            .get(idx)
            .is_some_and(|f| crate::fs_ops::skip_highlighting(f.buffer.text().len()));
        if large {
            return;
        }
        let root = self.lsp_root_for(&path);
        if let Err(message) = self.lsp.ensure(&root, &path) {
            if crate::lsp::language_for_path(&path).is_some()
                && !self.lsp_toasted.contains(&message)
            {
                self.lsp_toasted.push(message.clone());
                self.toast(message, true);
            }
        }
    }

    fn sync_lsp_documents(&mut self) {
        let files: Vec<(PathBuf, String)> = self
            .open
            .iter()
            .filter_map(|f| f.buffer.path.as_ref().map(|p| (p.clone(), f.buffer.text())))
            .filter(|(_, text)| !crate::fs_ops::skip_highlighting(text.len()))
            .collect();
        for (path, text) in files {
            if crate::lsp::language_for_path(&path)
                .is_some_and(|(_, kind)| self.lsp.is_running(kind))
            {
                self.lsp.sync(&path, &text);
            }
        }
    }

    fn merged_problems(&self) -> Vec<crate::diagnostics::Diagnostic> {
        crate::diagnostics::merge_problems([
            self.problems.clone(),
            self.lsp_problems.clone(),
            self.lint_problems.clone(),
            self.terminal.task_problems(),
        ])
    }

    fn lsp_anchor(&self, ctx: &egui::Context) -> egui::Pos2 {
        let screen = ctx.content_rect();
        match ctx.input(|i| i.pointer.hover_pos()) {
            Some(p) if screen.contains(p) => pos2(p.x + 16.0, p.y + 18.0),
            _ => pos2(screen.center().x - 200.0, screen.top() + 110.0),
        }
    }

    fn lsp_preview(&self, edit: &crate::lsp::WorkspaceEdit) -> Vec<crate::lsp::FilePreview> {
        let root = self.workspace.clone();
        let open = &self.open;
        crate::lsp::preview_workspace_edit(edit, root.as_deref(), &|path| {
            if let Some(f) = open.iter().find(|f| f.buffer.path.as_deref() == Some(path)) {
                return Some(f.buffer.text());
            }
            std::fs::read_to_string(path).ok()
        })
    }

    fn apply_file_previews(&mut self, files: &[crate::lsp::FilePreview], label: &str) {
        let root = self.workspace.clone();
        let mut updated = 0usize;
        for file in files {
            let mut handled = false;
            for tab in self.open.iter_mut() {
                if tab.buffer.path.as_deref() == Some(file.path.as_path()) {
                    tab.buffer.replace_all_text(&file.new);
                    tab.preview = false;
                    handled = true;
                    updated += 1;
                    break;
                }
            }
            if !handled {
                if let Some(second) = self.second.as_mut() {
                    for tab in second.open.iter_mut() {
                        if tab.buffer.path.as_deref() == Some(file.path.as_path()) {
                            tab.buffer.replace_all_text(&file.new);
                            tab.preview = false;
                            handled = true;
                            updated += 1;
                            break;
                        }
                    }
                }
            }
            if !handled {
                match std::fs::write(&file.path, &file.new) {
                    Ok(()) => updated += 1,
                    Err(e) => self.toast(format!("Could not write {}: {e}", file.rel), true),
                }
            }
            if let Some(root) = root.as_ref() {
                if let Ok(rel) = file.path.strip_prefix(root) {
                    self.symbol_index
                        .update_file_text(&rel.to_string_lossy().replace('\\', "/"), &file.new);
                }
            }
            let is_open = self
                .open
                .iter()
                .any(|f| f.buffer.path.as_deref() == Some(file.path.as_path()));
            if is_open {
                self.lsp.sync(&file.path, &file.new);
            }
        }
        self.ws_symbols = self.symbol_index.workspace_symbols();
        self.toast(format!("{label}: {updated} files updated"), false);
    }

    fn try_lsp_definition(&mut self) -> bool {
        let Some((path, line, col, line_text)) = self.lsp_active_context() else {
            return false;
        };
        if self.lsp_prepare(&path).is_err() {
            return false;
        }
        match self.lsp.definition(&path, line, col, &line_text) {
            Ok(()) => {
                self.lsp_def_fallback = true;
                true
            }
            Err(_) => false,
        }
    }

    fn try_lsp_references(&mut self) -> bool {
        let Some((path, line, col, line_text)) = self.lsp_active_context() else {
            return false;
        };
        if self.lsp_prepare(&path).is_err() {
            return false;
        }
        match self.lsp.references(&path, line, col, &line_text) {
            Ok(()) => {
                self.lsp_ref_fallback = true;
                true
            }
            Err(_) => false,
        }
    }

    fn show_hover(&mut self) {
        let Some((path, line, col, line_text)) = self.lsp_active_context() else {
            return;
        };
        if let Err(message) = self.lsp_prepare(&path) {
            self.toast(message, true);
            return;
        }
        if let Err(message) = self.lsp.hover(&path, line, col, &line_text) {
            self.toast(message, true);
        }
    }

    fn signature_help(&mut self) {
        let Some((path, line, col, line_text)) = self.lsp_active_context() else {
            return;
        };
        if let Err(message) = self.lsp_prepare(&path) {
            self.toast(message, true);
            return;
        }
        if let Err(message) = self.lsp.signature_help(&path, line, col, &line_text) {
            self.toast(message, true);
        }
    }

    fn quick_fix(&mut self) {
        let Some((path, line, _, line_text)) = self.lsp_active_context() else {
            return;
        };
        let len = line_text.chars().count();
        if let Err(message) = self.lsp_prepare(&path) {
            self.toast(message, true);
            return;
        }
        if let Err(message) = self.lsp.code_actions(&path, line, len, &line_text) {
            self.toast(message, true);
        }
    }

    /// "Edit with AI…": open the instruction box above the selection (or the
    /// current line) of the active editor.
    fn begin_ai_edit(&mut self) {
        let Some(idx) = self.active else {
            self.toast("Open a file to edit with AI", true);
            return;
        };
        self.ai_edit.model = self.settings.model.clone();
        let anchor = self.editor_anchor;
        if !self.ai_edit.begin_edit(&self.open[idx].buffer, anchor) {
            self.toast(
                "Select some code or place the caret on a line to edit",
                true,
            );
            return;
        }
        self.ai_edit_idx = Some(idx);
    }

    /// Ask the AI to fix the line a diagnostic points at.
    fn ai_fix_problem(&mut self, problem: &crate::diagnostics::Diagnostic) {
        let same = self
            .active
            .and_then(|idx| self.open.get(idx))
            .and_then(|f| f.buffer.path.clone())
            .as_deref()
            == Some(problem.path.as_path());
        if !same {
            self.open_file(problem.path.clone(), Some(problem.line), Some(problem.col));
        }
        let Some(idx) = self.active else {
            return;
        };
        self.ai_edit.model = self.settings.model.clone();
        let line = problem.line.saturating_sub(1);
        let message = format!("{}: {}", problem.severity.label(), problem.message);
        let anchor = if same { self.editor_anchor } else { None };
        if !self
            .ai_edit
            .begin_fix(&self.open[idx].buffer, line, &message, anchor)
        {
            self.toast("That line has nothing for the AI to fix", true);
            return;
        }
        self.ai_edit_idx = Some(idx);
    }

    /// "Fix this diagnostic": use an LSP quick fix when one is offered,
    /// otherwise fall back to an AI rewrite of the line behind a diff preview.
    fn fix_problem(&mut self, problem: &crate::diagnostics::Diagnostic) {
        let same = self
            .active
            .and_then(|idx| self.open.get(idx))
            .and_then(|f| f.buffer.path.clone())
            .as_deref()
            == Some(problem.path.as_path());
        if !same {
            self.open_file(problem.path.clone(), Some(problem.line), Some(problem.col));
        }
        if self.lsp_prepare(&problem.path).is_ok() {
            if let Some(idx) = self.active {
                let file = &self.open[idx];
                if file.buffer.path.as_deref() == Some(problem.path.as_path()) {
                    let line = problem
                        .line
                        .saturating_sub(1)
                        .min(file.buffer.line_count().saturating_sub(1));
                    let line_text = file.buffer.line(line).to_string();
                    let len = line_text.chars().count();
                    if self
                        .lsp
                        .code_actions(&problem.path, line, len, &line_text)
                        .is_ok()
                    {
                        self.lsp_fix_problem = Some(problem.clone());
                        return;
                    }
                }
            }
        }
        self.ai_fix_problem(problem);
    }

    /// Apply the preferred (or first) quick fix for a problem. Returns false
    /// when the server offered nothing so the caller can fall back to the AI.
    fn apply_problem_quick_fix(&mut self, actions: &[crate::lsp::CodeAction]) -> bool {
        let Some(action) = actions
            .iter()
            .find(|a| a.preferred)
            .or_else(|| actions.first())
        else {
            return false;
        };
        if let Some(edit) = action.edit.clone() {
            let files = self.lsp_preview(&edit);
            if !files.is_empty() {
                self.apply_file_previews(&files, &action.title);
                return true;
            }
        }
        self.toast(format!("{} needs no edit", action.title), false);
        true
    }

    fn poll_ai_edit(&mut self, ctx: &egui::Context) {
        self.ai_edit.poll();
        if matches!(self.ai_edit.stage, crate::ai_edit::Stage::Requesting) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn ai_edit_popup(&mut self, ctx: &egui::Context) {
        let action = crate::ui::ai_edit_view::show(ctx, &mut self.ai_edit, theme::active());
        use crate::ui::ai_edit_view::AiEditAction as A;
        match action {
            A::None => {}
            A::Submit => {
                self.ai_edit.submit();
            }
            A::Regenerate => {
                self.ai_edit.regenerate();
            }
            A::Reject | A::Dismiss => {
                self.ai_edit.dismiss();
                self.ai_edit_idx = None;
            }
            A::Accept => self.accept_ai_edit(),
        }
    }

    fn accept_ai_edit(&mut self) {
        let Some(idx) = self.ai_edit_idx.or(self.active) else {
            self.ai_edit.dismiss();
            return;
        };
        let Some(file) = self.open.get_mut(idx) else {
            self.ai_edit.dismiss();
            return;
        };
        if self.ai_edit.accept(&mut file.buffer) {
            file.preview = false;
            self.ai_edit_idx = None;
            self.toast("Applied AI edit", false);
        }
    }

    fn rename_symbol(&mut self) {
        let Some((path, line, col, line_text)) = self.lsp_active_context() else {
            return;
        };
        let Some(word) = self.word_at_caret() else {
            self.toast("Place the caret on a symbol to rename", true);
            return;
        };
        self.lsp_rename_prompt = Some(LspRenamePrompt {
            word: word.clone(),
            value: word,
            focus: true,
            path,
            line,
            col,
            line_text,
        });
    }

    fn submit_rename_symbol(&mut self, prompt: LspRenamePrompt) {
        let new_name = prompt.value.trim().to_string();
        if new_name.is_empty() || new_name == prompt.word {
            return;
        }
        if let Some((_, kind)) = crate::lsp::language_for_path(&prompt.path) {
            if crate::lsp::find_on_path(kind.command()).is_some() {
                if let Err(message) = self.lsp_prepare(&prompt.path) {
                    self.toast(message, true);
                    return;
                }
                match self.lsp.rename(
                    &prompt.path,
                    prompt.line,
                    prompt.col,
                    &prompt.line_text,
                    &new_name,
                ) {
                    Ok(()) => {
                        self.lsp_rename_pending = Some((prompt.word, new_name));
                        return;
                    }
                    Err(message) => {
                        self.toast(message, true);
                        return;
                    }
                }
            }
        }
        self.preview_fallback_rename(&prompt.word, &new_name);
    }

    fn preview_fallback_rename(&mut self, word: &str, new_name: &str) {
        let root = self.workspace.clone().or_else(|| {
            self.active
                .and_then(|i| self.open.get(i))
                .and_then(|f| f.buffer.path.as_ref())
                .and_then(|p| p.parent())
                .map(|p| p.to_path_buf())
        });
        let Some(root) = root else {
            self.toast("Open a folder to rename across the project", true);
            return;
        };
        let open = &self.open;
        let files = crate::lsp::fallback_rename_preview(&root, word, new_name, &|path| {
            if let Some(f) = open.iter().find(|f| f.buffer.path.as_deref() == Some(path)) {
                return Some(f.buffer.text());
            }
            std::fs::read_to_string(path).ok()
        });
        if files.is_empty() {
            self.toast(format!("No occurrences of {word} found"), true);
            return;
        }
        self.lsp_rename_preview = Some(crate::lsp::RenamePreviewUi {
            word: word.to_string(),
            new_name: new_name.to_string(),
            files,
            from_lsp: false,
        });
    }

    fn show_lsp_references(&mut self, locations: &[crate::lsp::Location]) {
        let root = self.workspace.clone();
        let mut items = Vec::new();
        for loc in locations {
            let rel = match root.as_deref().and_then(|r| loc.path.strip_prefix(r).ok()) {
                Some(p) => p.to_string_lossy().replace('\\', "/"),
                None => loc.path.to_string_lossy().replace('\\', "/"),
            };
            let text = self
                .open
                .iter()
                .find(|f| f.buffer.path.as_deref() == Some(loc.path.as_path()))
                .map(|f| f.buffer.text())
                .or_else(|| std::fs::read_to_string(&loc.path).ok())
                .unwrap_or_default();
            let line_no = loc.range.start.line as usize + 1;
            let line_text = text.split('\n').nth(line_no - 1).unwrap_or("").to_string();
            let col = crate::lsp::char_col_from_utf16(&line_text, loc.range.start.character) + 1;
            let snippet: String = line_text.trim().chars().take(140).collect();
            items.push(palette::ReferenceItem {
                rel,
                line: line_no,
                col,
                snippet,
            });
        }
        if items.is_empty() {
            self.toast("No references found", true);
            return;
        }
        let title = self.word_at_caret().unwrap_or_default();
        self.reference_items = items;
        self.references.open = true;
        self.references.title = title;
        self.references.selected = 0;
        self.references.focus = true;
    }

    fn lsp_location_target(&self, loc: &crate::lsp::Location) -> (usize, usize) {
        let line = loc.range.start.line as usize + 1;
        let text = self
            .open
            .iter()
            .find(|f| f.buffer.path.as_deref() == Some(loc.path.as_path()))
            .map(|f| f.buffer.text())
            .or_else(|| std::fs::read_to_string(&loc.path).ok())
            .unwrap_or_default();
        let line_text = text.split('\n').nth(line.saturating_sub(1)).unwrap_or("");
        let col = crate::lsp::char_col_from_utf16(line_text, loc.range.start.character) + 1;
        (line, col)
    }

    /// Ctrl+PageDown / Go to Next Editor: walk the strip including the
    /// virtual Settings tab when it is open.
    fn cycle_editor_tab(&mut self, step: isize) {
        let files = self.open.len();
        let total = files + usize::from(self.settings_tab.visible);
        if total <= 1 {
            return;
        }
        let cur = if self.settings_tab.active {
            files
        } else {
            self.active.unwrap_or(0)
        };
        let next = (cur as isize + step).rem_euclid(total as isize) as usize;
        if next == files && self.settings_tab.visible {
            self.settings_tab.activate();
            self.shown_tab = None;
            self.want_editor_focus = false;
        } else if next < files {
            self.settings_tab.show_file();
            self.active = Some(next);
            self.want_editor_focus = true;
        }
    }

    fn active_file_path(&self) -> Option<PathBuf> {
        self.active
            .and_then(|idx| self.open.get(idx))
            .and_then(|file| file.buffer.path.clone())
    }

    fn toggle_breakpoint_at_cursor(&mut self) {
        let Some(idx) = self.active else {
            return;
        };
        let Some(path) = self.open[idx].buffer.path.clone() else {
            return;
        };
        let line = self.open[idx].buffer.cursor.line as u32;
        self.debug.toggle_breakpoint(&path, line);
    }

    fn debug_continue(&mut self) {
        if let Err(message) = self.debug.continue_() {
            self.toast(message, true);
        }
    }

    fn debug_step_over(&mut self) {
        if let Err(message) = self.debug.next() {
            self.toast(message, true);
        }
    }

    fn debug_step_into(&mut self) {
        if let Err(message) = self.debug.step_in() {
            self.toast(message, true);
        }
    }

    fn debug_step_out(&mut self) {
        if let Err(message) = self.debug.step_out() {
            self.toast(message, true);
        }
    }

    fn debug_pause(&mut self) {
        if let Err(message) = self.debug.pause() {
            self.toast(message, true);
        }
    }

    fn debug_stop(&mut self) {
        self.debug.stop();
    }

    fn debug_start_or_continue(&mut self) {
        match self.debug.status() {
            crate::dap::DebugStatus::Stopped => self.debug_continue(),
            crate::dap::DebugStatus::Starting | crate::dap::DebugStatus::Running => {}
            crate::dap::DebugStatus::Idle | crate::dap::DebugStatus::Terminated => {
                self.start_debugging()
            }
        }
    }

    fn start_debugging(&mut self) {
        self.debug_open = true;
        let active = self.active_file_path();
        let root = self
            .workspace
            .clone()
            .or_else(|| {
                active
                    .as_ref()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            })
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let lang_hint = active
            .as_deref()
            .and_then(crate::dap::DebugLanguage::from_path);
        let configs = crate::dap::load_launch_configs(&root);
        let config = configs
            .iter()
            .find(
                |config| match (config.language(active.as_deref()), lang_hint) {
                    (Some(a), Some(b)) => a == b,
                    _ => false,
                },
            )
            .or_else(|| configs.first())
            .cloned()
            .or_else(|| {
                lang_hint.and_then(|lang| {
                    crate::dap::default_launch_config(lang, active.as_deref(), &root)
                })
            });
        let Some(config) = config else {
            let message = match lang_hint {
                Some(lang) if crate::dap::find_adapter(lang).is_none() => {
                    crate::dap::no_adapter_message(lang)
                }
                _ => crate::dap::CONFIGURE_PROMPT.to_string(),
            };
            self.debug.set_message(message.clone());
            self.toast(message, true);
            return;
        };
        let Some(lang) = config.language(active.as_deref()).or(lang_hint) else {
            let message = format!(
                "No debug adapter installed for this file type (install lldb-dap / debugpy / dlv)"
            );
            self.debug.set_message(message.clone());
            self.toast(message, true);
            return;
        };
        let Some(adapter) = crate::dap::find_adapter(lang) else {
            let message = crate::dap::no_adapter_message(lang);
            self.debug.set_message(message.clone());
            self.toast(message, true);
            return;
        };
        if let Err(message) = self.debug.start(&root, config, adapter) {
            self.debug.set_message(message.clone());
            self.toast(message, true);
        }
    }

    fn create_launch_json(&mut self) {
        let Some(root) = self.workspace.clone() else {
            return;
        };
        let path = root.join(".oxicode").join("launch.json");
        if path.exists() {
            self.open_file(path, None, None);
            return;
        }
        let active = self.active_file_path();
        let lang = active
            .as_deref()
            .and_then(crate::dap::DebugLanguage::from_path)
            .unwrap_or(crate::dap::DebugLanguage::Rust);
        let program = match lang {
            crate::dap::DebugLanguage::Python | crate::dap::DebugLanguage::Go => active
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            _ => String::new(),
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = crate::dap::starter_launch_json(lang, &program);
        match std::fs::write(&path, text) {
            Ok(()) => {
                self.toast("Created .oxicode/launch.json", false);
                self.open_file(path, None, None);
            }
            Err(e) => self.toast(format!("Could not write launch.json: {e}"), true),
        }
    }

    fn apply_debug_output(&mut self, out: crate::ui::debug_view::DebugOutput) {
        use crate::ui::debug_view::DebugAction;
        if out.close {
            self.debug_open = false;
        }
        if let Some(action) = out.action {
            match action {
                DebugAction::Start => self.start_debugging(),
                DebugAction::Continue => self.debug_continue(),
                DebugAction::StepOver => self.debug_step_over(),
                DebugAction::StepInto => self.debug_step_into(),
                DebugAction::StepOut => self.debug_step_out(),
                DebugAction::Pause => self.debug_pause(),
                DebugAction::Stop => self.debug_stop(),
            }
        }
        if let Some((path, line)) = out.toggle_breakpoint {
            self.debug.toggle_breakpoint(&path, line);
        }
        if let Some((path, line, enabled)) = out.set_breakpoint_enabled {
            self.debug.set_breakpoint_enabled(&path, line, enabled);
        }
        if let Some((path, line)) = out.remove_breakpoint {
            self.debug.remove_breakpoint(&path, line);
        }
        if let Some((path, line)) = out.jump {
            self.open_file(path, Some(line as usize), Some(1));
        }
        if let Some(frame) = out.select_frame {
            self.debug.select_frame(frame);
        }
        if let Some(reference) = out.load_variables {
            self.debug.request_variables(reference);
        }
        if let Some(expr) = out.add_watch {
            self.debug.add_watch(&expr);
        }
        if let Some(idx) = out.remove_watch {
            self.debug.remove_watch(idx);
        }
        if let Some(expr) = out.evaluate {
            self.debug.evaluate(&expr);
        }
        if out.clear_console {
            self.debug.clear_console();
        }
        if out.create_launch_json {
            self.create_launch_json();
        }
    }

    fn poll_debug(&mut self, ctx: &egui::Context) {
        let events = self.debug.poll();
        let mut jumped = false;
        for event in events {
            match event {
                crate::dap::DapEvent::Stopped { location, .. } => {
                    self.debug_open = true;
                    self.debug_ui.reset_for_new_stop();
                    if let Some((path, line)) = location {
                        if !jumped {
                            self.open_file(path, Some(line as usize + 1), Some(1));
                            jumped = true;
                        }
                    }
                    ctx.request_repaint();
                }
                crate::dap::DapEvent::Terminated => ctx.request_repaint(),
                crate::dap::DapEvent::Error { message } => self.toast(message, true),
                crate::dap::DapEvent::Initialized
                | crate::dap::DapEvent::Launched
                | crate::dap::DapEvent::Continued
                | crate::dap::DapEvent::Output { .. } => ctx.request_repaint(),
            }
        }
        if self.debug.is_live() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    fn poll_lsp(&mut self, ctx: &egui::Context) {
        self.lsp_ensure_active();
        self.sync_lsp_documents();
        let events = self.lsp.poll();
        for event in events {
            match event {
                crate::lsp::LspEvent::Initialized { .. } => {
                    self.sync_lsp_documents();
                }
                crate::lsp::LspEvent::Diagnostics { .. } => {}
                crate::lsp::LspEvent::Hover { text, .. } => {
                    let title = self.word_at_caret().unwrap_or_else(|| "Hover".into());
                    let anchor = self.lsp_anchor(ctx);
                    self.lsp_hover = Some(crate::lsp::HoverUi {
                        title: format!("Hover · {title}"),
                        text,
                        anchor,
                    });
                }
                crate::lsp::LspEvent::Definition { locations } => {
                    if let Some(loc) = locations.first() {
                        self.lsp_def_fallback = false;
                        let (line, col) = self.lsp_location_target(loc);
                        let path = loc.path.clone();
                        self.open_file(path, Some(line), Some(col));
                    } else if self.lsp_def_fallback {
                        self.lsp_def_fallback = false;
                        self.goto_definition_builtin();
                    } else {
                        self.toast("No definition found", true);
                    }
                }
                crate::lsp::LspEvent::References { locations } => {
                    if locations.is_empty() {
                        if self.lsp_ref_fallback {
                            self.lsp_ref_fallback = false;
                            self.find_references_builtin();
                        } else {
                            self.toast("No references found", true);
                        }
                    } else {
                        self.lsp_ref_fallback = false;
                        self.show_lsp_references(&locations);
                    }
                }
                crate::lsp::LspEvent::Rename { edit } => {
                    if let Some((word, new_name)) = self.lsp_rename_pending.take() {
                        let files = self.lsp_preview(&edit);
                        if files.is_empty() {
                            self.toast(format!("Rename '{word}' made no changes"), true);
                        } else {
                            self.lsp_rename_preview = Some(crate::lsp::RenamePreviewUi {
                                word,
                                new_name,
                                files,
                                from_lsp: true,
                            });
                        }
                    }
                }
                crate::lsp::LspEvent::CodeActions { actions } => {
                    if let Some(problem) = self.lsp_fix_problem.take() {
                        if !self.apply_problem_quick_fix(&actions) {
                            self.ai_fix_problem(&problem);
                        }
                    } else {
                        let anchor = self.lsp_anchor(ctx);
                        self.lsp_quick_fix = Some(crate::lsp::QuickFixUi {
                            actions,
                            selected: 0,
                            anchor,
                        });
                    }
                }
                crate::lsp::LspEvent::Signature { help } => {
                    let title = self.word_at_caret().unwrap_or_else(|| "Signature".into());
                    let anchor = self.lsp_anchor(ctx);
                    self.lsp_signature = Some(crate::lsp::SignatureUi {
                        title,
                        help,
                        anchor,
                    });
                }
                crate::lsp::LspEvent::RequestFailed { what, message } => {
                    if what == "quick fix" {
                        if let Some(problem) = self.lsp_fix_problem.take() {
                            self.ai_fix_problem(&problem);
                            continue;
                        }
                    }
                    self.toast(format!("LSP {what} failed: {message}"), true);
                }
                crate::lsp::LspEvent::Error { message } => self.toast(message, true),
            }
        }
        self.lsp_problems = self.lsp.diagnostics();
        for kind in [
            crate::lsp::ServerKind::RustAnalyzer,
            crate::lsp::ServerKind::TypeScript,
            crate::lsp::ServerKind::Pyright,
            crate::lsp::ServerKind::Gopls,
        ] {
            if self.lsp.is_running(kind) {
                ctx.request_repaint_after(Duration::from_millis(120));
                break;
            }
        }
    }

    fn lsp_rename_modal(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.lsp_rename_prompt.take() else {
            return;
        };
        let mut close = false;
        let mut submit = false;
        let screen = ctx.content_rect();
        let width = 360.0f32.min(screen.width() - 40.0);
        egui::Area::new(Id::unique("lsp-rename-scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.left_top())
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(120));
                if resp.clicked() {
                    close = true;
                }
            });
        egui::Area::new(Id::unique("lsp-rename-prompt"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                (screen.top() + screen.height() * 0.25).max(screen.top() + 40.0),
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    })
                    .inner_margin(Margin::same(space::M as i8))
                    .show(ui, |ui| {
                        ui.set_width(width - space::M * 2.0);
                        ui.label(
                            RichText::new(format!("Rename Symbol · {}", prompt.word))
                                .font(crate::theme::ui_medium(12.5))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::S);
                        let edit = crate::ui::field(
                            ui,
                            ui.available_width(),
                            &mut prompt.value,
                            crate::ui::Field::new("lsp-rename-input", 13.0, theme::active())
                                .hint("New name"),
                            theme::active(),
                        );
                        if prompt.focus {
                            edit.request_focus();
                            prompt.focus = false;
                        }
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if enter && (edit.has_focus() || edit.lost_focus()) {
                            submit = true;
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    });
            });
        if submit && !close {
            self.submit_rename_symbol(prompt);
            return;
        }
        if !close {
            self.lsp_rename_prompt = Some(prompt);
        }
    }

    fn lsp_popups(&mut self, ctx: &egui::Context) {
        let theme = *theme::active();
        if let Some(hover) = &self.lsp_hover {
            if crate::lsp::show_hover(ctx, hover, &theme) || ctx.input(|i| i.pointer.any_click()) {
                self.lsp_hover = None;
            }
        }
        if let Some(sig) = &self.lsp_signature {
            if crate::lsp::show_signature(ctx, sig, &theme) {
                self.lsp_signature = None;
            }
        }
        let quick_action = match self.lsp_quick_fix.as_mut() {
            Some(state) => crate::lsp::show_quick_fix(ctx, state, &theme),
            None => crate::lsp::QuickFixAction::None,
        };
        match quick_action {
            crate::lsp::QuickFixAction::Pick(idx) => {
                let action = self
                    .lsp_quick_fix
                    .take()
                    .and_then(|ui_state| ui_state.actions.into_iter().nth(idx));
                if let Some(action) = action {
                    if let Some(edit) = action.edit.clone() {
                        let files = self.lsp_preview(&edit);
                        if files.is_empty() {
                            self.toast("Quick fix made no changes", true);
                        } else {
                            let title = action.title.clone();
                            self.apply_file_previews(&files, &title);
                        }
                    } else {
                        self.toast(format!("{} needs no edit", action.title), false);
                    }
                }
            }
            crate::lsp::QuickFixAction::Cancel => self.lsp_quick_fix = None,
            crate::lsp::QuickFixAction::None => {}
        }
        let rename_action = match self.lsp_rename_preview.as_ref() {
            Some(preview) => crate::lsp::show_rename_preview(ctx, preview, &theme),
            None => crate::lsp::RenamePreviewAction::None,
        };
        match rename_action {
            crate::lsp::RenamePreviewAction::Apply => {
                if let Some(preview) = self.lsp_rename_preview.take() {
                    let label = format!("Renamed '{}' to '{}'", preview.word, preview.new_name);
                    self.apply_file_previews(&preview.files, &label);
                }
            }
            crate::lsp::RenamePreviewAction::Cancel => self.lsp_rename_preview = None,
            crate::lsp::RenamePreviewAction::None => {}
        }
    }

    fn rename_modal(&mut self, ctx: &egui::Context) {
        let Some((id, mut value)) = self.rename_session.take() else {
            return;
        };
        let mut close = false;
        let mut submit = false;
        let screen = ctx.content_rect();
        let width = 360.0f32.min(screen.width() - 40.0);
        egui::Area::new(Id::unique("rename-scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.left_top())
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(120));
                if resp.clicked() {
                    close = true;
                }
            });
        egui::Area::new(Id::unique("rename-session"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                (screen.top() + screen.height() * 0.25).max(screen.top() + 40.0),
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    })
                    .inner_margin(Margin::same(space::M as i8))
                    .show(ui, |ui| {
                        ui.set_width(width - space::M * 2.0);
                        ui.label(
                            RichText::new("Rename Session")
                                .font(crate::theme::ui_medium(12.5))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::S);
                        let edit = crate::ui::field(
                            ui,
                            ui.available_width(),
                            &mut value,
                            crate::ui::Field::new("rename-session", 13.0, theme::active())
                                .hint("Session name"),
                            theme::active(),
                        );
                        if self.rename_focus {
                            edit.request_focus();
                            self.rename_focus = false;
                        }
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if enter && (edit.has_focus() || edit.lost_focus()) {
                            submit = true;
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    });
            });
        if submit && !close {
            let name = value.trim().to_string();
            if name.is_empty() {
                self.settings.session_titles.remove(&id);
            } else {
                self.settings
                    .session_titles
                    .insert(id.clone(), name.clone());
            }
            self.save_user_settings();
            self.agent.titles = self.settings.session_titles.clone();
            self.agent.store.rename(&id, &name);
            self.save_agent_store();
            self.toast(
                format!(
                    "Renamed session to {}",
                    if name.is_empty() { "Untitled" } else { &name }
                ),
                false,
            );
            close = true;
        }
        if !close {
            self.rename_session = Some((id, value));
        }
    }

    fn discard_modal(&mut self, ctx: &egui::Context) {
        let Some(rel) = self.pending_discard.clone() else {
            return;
        };
        let mut close = false;
        let mut confirm = false;
        let screen = ctx.content_rect();
        let width = 360.0f32.min(screen.width() - 40.0);
        egui::Area::new(Id::unique("discard-scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.left_top())
            .interactable(false)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(120));
            });
        egui::Area::new(Id::unique("discard-modal"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                (screen.top() + screen.height() * 0.3).max(screen.top() + 40.0),
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    })
                    .inner_margin(Margin::same(space::M as i8))
                    .show(ui, |ui| {
                        ui.set_width(width - space::M * 2.0);
                        ui.label(
                            RichText::new("Discard changes")
                                .font(crate::theme::ui_medium(12.5))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::XS);
                        ui.label(
                            RichText::new(format!(
                                "Throw away local changes to {}? This cannot be undone.",
                                rel
                            ))
                            .size(11.5)
                            .color(theme::active().text_dim),
                        );
                        ui.add_space(space::M);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Discard").size(11.0).color(Color32::WHITE),
                                    )
                                    .fill(theme::active().red)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(space::RADIUS_S))
                                    .min_size(vec2(78.0, 26.0)),
                                )
                                .clicked()
                            {
                                confirm = true;
                            }
                            if crate::ui::ghost_button(ui, "Cancel", theme::active()).clicked() {
                                close = true;
                            }
                        });
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    });
            });
        if confirm {
            if let Some(root) = self.workspace.clone() {
                match crate::git::discard(&root, &rel) {
                    Ok(()) => {
                        self.toast(format!("Discarded {rel}"), false);
                        self.refresh_git();
                    }
                    Err(err) => self.toast(err, true),
                }
            }
            self.pending_discard = None;
        } else if close {
            self.pending_discard = None;
        }
    }

    fn diff_modal(&mut self, ctx: &egui::Context) {
        if self.diff_view.is_none() {
            return;
        }
        let root = self.workspace.clone();
        let outcome = crate::ui::git_view::diff_modal(
            ctx,
            &mut self.diff_view,
            &mut self.diff_ui,
            root.as_deref(),
            theme::active(),
        );
        if outcome.close {
            self.diff_view = None;
        }
        if let Some(rel) = outcome.changed_path {
            self.refresh_git();
            self.blame_key = None;
            self.blame_lines.clear();
            self.blame = None;
            if let Some(root) = root {
                let abs = root.join(&rel);
                for file in self.open.iter_mut() {
                    if file.buffer.path.as_deref() == Some(abs.as_path()) && !file.buffer.dirty {
                        if let Ok(text) = std::fs::read_to_string(&abs) {
                            file.buffer.reload(&text);
                        }
                    }
                }
                if let Some(second) = self.second.as_mut() {
                    for file in second.open.iter_mut() {
                        if file.buffer.path.as_deref() == Some(abs.as_path()) && !file.buffer.dirty
                        {
                            if let Ok(text) = std::fs::read_to_string(&abs) {
                                file.buffer.reload(&text);
                            }
                        }
                    }
                }
            }
        }
    }

    fn move_confirm_modal(&mut self, ctx: &egui::Context) {
        let Some((from, to_dir)) = self.move_confirm.clone() else {
            return;
        };
        let name = from
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| from.display().to_string());
        let folder = to_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| to_dir.display().to_string());
        let screen = ctx.content_rect();
        let width = 380.0f32.min(screen.width() - 40.0);
        let mut confirm = false;
        let mut cancel = false;
        egui::Area::new(Id::unique("move-confirm-scrim"))
            .order(Order::Foreground)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                if resp.clicked() {
                    cancel = true;
                }
            });
        egui::Area::new(Id::unique("move-confirm"))
            .order(crate::ui::MODAL_ORDER)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                screen.center().y - 86.0,
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .inner_margin(Margin::same(space::L as i8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 44,
                        spread: 0,
                        color: Color32::from_black_alpha(190),
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 32.0);
                        ui.label(
                            RichText::new("Replace existing item?")
                                .font(theme::ui_medium(13.5))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::S);
                        ui.label(
                            RichText::new(format!(
                                "“{name}” already exists in “{folder}”. Moving it here replaces the existing item."
                            ))
                            .size(11.5)
                            .color(theme::active().text_dim),
                        );
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel = true;
                        }
                        ui.add_space(space::L);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let button = egui::Button::new(
                                    RichText::new("Replace").size(12.0).color(Color32::WHITE),
                                )
                                .fill(theme::active().red)
                                .corner_radius(CornerRadius::same(space::RADIUS_M))
                                .min_size(vec2(76.0, 28.0));
                                if ui.add(button).clicked() {
                                    confirm = true;
                                }
                                ui.add_space(space::XS);
                                if crate::ui::secondary_button(ui, "Cancel", theme::active()).clicked()
                                {
                                    cancel = true;
                                }
                            });
                        });
                    });
            });
        if confirm && !cancel {
            self.move_confirm = None;
            self.apply_move(from, to_dir, true);
        } else if cancel {
            self.move_confirm = None;
        }
    }

    fn compare_pick_modal(&mut self, ctx: &egui::Context) {
        let Some(mut pick) = self.compare_pick.take() else {
            return;
        };
        let root = self.workspace.clone();
        let source_rel = self.rel_key(&pick.source);
        let source_name = pick
            .source
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| source_rel.clone());
        let q = pick.query.trim().to_lowercase();
        let mut matches: Vec<&String> = pick
            .files
            .iter()
            .filter(|f| {
                if q.is_empty() {
                    return true;
                }
                f.to_lowercase().contains(&q) || crate::util::fuzzy_score(&q, f).is_some()
            })
            .collect();
        if !q.is_empty() {
            matches.sort_by_key(|f| {
                let lower = f.to_lowercase();
                let exact = if lower.contains(&q) { 0 } else { 1 };
                (exact, lower)
            });
        }
        let shown: Vec<String> = matches.into_iter().take(80).cloned().collect();
        pick.selected = pick.selected.min(shown.len().saturating_sub(1));
        let mut chosen: Option<String> = None;
        let mut close = false;
        let screen = ctx.content_rect();
        let width = 460.0f32.min(screen.width() - 40.0);
        egui::Area::new(Id::unique("compare-pick-scrim"))
            .order(Order::Foreground)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(140));
                if resp.clicked() {
                    close = true;
                }
            });
        egui::Area::new(Id::unique("compare-pick"))
            .order(crate::ui::MODAL_ORDER)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                (screen.center().y - 190.0).max(screen.top() + 30.0),
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .inner_margin(Margin::same(space::M as i8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 14],
                        blur: 36,
                        spread: 0,
                        color: Color32::from_black_alpha(150),
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 24.0);
                        ui.label(
                            RichText::new(format!("Compare “{source_name}” with…"))
                                .font(theme::ui_medium(13.0))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::S);
                        let edit = crate::ui::field(
                            ui,
                            ui.available_width(),
                            &mut pick.query,
                            crate::ui::Field::new("compare-pick-query", 12.5, theme::active())
                                .hint("Search workspace files…"),
                            theme::active(),
                        );
                        edit.request_focus();
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        let up = ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
                        let down = ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        if esc {
                            close = true;
                        }
                        if up && !shown.is_empty() {
                            pick.selected = (pick.selected + shown.len() - 1) % shown.len();
                        }
                        if down && !shown.is_empty() {
                            pick.selected = (pick.selected + 1) % shown.len();
                        }
                        if enter && !shown.is_empty() {
                            chosen = Some(shown[pick.selected].clone());
                        }
                        ui.add_space(space::XS);
                        if shown.is_empty() {
                            ui.label(
                                RichText::new("No matching files")
                                    .size(11.5)
                                    .color(theme::active().text_faint),
                            );
                        }
                        crate::ui::vscroll(ui, "compare-pick-list")
                            .max_height(260.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for (idx, rel) in shown.iter().enumerate() {
                                    let selected = idx == pick.selected;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), 24.0),
                                        Sense::click(),
                                    );
                                    if selected || resp.hovered() {
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::same(4),
                                            if selected {
                                                theme::active().accent_soft
                                            } else {
                                                theme::active().wash(10)
                                            },
                                        );
                                    }
                                    ui.painter().text(
                                        pos2(rect.left() + 8.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        rel,
                                        theme::ui_font(12.0),
                                        if selected {
                                            theme::active().text
                                        } else {
                                            theme::active().text_dim
                                        },
                                    );
                                    if resp.clicked() {
                                        chosen = Some(rel.clone());
                                    }
                                }
                            });
                    });
            });
        if let Some(rel) = chosen {
            if let Some(root) = root {
                let path = self
                    .resolve_workspace_path(&rel)
                    .unwrap_or_else(|| root.join(rel));
                self.open_compare(pick.source.clone(), path);
            }
            return;
        }
        if !close {
            self.compare_pick = Some(pick);
        }
    }

    fn goto_modal(&mut self, ctx: &egui::Context) {
        let Some(mut value) = self.goto.take() else {
            return;
        };
        let mut close = false;
        let mut submit = false;
        let screen = ctx.content_rect();
        let width = 340.0f32.min(screen.width() - 40.0);
        egui::Area::new(Id::unique("goto-scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.left_top())
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(120));
                if resp.clicked() {
                    close = true;
                }
            });
        egui::Area::new(Id::unique("goto"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                (screen.top() + screen.height() * 0.22).max(screen.top() + 40.0),
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 12],
                        blur: 32,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    })
                    .inner_margin(Margin::same(space::M as i8))
                    .show(ui, |ui| {
                        ui.set_width(width - space::M * 2.0);
                        ui.label(
                            RichText::new("Go to Line")
                                .font(crate::theme::ui_medium(12.5))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::S);
                        let edit = crate::ui::field(
                            ui,
                            ui.available_width(),
                            &mut value,
                            crate::ui::Field::new("goto-line", 13.0, theme::active())
                                .hint("Line or line:column"),
                            theme::active(),
                        );
                        if edit.gained_focus() || value.is_empty() {
                            edit.request_focus();
                        }
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if enter && (edit.has_focus() || edit.lost_focus()) {
                            submit = true;
                        }
                        if let Some(idx) = self.active {
                            let total = self.open[idx].buffer.line_count();
                            ui.add_space(space::XS);
                            ui.label(
                                RichText::new(format!("1 – {total}"))
                                    .size(10.0)
                                    .color(theme::active().text_faint),
                            );
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    });
            });
        if submit && !close {
            if let Some((line, col)) = crate::editor::parse_goto_input(&value) {
                if let Some(idx) = self.active {
                    self.goto(idx, line, col);
                }
            }
            close = true;
        }
        if !close {
            self.goto = Some(value);
        }
    }

    fn fs_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.fs_prompt.take() else {
            return;
        };
        let screen = ctx.content_rect();
        let width = 400.0f32.min(screen.width() - 40.0);
        let name = prompt
            .target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| prompt.target.display().to_string());
        let is_dir = prompt.target.is_dir();
        let mut confirm = false;
        let mut cancel = false;
        let mut closed = false;

        egui::Area::new(Id::unique("fs-prompt-scrim"))
            .order(Order::Foreground)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                if resp.clicked() {
                    cancel = true;
                }
            });

        egui::Area::new(Id::unique("fs-prompt"))
            .order(crate::ui::MODAL_ORDER)
            .fixed_pos(pos2(
                screen.center().x - width / 2.0,
                screen.center().y - 92.0,
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .inner_margin(Margin::same(space::L as i8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 44,
                        spread: 0,
                        color: Color32::from_black_alpha(190),
                    })
                    .show(ui, |ui| {
                        ui.set_width(width - 32.0);
                        let title = match prompt.kind {
                            PromptKind::Rename => "Rename",
                            PromptKind::Delete => "Move to Trash",
                        };
                        ui.label(
                            RichText::new(title)
                                .font(theme::ui_medium(13.5))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::M);
                        if prompt.kind == PromptKind::Rename {
                            let edit = crate::ui::field(
                                ui,
                                ui.available_width(),
                                &mut prompt.value,
                                crate::ui::Field::new("fs-prompt-name", 13.0, theme::active()),
                                theme::active(),
                            );
                            edit.request_focus();
                            if ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && !prompt.value.trim().is_empty()
                            {
                                confirm = true;
                            }
                        } else {
                            ui.label(
                                RichText::new(format!("Delete “{name}”?"))
                                    .size(12.5)
                                    .color(theme::active().text_dim),
                            );
                            ui.add_space(space::XS);
                            ui.label(
                                RichText::new(if is_dir {
                                    "The folder and everything inside it will be moved to the local Trash, where you can restore it."
                                } else {
                                    "This file will be moved to the local Trash, where you can restore it."
                                })
                                .size(10.5)
                                .color(theme::active().text_faint),
                            );
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel = true;
                        }
                        ui.add_space(space::L);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let label = match prompt.kind {
                                    PromptKind::Rename => "Rename",
                                    PromptKind::Delete => "Move to Trash",
                                };
                                let fill = if prompt.kind == PromptKind::Delete {
                                    theme::active().red
                                } else {
                                    theme::active().accent
                                };
                                let button =
                                    egui::Button::new(RichText::new(label).size(12.0).color(Color32::WHITE))
                                        .fill(fill)
                                        .corner_radius(CornerRadius::same(space::RADIUS_M))
                                        .min_size(vec2(76.0, 28.0));
                                if ui.add(button).clicked()
                                    && (prompt.kind == PromptKind::Delete
                                        || !prompt.value.trim().is_empty())
                                {
                                    confirm = true;
                                }
                                ui.add_space(space::XS);
                                if crate::ui::secondary_button(ui, "Cancel", theme::active()).clicked() {
                                    cancel = true;
                                }
                            });
                        });
                    });
            });

        if cancel {
            closed = true;
        }
        if confirm && !closed {
            let root = self.workspace.clone();
            if let Some(root) = root {
                match prompt.kind {
                    PromptKind::Rename => {
                        match fs_ops::rename_entry(&root, &prompt.target, &prompt.value) {
                            Ok(new_path) => {
                                for file in &mut self.open {
                                    if let Some(path) = file.buffer.path.as_mut() {
                                        if *path == prompt.target {
                                            *path = new_path.clone();
                                        } else if let Ok(rest) = path.strip_prefix(&prompt.target) {
                                            *path = new_path.join(rest);
                                        }
                                    }
                                }
                                self.tree.invalidate();
                                self.reindex_workspace();
                                let label = new_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| "item".into());
                                self.toast(format!("Renamed to {label}"), false);
                                closed = true;
                            }
                            Err(e) => {
                                self.toast(e, true);
                            }
                        }
                    }
                    PromptKind::Delete => match fs_ops::trash_entry(&root, &prompt.target) {
                        Ok(_) => {
                            self.open.retain(|file| {
                                file.buffer
                                    .path
                                    .as_deref()
                                    .map(|p| !p.starts_with(&prompt.target))
                                    .unwrap_or(true)
                            });
                            if self
                                .active
                                .map(|idx| idx >= self.open.len())
                                .unwrap_or(false)
                            {
                                self.active = self.open.len().checked_sub(1);
                            }
                            self.tree.invalidate();
                            self.reindex_workspace();
                            self.toast(format!("Moved {name} to Trash"), false);
                            closed = true;
                        }
                        Err(e) => {
                            self.toast(e, true);
                        }
                    },
                }
            }
        }
        if !closed {
            self.fs_prompt = Some(prompt);
        }
    }

    /// The user's own settings file always reflects the live session state
    /// (open files, recents, window geometry) but never the folder's
    /// overrides — those belong to the workspace file.
    fn save_user_settings(&mut self) {
        let mut user = serde_json::to_value(&self.user_settings).unwrap_or_default();
        let live = serde_json::to_value(&self.settings).unwrap_or_default();
        if let (Some(user), Some(live)) = (user.as_object_mut(), live.as_object()) {
            for (key, value) in live {
                if crate::config::workspace_key(key) {
                    continue;
                }
                user.insert(key.clone(), value.clone());
            }
        }
        self.user_settings = serde_json::from_value(user).unwrap_or_else(|_| self.settings.clone());
        self.user_settings.save();
    }

    /// Recompute the live settings from the user's file plus the folder's
    /// overrides, carrying the session state that only the live copy holds.
    fn refresh_settings(&mut self) {
        let mut next = self.workspace_settings.apply(&self.user_settings);
        let live = serde_json::to_value(&self.settings).unwrap_or_default();
        if let serde_json::Value::Object(live) = live {
            let mut merged = serde_json::to_value(&next).unwrap_or_default();
            if let Some(map) = merged.as_object_mut() {
                for (key, value) in live {
                    if !crate::config::workspace_key(&key) {
                        map.insert(key, value);
                    }
                }
                if let Ok(settings) = serde_json::from_value(merged) {
                    next = settings;
                }
            }
        }
        self.settings = next;
        crate::config::set_file_associations(&self.settings.file_associations);
    }

    /// Load the folder's overrides and apply them over the user's settings.
    fn load_workspace_settings(&mut self, folder: Option<&std::path::Path>) {
        self.workspace_settings = WorkspaceSettings::load(folder);
        self.api
            .reload(crate::api::store_path(self.workspace.as_deref()));
        self.settings_scope = settings_view::Scope::User;
        self.refresh_settings();
        crate::theme::set_accent(self.settings.accent());
        crate::theme::set_mode(self.settings.mode());
        crate::theme_import::apply_choice(self.settings.custom_theme());
        crate::config::set_file_associations(&self.settings.file_associations);
    }

    /// Settings, drawn into the editor area: a settings tab in VS Code terms.
    fn settings_surface(&mut self, ui: &mut Ui) {
        let model_label = self
            .settings
            .model
            .as_ref()
            .map(|m| m.label())
            .unwrap_or_else(|| "Auto (server default)".into());
        let has_workspace = self.workspace.is_some();
        // The Workspace tab edits the live (merged) values against the user's
        // as a baseline; the User tab edits the user's values against the
        // shipped defaults.
        let baseline = match self.settings_scope {
            settings_view::Scope::User => Settings::default(),
            settings_view::Scope::Workspace => self.user_settings.clone(),
        };
        let mut shown = match self.settings_scope {
            settings_view::Scope::User => self.user_settings.clone(),
            settings_view::Scope::Workspace => self.settings.clone(),
        };
        let before = shown.clone();
        settings_view::set_workspace_override_count(
            ui.ctx(),
            crate::workspace_settings::override_count(&self.workspace_settings),
        );
        let action = settings_view::show_tab(
            ui,
            &mut shown,
            settings_view::View {
                status: &self.agent.status,
                has_workspace,
                baseline: &baseline,
                model_label: &model_label,
                usage: self.agent.usage(),
                profile: self.agent.profile.as_ref(),
                update: &self.updater,
            },
            &mut self.settings_page,
            &mut self.settings_scope,
            theme::active(),
        );
        let changed = settings_diff(&before, &shown);
        if !changed.is_empty() {
            match self.settings_scope {
                settings_view::Scope::User => {
                    self.user_settings = settings_patch(&self.user_settings, &changed);
                    self.save_user_settings();
                }
                settings_view::Scope::Workspace => {
                    for (key, value) in &changed {
                        if crate::config::workspace_key(key) {
                            self.workspace_settings.set(key, value.clone());
                        }
                    }
                    self.workspace_settings.prune(&self.user_settings);
                    self.workspace_settings.save();
                }
            }
            self.refresh_settings();
            self.agent_cmd.send(Cmd::ConfigureOllama {
                base_url: self.settings.ollama_base_url.clone(),
            });
        }
        self.apply_settings(action, ui.ctx());
    }

    fn apply_settings(&mut self, action: settings_view::SettingsAction, ctx: &egui::Context) {
        {
            if action.edited {
                if let Some(key) = action.remove_theme.clone() {
                    crate::theme_import::remove_in(&crate::config::Settings::themes_dir(), &key);
                }
                crate::theme::set_accent(self.settings.accent());
                crate::theme::set_mode(self.settings.mode());
                crate::theme_import::apply_choice(self.settings.custom_theme());
                crate::config::set_file_associations(&self.settings.file_associations);
                self.index.clear();
                self.index_pending = false;
                self.ws_symbols_pending = false;
                self.symbol_index_root = None;
                if self.workspace.is_some() {
                    self.tree.invalidate();
                    self.ensure_index();
                    self.ensure_workspace_symbols();
                }
                if self.settings.font_family_key() != self.applied_font_family {
                    crate::theme::install_fonts_for(ctx, self.settings.font_family_key());
                    self.applied_font_family = self.settings.font_family_key().to_string();
                }
                crate::theme::apply_style(ctx, self.settings.mono_size, self.settings.ui_scale);
                self.applied_font = self.settings.mono_size;
                self.applied_scale = self.settings.ui_scale;
                self.save_user_settings();
                self.agent_cmd.send(Cmd::ConfigureOllama {
                    base_url: self.settings.ollama_base_url.clone(),
                });
                self.saved_toast_at = Some(Instant::now());
            }
            if action.restart {
                self.agent_cmd.send(Cmd::Restart);
                self.agent.status = crate::agent::AgentStatus::Starting;
                self.toast("Restarting the Kilo Code kernel…", false);
            }
            if action.refresh {
                self.agent_cmd.send(Cmd::Refresh);
                self.toast("Refreshing the model catalog…", false);
            }
            if action.check_updates {
                self.updater.check();
            }
            if action.install_update {
                self.updater.start();
            }
            if action.open_releases {
                let url = self
                    .updater
                    .release
                    .as_ref()
                    .map(|r| r.page.clone())
                    .unwrap_or_else(|| crate::update::releases_page(crate::update::REPO));
                self.open_external_link(&url);
            }
            if action.open_tasks_json {
                self.open_tasks_json();
            }
            if action.open_settings_json {
                self.open_settings_json();
            }
            if action.open_workspace_settings_json {
                self.open_workspace_settings_json();
            }
            if action.import_theme {
                self.import_theme_dialog(ctx);
            }
            if action.install_shell || action.uninstall_shell {
                let (result, done) = if action.install_shell {
                    (
                        crate::shell_integration::install(),
                        "Shell integration installed",
                    )
                } else {
                    (
                        crate::shell_integration::uninstall(),
                        "Shell integration removed",
                    )
                };
                match result {
                    Ok(()) => self.toast(done, false),
                    Err(e) => self.toast(format!("Shell integration: {e}"), true),
                }
            }
            if action.sign_in || action.sign_in_again {
                self.agent.signin.begin();
                self.agent_ui.stick_bottom = true;
                self.agent.signout_error = None;
                self.agent.signout_pending = false;
                self.agent_cmd.send(Cmd::SignIn);
                self.settings_tab.close();
                self.agent_open = true;
            }
            if action.sign_out {
                self.agent.signout_error = None;
                self.agent.signout_pending = true;
                self.agent_cmd.send(Cmd::SignOut);
                self.agent_open = true;
            }
            if action.restart {
                self.agent.signout_error = None;
                self.agent.signout_pending = false;
            }
            if action.test_sound {
                let kind = crate::notify::Kind::Complete;
                crate::notify::play_kind(
                    kind,
                    self.settings.sound_complete.as_deref(),
                    self.sound_volume(),
                );
            }
            if action.add_model {
                self.open_add_model(false);
                self.settings_tab.close();
            }
            if action.add_provider {
                self.open_add_model(true);
                self.settings_tab.close();
            }
            if action.close {
                self.settings_tab.close();
            }
        }
    }

    fn modals(&mut self, ctx: &egui::Context) {
        if let Some(idx) = self.close_confirm {
            let name = self
                .open
                .get(idx)
                .and_then(|f| f.buffer.path.as_ref())
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into());
            let mut decided: Option<u8> = None;
            let screen = ctx.content_rect();
            egui::Area::new(Id::unique("close-scrim"))
                .order(Order::Foreground)
                .fixed_pos(pos2(0.0, 0.0))
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                    ui.painter()
                        .rect_filled(rect, 0.0, Color32::from_black_alpha(130));
                });
            egui::Area::new(Id::unique("close-modal"))
                .order(crate::ui::MODAL_ORDER)
                .fixed_pos(screen.center() - vec2(210.0, 80.0))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(theme::active().surface)
                        .stroke(Stroke::new(1.0, theme::active().border_strong))
                        .corner_radius(CornerRadius::same(space::RADIUS_L))
                        .inner_margin(Margin::same(space::XL as i8))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 18],
                            blur: 48,
                            spread: 0,
                            color: Color32::from_black_alpha(200),
                        })
                        .show(ui, |ui| {
                            ui.set_width(420.0);
                            ui.label(
                                RichText::new(format!("Save changes to {name}?"))
                                    .font(theme::ui_medium(14.0))
                                    .color(theme::active().text),
                            );
                            ui.add_space(space::XS);
                            ui.label(
                                RichText::new("Your edits will be lost if you discard them.")
                                    .size(12.0)
                                    .color(theme::active().text_dim),
                            );
                            ui.add_space(space::XL);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = space::M;
                                if crate::ui::primary_button(ui, "Save", None, theme::active())
                                    .clicked()
                                {
                                    decided = Some(1);
                                }
                                if crate::ui::ghost_button(ui, "Discard", theme::active()).clicked()
                                {
                                    decided = Some(2);
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if crate::ui::ghost_button(ui, "Cancel", theme::active())
                                        .clicked()
                                    {
                                        decided = Some(0);
                                    }
                                });
                            });
                        });
                });
            match decided {
                Some(1) => {
                    self.save_tab(idx);
                    self.close_tab(idx);
                    self.close_confirm = None;
                }
                Some(2) => {
                    self.close_tab(idx);
                    self.close_confirm = None;
                }
                Some(0) => self.close_confirm = None,
                _ => {}
            }
        }
    }

    fn large_file_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.large_file_confirm.take() else {
            return;
        };
        let name = pending
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let prompt = crate::fs_ops::large_file_prompt(pending.bytes);
        let mut decided: Option<bool> = None;
        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("large-file-scrim"))
            .order(Order::Foreground)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(130));
            });
        egui::Area::new(Id::unique("large-file-modal"))
            .order(crate::ui::MODAL_ORDER)
            .fixed_pos(screen.center() - vec2(230.0, 80.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::active().surface)
                    .stroke(Stroke::new(1.0, theme::active().border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .inner_margin(Margin::same(space::XL as i8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 18],
                        blur: 48,
                        spread: 0,
                        color: Color32::from_black_alpha(200),
                    })
                    .show(ui, |ui| {
                        ui.set_width(460.0);
                        ui.label(
                            RichText::new(format!("Open {name}?"))
                                .font(theme::ui_medium(14.0))
                                .color(theme::active().text),
                        );
                        ui.add_space(space::XS);
                        ui.label(
                            RichText::new(prompt)
                                .size(12.5)
                                .color(theme::active().text_dim),
                        );
                        ui.add_space(space::S);
                        ui.label(
                            RichText::new(
                                "Opening it may be slow while it loads. Files over 500 KB open without syntax highlighting or language-server features.",
                            )
                            .size(11.5)
                            .color(theme::active().text_faint),
                        );
                        ui.add_space(space::XL);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = space::M;
                            if crate::ui::primary_button(ui, "Open anyway", None, theme::active())
                                .clicked()
                            {
                                decided = Some(true);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if crate::ui::ghost_button(ui, "Cancel", theme::active()).clicked() {
                                    decided = Some(false);
                                }
                            });
                        });
                    });
            });
        match decided {
            Some(true) => self.open_large_file(pending),
            Some(false) => {}
            None => self.large_file_confirm = Some(pending),
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let layer = show_toast_layer(ctx, &mut self.toasts, esc);
        if let Some(url) = layer.open_url {
            let _ = crate::update::open_url(&url);
        }
    }

    /// Panel splitters are driven here instead of by egui's built-in resize
    /// handles so the editor's full-area drag sense can never swallow them and
    /// the width never snaps back after release.
    fn handle_panel_drag(&mut self, ctx: &egui::Context) {
        let was_dragging = self.drag_edge.is_some();
        let (pressed, down) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_down()));
        let pos = ctx.input(|i| i.pointer.interact_pos());
        let Some(p) = pos else {
            if !down {
                self.drag_edge = None;
            }
            return;
        };
        let band = 5.0;
        if pressed {
            self.drag_edge = None;
            if self.agent_open
                && self.last_agent_rect != egui::Rect::NOTHING
                && (p.x - self.last_agent_rect.left()).abs() <= band
            {
                self.drag_edge = Some(DragEdge::Agent);
            } else if self.sidebar_open
                && self.last_sidebar_rect != egui::Rect::NOTHING
                && (p.x - self.last_sidebar_rect.right()).abs() <= band
            {
                self.drag_edge = Some(DragEdge::Sidebar);
            }
        }
        if !down {
            self.drag_edge = None;
        }
        if let Some(edge) = self.drag_edge {
            match edge {
                DragEdge::Agent => {
                    if self.last_agent_rect != egui::Rect::NOTHING {
                        self.agent_width =
                            design::clamp_agent_width(self.last_agent_rect.right() - p.x);
                    }
                    ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                DragEdge::Sidebar => {
                    if self.last_sidebar_rect != egui::Rect::NOTHING {
                        self.sidebar_width =
                            design::clamp_sidebar_width(p.x - self.last_sidebar_rect.left());
                    }
                    ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                DragEdge::Terminal => {
                    if self.last_terminal_rect != egui::Rect::NOTHING {
                        if self
                            .settings
                            .terminal_position
                            .eq_ignore_ascii_case("right")
                        {
                            self.terminal.width =
                                (self.last_terminal_rect.right() - p.x).clamp(260.0, 720.0);
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        } else {
                            self.terminal.height =
                                (self.last_terminal_rect.bottom() - p.y).clamp(150.0, 420.0);
                            self.settings.terminal_height = self.terminal.height;
                            ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
                        }
                    }
                }
            }
        }
        if was_dragging && self.drag_edge.is_none() {
            self.save_user_settings();
        }
    }

    fn ensure_title(&mut self, ctx: &egui::Context) {
        let name = self.workspace_name();
        let title = if name.eq_ignore_ascii_case("OxiCode") || name.is_empty() {
            "OxiCode".to_string()
        } else {
            format!("{name} — OxiCode")
        };
        if title != self.title {
            self.title = title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
    }
}

impl eframe::App for OxiApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.window_focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        self.sync_notifications();
        if !self.fitted_window {
            if self.settings.maximized {
                self.fitted_window = true;
            } else if let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) {
                let max_h = (monitor.y - 80.0).max(620.0);
                let current = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
                if let Some(current) = current {
                    let mut size = current;
                    size.x = size.x.min(monitor.x * 0.94).max(880.0);
                    size.y = size.y.min(max_h).max(540.0);
                    if (size - current).length() > 1.0 {
                        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
                    }
                    // Keep the whole window on screen even when a saved size or
                    // a small display would push the right edge (and the agent
                    // send button) past the desktop.
                    let pos = pos2(
                        ((monitor.x - size.x) * 0.5).max(0.0),
                        ((monitor.y - 40.0 - size.y) * 0.5).max(0.0),
                    );
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
                }
                self.fitted_window = true;
            }
        }
        if !self.settings.maximized {
            if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
                if rect.width() > 400.0 && rect.height() > 300.0 {
                    self.settings.window = Some((rect.width(), rect.height()));
                }
            }
        }
        self.poll_jobs();
        self.poll_ai_edit(&ctx);
        self.poll_disk();
        self.poll_recovery();
        self.apply_recovery();
        if self.settings.auto_check_updates
            && !self.update_checked
            && self.started.elapsed().as_millis() > 1200
        {
            self.update_checked = true;
            self.updater.check();
        }
        if self.diag_running || self.diag_pending {
            self.poll_diagnostics();
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.lint_running {
            self.poll_lint();
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        self.poll_lsp(&ctx);
        self.poll_debug(&ctx);
        self.terminal.poll_tasks();
        if self.terminal.has_running_task() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.tests_open && self.workspace.is_some() && self.test_tree_root != self.workspace {
            self.refresh_test_tree();
        }
        if self.test_run.is_some() {
            self.poll_tests();
            if self.test_run.as_ref().is_some_and(|run| !run.is_done()) {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if self.test_watch && self.test_last_target.is_some() {
            let running = self.test_run.as_ref().is_some_and(|run| !run.is_done());
            let active = running || !self.test_settled;
            if self.test_watch_ctl.poll(Instant::now(), active) {
                if let Some(target) = self.test_last_target.clone() {
                    if let (Some(path), Some(line)) = (&target.file, target.line) {
                        crate::test_runner::set_mark(
                            path,
                            line,
                            crate::test_runner::MarkState::Running,
                        );
                    }
                    self.launch_test(&ctx, target.spec, target.label, target.file, target.line);
                }
            } else if !active {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
        if self.api_open && self.api.sync_from_disk() {
            ctx.request_repaint();
        }
        if self.api.poll() || self.api.running {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        let phase_before = self.updater.phase.clone();
        if self.updater.poll() {
            ctx.request_repaint();
            if self.updater.take_handoff() {
                // The swap helper is waiting for this process to exit before it
                // replaces the build and starts it again.
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            match (&phase_before, &self.updater.phase) {
                (crate::update::Phase::Checking, crate::update::Phase::Available) => {
                    let version = self
                        .updater
                        .release
                        .as_ref()
                        .map(|r| r.version.clone())
                        .unwrap_or_default();
                    self.toast(format!("OxiCode {version} is ready to install"), false);
                }
                (crate::update::Phase::Downloading, crate::update::Phase::Ready) => {
                    self.toast("Update downloaded — restart to install", false);
                }
                (crate::update::Phase::Downloading, crate::update::Phase::Failed) => {
                    let note = self.updater.note.clone();
                    self.toast(format!("Update failed: {note}"), true);
                }
                _ => {}
            }
        }
        if let Some(at) = self.saved_toast_at {
            if at.elapsed() > Duration::from_millis(900) {
                self.saved_toast_at = None;
                self.toast("Settings saved", false);
            }
        }
        let git_visible = self.sidebar_open && matches!(self.sidebar_view, SidebarView::Git);
        let git_stale = self
            .git
            .last_refresh
            .is_none_or(|t| t.elapsed() > Duration::from_secs(if git_visible { 4 } else { 12 }));
        if self.workspace.is_some() && (git_visible || git_stale) && git_stale {
            self.refresh_git();
        }
        self.poll_agent();
        if self.agent.signin.phase == crate::agent::types::SignInPhase::Succeeded {
            match self.agent.signin.succeeded_at {
                Some(at) if at.elapsed() >= Duration::from_secs(3) => {
                    self.agent.signin = crate::agent::types::SignInState::default();
                }
                Some(at) => {
                    ctx.request_repaint_after(Duration::from_secs(3).saturating_sub(at.elapsed()));
                }
                None => {}
            }
        }
        if self.attention {
            self.attention = false;
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        if self.settings.font_family_key() != self.applied_font_family {
            theme::install_fonts_for(&ctx, self.settings.font_family_key());
            self.applied_font_family = self.settings.font_family_key().to_string();
            theme::apply_style(&ctx, self.settings.mono_size, self.settings.ui_scale);
        }
        if (self.settings.mono_size - self.applied_font).abs() > f32::EPSILON
            || (self.settings.ui_scale - self.applied_scale).abs() > f32::EPSILON
        {
            theme::apply_style(&ctx, self.settings.mono_size, self.settings.ui_scale);
            self.applied_font = self.settings.mono_size;
            self.applied_scale = self.settings.ui_scale;
        }
        self.track_mru();
        // Settings lives in the editor area like a VS Code settings tab, so
        // the ordinary shortcuts (panels, tabs, save) stay live while it is up.
        if !self.palette.open
            && !self.references.open
            && self.fs_prompt.is_none()
            && self.move_confirm.is_none()
            && self.compare_pick.is_none()
        {
            self.handle_shortcuts(&ctx);
        }
        if let Some(on) = self.want_fullscreen.take() {
            self.fullscreen = on;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
        self.autosave_tick();
        self.persist_folds();
        self.remember_split();
        self.remember_carets();
        self.handle_drops(&ctx);
        self.handle_panel_drag(&ctx);
        self.ensure_title(&ctx);

        if self.zen {
            self.sidebar_open = false;
            self.agent_open = false;
        }
        if !self.zen {
            egui::Panel::top("titlebar")
                .exact_size(space::TITLEBAR)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                )
                .show(ui, |ui| self.titlebar(ui));
        }

        if !self.zen {
            egui::Panel::bottom("statusbar")
                .exact_size(space::STATUSBAR)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                )
                .show(ui, |ui| {
                    ui.painter().line_segment(
                        [ui.max_rect().left_top(), ui.max_rect().right_top()],
                        Stroke::new(1.0, theme::active().border_soft),
                    );
                    self.statusbar(ui);
                });
        }

        if self.terminal.visible && !self.zen {
            self.show_terminal_panel(ui);
        }

        if self.problems_open && !self.zen {
            let height = 190.0;
            let panel = egui::Panel::bottom("problems-shell")
                .resizable(false)
                .default_size(height)
                .min_size(height)
                .max_size(height)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                );
            let workspace = self.workspace.clone();
            let merged = self.merged_problems();
            let mut fix_problem: Option<crate::diagnostics::Diagnostic> = None;
            panel.show(ui, |ui| {
                let outcome = crate::ui::problems_view::show(
                    ui,
                    &merged,
                    self.diag_running || self.lint_running,
                    workspace.as_deref(),
                    theme::active(),
                );
                if outcome.close {
                    self.problems_open = false;
                }
                if outcome.rerun {
                    self.diag_pending = true;
                }
                if let Some((path, line, col)) = outcome.jump {
                    self.open_file(path, Some(line), Some(col));
                }
                if let Some(i) = outcome.fix {
                    fix_problem = merged.get(i).cloned();
                }
            });
            if let Some(problem) = fix_problem {
                self.fix_problem(&problem);
            }
        }

        if self.tests_open && !self.zen {
            let height = 240.0;
            let panel = egui::Panel::bottom("tests-shell")
                .resizable(false)
                .default_size(height)
                .min_size(height)
                .max_size(height)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                );
            let snap = self.test_run.as_ref().map(|run| run.snapshot());
            let empty = crate::test_runner::RunSnapshot::default();
            let label = self
                .test_run
                .as_ref()
                .map(|run| run.label.clone())
                .unwrap_or_default();
            let command = self
                .test_run
                .as_ref()
                .map(|run| run.command.clone())
                .unwrap_or_default();
            let mut outcome = None;
            panel.show(ui, |ui| {
                let settled = snap.as_ref().unwrap_or(&empty);
                let view = crate::ui::tests_view::TestsView {
                    label: &label,
                    command: &command,
                    running: self.test_run.is_some() && !settled.done,
                    stopped: settled.stopped,
                    success: settled.success,
                    exit_code: settled.exit_code,
                    summary: settled.summary,
                    output: &settled.output,
                };
                outcome = Some(match &self.test_tree {
                    Some(tree) => {
                        let mut explorer = crate::ui::tests_view::ExplorerState {
                            tree,
                            filter: &mut self.test_filter,
                            collapsed: &mut self.test_collapsed,
                            watch: self.test_watch,
                            watch_waiting: self.test_watch_ctl.waiting(),
                        };
                        crate::ui::tests_view::show_explorer(
                            ui,
                            &view,
                            &mut explorer,
                            theme::active(),
                        )
                    }
                    None => crate::ui::tests_view::show(ui, &view, theme::active()),
                });
            });
            if let Some(outcome) = outcome {
                if outcome.close {
                    self.tests_open = false;
                }
                if outcome.stop {
                    self.stop_tests();
                }
                if outcome.clear {
                    self.test_run = None;
                    self.test_settled = true;
                    self.test_watch = false;
                    self.test_watch_ctl.clear();
                }
                if outcome.toggle_watch {
                    self.test_watch = !self.test_watch;
                    self.test_watch_ctl.clear();
                }
                if outcome.refresh {
                    self.refresh_test_tree();
                }
                if let Some((path, line)) = outcome.jump {
                    self.open_file(path, Some(line + 1), Some(1));
                }
                if let Some(target) = outcome.open_link {
                    let mut bases = Vec::new();
                    if let Some(ws) = self.workspace.clone() {
                        bases.push(ws);
                    }
                    bases.push(self.workspace_cwd());
                    self.open_link_target(&target, &bases);
                }
                if let Some(req) = outcome.run {
                    self.start_test_request(&ctx, req);
                }
            }
        }

        if self.debug_open && !self.zen {
            let height = 300.0f32.min((ui.available_height() - 180.0).max(200.0));
            let panel = egui::Panel::bottom("debug-shell")
                .resizable(false)
                .default_size(height)
                .min_size(height)
                .max_size(height)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                );
            let mut outcome: Option<crate::ui::debug_view::DebugOutput> = None;
            panel.show(ui, |ui| {
                ui.painter().line_segment(
                    [ui.max_rect().left_top(), ui.max_rect().right_top()],
                    Stroke::new(1.0, theme::active().border_soft),
                );
                let view = crate::ui::debug_view::DebugView {
                    status: self.debug.status(),
                    stopped_reason: self.debug.stopped_reason.as_deref(),
                    engine: self.debug.engine(),
                    breakpoints: self.debug.breakpoints.all(),
                    threads: &self.debug.threads,
                    frames: &self.debug.frames,
                    scopes: &self.debug.scopes,
                    variables: &self.debug.variables,
                    watch: &self.debug.watch_results,
                    console: &self.debug.console,
                    message: self.debug.message.as_deref(),
                    selected_frame: self.debug.selected_frame,
                };
                outcome = Some(crate::ui::debug_view::show(
                    ui,
                    &view,
                    &mut self.debug_ui,
                    theme::active(),
                ));
            });
            if let Some(out) = outcome {
                self.apply_debug_output(out);
            }
        }

        if self.sidebar_open {
            let panel = egui::Panel::left("sidebar")
                .resizable(false)
                .default_size(self.sidebar_width)
                .min_size(self.sidebar_width)
                .max_size(self.sidebar_width)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                );
            let resp = panel.show(ui, |ui| {
                ui.painter().line_segment(
                    [ui.max_rect().right_top(), ui.max_rect().right_bottom()],
                    Stroke::new(1.0, theme::active().border_soft),
                );
                self.sidebar(ui);
            });
            self.last_sidebar_rect = resp.response.rect;
        }

        if self.agent_open {
            // Split chat needs room for two transcripts and the sidebar; widen
            // the panel for the split view without changing the saved width.
            let panel_w = if self.agent_ui.split {
                let avail = ui.available_width();
                let want = (avail * 0.72).clamp(self.agent_width, 880.0);
                want.min((avail - 220.0).max(self.agent_width))
            } else {
                self.agent_width
            };
            let panel = egui::Panel::right("agent")
                .resizable(false)
                .default_size(panel_w)
                .min_size(panel_w)
                .max_size(panel_w)
                .frame(
                    Frame::new()
                        .fill(theme::active().panel)
                        .inner_margin(Margin::ZERO),
                );
            let resp = panel.show(ui, |ui| {
                let rect = ui.max_rect();
                ui.painter().line_segment(
                    [rect.left_top(), rect.left_bottom()],
                    Stroke::new(1.0, theme::active().border_soft),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                self.agent_section(&mut child);
            });
            self.last_agent_rect = resp.response.rect;
        }

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::active().bg)
                    .inner_margin(Margin::ZERO),
            )
            .show(ui, |ui| self.editor_area(ui));

        // Drop indicator for a tab dragged onto a split edge.
        if let Some(side) = self.split_drop {
            let r = self.editor_rect;
            if r.width() > 20.0 && r.height() > 20.0 {
                let w = (r.width() * 0.42).clamp(120.0, 320.0);
                let rect = match side {
                    palette::SplitSide::Left => {
                        egui::Rect::from_min_max(r.min, pos2(r.left() + w, r.bottom()))
                    }
                    palette::SplitSide::Right => {
                        egui::Rect::from_min_max(pos2(r.right() - w, r.top()), r.max)
                    }
                };
                let painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::unique("tab-split-drop"),
                ));
                painter.rect_filled(rect, 0.0, theme::active().accent.gamma_multiply(0.22));
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(1.5, theme::active().accent),
                    egui::StrokeKind::Inside,
                );
                let label = match side {
                    palette::SplitSide::Left => "Split left",
                    palette::SplitSide::Right => "Split right",
                };
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    theme::ui_medium(12.0),
                    theme::active().accent_text,
                );
            }
        }

        // Splitter strips sit above the editor so a drag on the boundary resizes
        // the panel instead of selecting text.
        let mut strips: Vec<(&str, egui::Rect, DragEdge, egui::CursorIcon)> = Vec::new();
        if self.agent_open && self.last_agent_rect != egui::Rect::NOTHING {
            let r = self.last_agent_rect;
            strips.push((
                "split-agent",
                egui::Rect::from_min_max(
                    pos2(r.left() - 4.0, r.top()),
                    pos2(r.left() + 4.0, r.bottom()),
                ),
                DragEdge::Agent,
                egui::CursorIcon::ResizeHorizontal,
            ));
        }
        if self.sidebar_open && self.last_sidebar_rect != egui::Rect::NOTHING {
            let r = self.last_sidebar_rect;
            strips.push((
                "split-sidebar",
                egui::Rect::from_min_max(
                    pos2(r.right() - 4.0, r.top()),
                    pos2(r.right() + 4.0, r.bottom()),
                ),
                DragEdge::Sidebar,
                egui::CursorIcon::ResizeHorizontal,
            ));
        }
        if self.terminal.visible && self.last_terminal_rect != egui::Rect::NOTHING {
            let r = self.last_terminal_rect;
            if self
                .settings
                .terminal_position
                .eq_ignore_ascii_case("right")
            {
                strips.push((
                    "split-terminal",
                    egui::Rect::from_min_max(
                        pos2(r.left() - 4.0, r.top()),
                        pos2(r.left() + 4.0, r.bottom()),
                    ),
                    DragEdge::Terminal,
                    egui::CursorIcon::ResizeHorizontal,
                ));
            } else {
                strips.push((
                    "split-terminal",
                    egui::Rect::from_min_max(
                        pos2(r.left(), r.top() - 4.0),
                        pos2(r.right(), r.top() + 4.0),
                    ),
                    DragEdge::Terminal,
                    egui::CursorIcon::ResizeVertical,
                ));
            }
        }
        for (id, rect, edge, icon) in strips {
            let resp = ui.interact(rect, ui.scope_id().with(id), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(icon);
            }
            if resp.drag_started() {
                self.drag_edge = Some(edge);
            }
        }

        self.handle_palette(&ctx);
        self.handle_references(&ctx);
        palette::show_switcher(&ctx, &self.switcher, theme::active());
        self.compare_pick_modal(&ctx);
        self.move_confirm_modal(&ctx);
        crate::ui::diff_view::show(&ctx, &mut self.compare, theme::active());
        if let Some(task) =
            crate::ui::task_palette::show(&ctx, &mut self.task_palette, theme::active())
        {
            self.run_task(task);
        }
        if let Some(snippet) =
            crate::snippets::show_palette(&ctx, &mut self.snippet_palette, theme::active())
        {
            if let Some(idx) = self.active {
                let file = &mut self.open[idx];
                file.view.insert_snippet(&mut file.buffer, &snippet);
            }
        }
        self.modals(&ctx);
        self.large_file_modal(&ctx);
        if (self.pending_discard.is_some() || self.diff_view.is_some())
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.pending_discard = None;
            self.diff_view = None;
        }
        self.add_model_modal(&ctx);
        self.goto_modal(&ctx);
        self.rename_modal(&ctx);
        self.lsp_rename_modal(&ctx);
        self.lsp_popups(&ctx);
        self.ai_edit_popup(&ctx);
        self.discard_modal(&ctx);
        self.diff_modal(&ctx);
        self.pr_modal(&ctx);
        self.fs_prompt(&ctx);
        self.trash_modal(&ctx);
        self.history_modal(&ctx);
        self.toasts(&ctx);
        if self.zen {
            self.zen_chrome(&ctx);
        }
        self.window_frame_edges(&ctx);

        self.settings.sidebar_open = self.sidebar_open;
        self.settings.agent_open = self.agent_open;
        self.settings.sidebar_width = self.sidebar_width;
        self.settings.agent_width = self.agent_width;

        if self.updater.running() {
            // Keep the update bar moving even when nothing else happens.
            ctx.request_repaint_after(Duration::from_millis(80));
        } else if self.agent.is_busy()
            || matches!(self.agent.status, crate::agent::AgentStatus::Starting)
            || !self.toasts.is_empty()
            || self.git.busy()
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else {
            ctx.request_repaint_after(Duration::from_millis(1500));
        }
        let _ = self.started;
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.lsp.shutdown();
        self.debug.shutdown();
        self.terminal.close();
        crate::recovery::clear();
        self.save_session_snapshot();
        self.save_user_settings();
        self.agent_cmd.send(Cmd::Shutdown);
        // Leave nothing of ours running: give the worker a moment to close the
        // kernel, then kill the servers we started by pid. The window closes
        // within about a second either way, which is also what the updater
        // waits on before it can replace a locked executable.
        let deadline = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < deadline && crate::agent::kilo::recorded_running() {
            std::thread::sleep(Duration::from_millis(60));
        }
        crate::agent::kilo::kill_recorded_servers();
        crate::agent::kilo::spawn_exit_sweep(self.workspace.clone());
    }
}

const MAX_TOOL_OUTPUT: usize = 32 * 1024;
const MAX_TOOL_INPUT: usize = 16 * 1024;

/// The key a folder is remembered under: its full path, forward-slashed so a
/// path written on either separator finds the same entry.
fn folder_key(root: &std::path::Path) -> String {
    root.display().to_string().replace('\\', "/")
}

fn fmt_tokens(n: f64) -> String {
    if n >= 1_000_000.0 {
        format!("{:.2}M", n / 1_000_000.0)
    } else if n >= 1_000.0 {
        format!("{:.1}k", n / 1_000.0)
    } else {
        format!("{}", n as u64)
    }
}

/// Best-effort context window for the picker's models; the kernel does not
/// report limits, so this maps the common families.
fn context_window_for(model: &Option<crate::config::ModelChoice>) -> u64 {
    let id = model
        .as_ref()
        .map(|m| m.model_id.to_lowercase())
        .unwrap_or_default();
    if id.contains("gemini") || id.contains("gpt-4.1") || id.contains("gpt-5") {
        1_048_576
    } else if id.contains("claude") {
        204_800
    } else if id.contains("kimi") || id.contains("qwen") {
        262_144
    } else {
        131_072
    }
}

fn row(ui: &mut egui::Ui, key: &str, value: &str) {
    let t = theme::active();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 15.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.text(
        egui::pos2(rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        key,
        theme::ui_font(10.5),
        t.text_faint,
    );
    painter.text(
        egui::pos2(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        crate::design::ellipsize(value, 118.0, 6.2),
        theme::ui_font(10.5),
        t.text_dim,
    );
}

fn truncate_text(text: &mut String, max: usize) {
    if text.len() <= max {
        return;
    }
    let mut cut = max;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    text.push_str(
        "

… output truncated to keep memory low",
    );
}

fn trim_json_strings(value: &mut serde_json::Value, max: usize) {
    match value {
        serde_json::Value::String(text) => truncate_text(text, max),
        serde_json::Value::Array(items) => {
            for item in items {
                trim_json_strings(item, max);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values_mut() {
                trim_json_strings(item, max);
            }
        }
        _ => {}
    }
}

fn trim_messages(messages: &mut [crate::agent::types::Message]) {
    for message in messages {
        for part in &mut message.parts {
            if let Some(state) = part.state.as_mut() {
                if let Some(output) = state.output.as_mut() {
                    truncate_text(output, MAX_TOOL_OUTPUT);
                }
                if let Some(error) = state.error.as_mut() {
                    truncate_text(error, 8 * 1024);
                }
                trim_json_strings(&mut state.input, MAX_TOOL_INPUT);
            }
        }
    }
}

impl Drop for OxiApp {
    fn drop(&mut self) {
        self.agent_cmd.send(Cmd::Shutdown);
    }
}

/// One of the three window buttons on the right of the chrome row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WinButton {
    Minimize,
    Maximize(bool),
    Close,
}

/// Draws a window button flush with the row's right edge and returns whether it
/// was clicked. Close turns red under the pointer, as it does on Windows.
fn window_button(
    ui: &mut Ui,
    row: egui::Rect,
    right: &mut f32,
    kind: WinButton,
    theme: &crate::theme::Theme,
) -> bool {
    const W: f32 = 46.0;
    let rect = egui::Rect::from_min_size(pos2(*right - W, row.top()), vec2(W, row.height()));
    *right -= W;
    let id = match kind {
        WinButton::Minimize => "win-minimize",
        WinButton::Maximize(_) => "win-maximize",
        WinButton::Close => "win-close",
    };
    let resp = ui.interact(rect, Id::unique(id), Sense::click());
    if resp.hovered() {
        let fill = match kind {
            WinButton::Close => theme.red,
            _ => theme.wash(18),
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, fill);
    }
    let color = if resp.hovered() && kind == WinButton::Close {
        Color32::WHITE
    } else if resp.hovered() {
        theme.text
    } else {
        theme.text_dim
    };
    let c = rect.center();
    let painter = ui.painter();
    let stroke = Stroke::new(1.0, color);
    match kind {
        WinButton::Minimize => {
            painter.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], stroke);
        }
        WinButton::Maximize(true) => {
            painter.rect_stroke(
                egui::Rect::from_min_size(pos2(c.x - 4.0, c.y - 5.0), vec2(9.0, 9.0)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                egui::Rect::from_min_size(pos2(c.x - 5.0, c.y - 4.0), vec2(9.0, 9.0)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        WinButton::Maximize(false) => {
            painter.rect_stroke(
                egui::Rect::from_center_size(c, vec2(9.0, 9.0)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        WinButton::Close => {
            painter.line_segment(
                [pos2(c.x - 5.0, c.y - 5.0), pos2(c.x + 5.0, c.y + 5.0)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x + 5.0, c.y - 5.0), pos2(c.x - 5.0, c.y + 5.0)],
                stroke,
            );
        }
    }
    resp.clicked()
}

fn chrome_icon(ui: &mut Ui, rect: egui::Rect, icon: Icon, tip: &str) -> egui::Response {
    let resp = ui.interact(rect, Id::unique(("chrome", tip)), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(space::RADIUS_S),
            Color32::from_white_alpha(9),
        );
    }
    icons::paint(
        ui.painter(),
        rect.shrink(8.0),
        icon,
        if resp.hovered() {
            theme::active().text
        } else {
            theme::active().text_dim
        },
        1.4,
    );
    resp.on_hover_text(
        RichText::new(tip)
            .size(11.0)
            .color(theme::active().text_dim),
    )
}

#[cfg(test)]
mod tests {
    use super::{close_decision, tab_close_control, CloseDecision, NavHistory};
    use crate::editor::{Buffer, Pos};
    use std::path::PathBuf;

    fn hist(paths: &[&str]) -> NavHistory {
        let mut h = NavHistory::default();
        for p in paths {
            h.record(PathBuf::from(p));
        }
        h
    }

    #[test]
    fn history_walks_back_and_forward() {
        let mut h = hist(&["a.rs", "b.rs", "c.rs"]);
        assert!(h.can(false));
        assert!(!h.can(true));
        assert_eq!(h.step(false), Some(PathBuf::from("b.rs")));
        assert_eq!(h.step(false), Some(PathBuf::from("a.rs")));
        assert!(!h.can(false));
        assert_eq!(h.step(false), None);
        assert_eq!(h.step(true), Some(PathBuf::from("b.rs")));
    }

    #[test]
    fn history_drops_the_future_when_a_new_file_opens() {
        let mut h = hist(&["a.rs", "b.rs", "c.rs"]);
        h.step(false);
        h.record(PathBuf::from("d.rs"));
        assert!(!h.can(true));
        assert_eq!(h.step(false), Some(PathBuf::from("b.rs")));
        assert_eq!(h.step(true), Some(PathBuf::from("d.rs")));
    }

    #[test]
    fn history_ignores_a_repeat_of_the_current_file() {
        let h = hist(&["a.rs", "a.rs"]);
        assert_eq!(h.entries.len(), 1);
        assert!(!h.can(false));
    }

    #[test]
    fn history_is_bounded() {
        let mut h = NavHistory::default();
        for i in 0..200 {
            h.record(PathBuf::from(format!("f{i}.rs")));
        }
        assert_eq!(h.entries.len(), NavHistory::LIMIT);
        assert_eq!(h.entries.last(), Some(&PathBuf::from("f199.rs")));
        assert!(!h.can(true));
    }

    #[test]
    fn app_name_is_stable() {
        assert_eq!(crate::APP_NAME, "OxiCode");
    }

    #[test]
    fn rustfmt_tidies_a_messy_file() {
        let dir = std::env::temp_dir().join("oxicode-fmt-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("messy.rs");
        std::fs::write(&path, "fn main(){let x=1;println!(\"{x}\");}").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let formatted = super::format_source(&path, &text).expect("rustfmt runs");
        assert!(formatted.contains("fn main() {"));
        assert!(formatted.contains("    let x = 1;"));
    }

    #[test]
    fn unknown_languages_report_no_formatter() {
        let path = std::path::Path::new("notes.txt");
        assert!(super::format_source(path, "hello").is_err());
    }

    #[test]
    fn close_skips_confirm_after_undoing_back_to_saved() {
        let mut b = Buffer::from_text(Some(PathBuf::from("t.rs")), "let x = 1;");
        assert_eq!(close_decision(&b), CloseDecision::CloseNow);
        b.set_cursor(Pos::new(0, 9), false);
        b.insert_text_at(" // edit", 1.0);
        assert_eq!(close_decision(&b), CloseDecision::Confirm);
        assert!(b.undo());
        assert_eq!(
            close_decision(&b),
            CloseDecision::CloseNow,
            "an undone edit leaves nothing to prompt about"
        );
        assert!(b.redo());
        assert_eq!(close_decision(&b), CloseDecision::Confirm);
    }

    fn headless() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        ctx
    }

    fn drive(
        ctx: &egui::Context,
        size: egui::Vec2,
        rect: egui::Rect,
        dirty: bool,
    ) -> (Vec<egui::FullOutput>, Vec<bool>) {
        let center = rect.center();
        let frames: Vec<Vec<egui::Event>> = vec![
            vec![],
            vec![egui::Event::PointerMoved(center)],
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton {
                    pos: center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ],
        ];
        let mut outputs = Vec::new();
        let mut clicks = Vec::new();
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let mut clicked = false;
            let mut out = ctx.run_ui(input, |ui| {
                clicked = tab_close_control(ui, 0, rect, dirty);
            });
            out.textures_delta.clear();
            outputs.push(out);
            clicks.push(clicked);
        }
        (outputs, clicks)
    }

    fn dot_count(out: &egui::FullOutput, center: egui::Pos2) -> usize {
        let accent = crate::theme::active().accent;
        out.shapes
            .iter()
            .filter(|s| match &s.shape {
                egui::Shape::Circle(c) => {
                    c.fill == accent
                        && (c.radius - 3.0).abs() < 0.01
                        && (c.center - center).length() < 0.01
                }
                _ => false,
            })
            .count()
    }

    #[test]
    fn dirty_tab_shows_dot_and_close_is_still_clickable() {
        let ctx = headless();
        let size = egui::vec2(120.0, 40.0);
        let rect = egui::Rect::from_min_size(egui::pos2(8.0, 8.0), egui::vec2(18.0, 18.0));
        let (outputs, clicks) = drive(&ctx, size, rect, true);
        assert!(
            dot_count(&outputs[0], rect.center()) >= 1,
            "a dirty tab shows the unsaved dot while the pointer is away"
        );
        assert!(
            clicks.iter().any(|c| *c),
            "clicking the close control on a dirty tab must register a close"
        );
    }

    #[test]
    fn clean_tab_has_no_dot_and_closes() {
        let ctx = headless();
        let size = egui::vec2(120.0, 40.0);
        let rect = egui::Rect::from_min_size(egui::pos2(8.0, 8.0), egui::vec2(18.0, 18.0));
        let (outputs, clicks) = drive(&ctx, size, rect, false);
        assert_eq!(dot_count(&outputs[0], rect.center()), 0);
        assert!(clicks.iter().any(|c| *c));
    }

    fn alt_z_events() -> Vec<egui::Event> {
        vec![
            egui::Event::Key {
                key: egui::Key::Z,
                physical_key: Some(egui::Key::Z),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::ALT,
            },
            egui::Event::Text("z".to_owned()),
        ]
    }

    fn draw_editor(
        ctx: &egui::Context,
        file: &mut crate::ui::editor_view::OpenFile,
        wrap: &mut bool,
        shortcuts: bool,
        events: Vec<egui::Event>,
    ) {
        let theme = crate::theme::DARK;
        let style = crate::ui::editor_view::EditorStyle {
            font_size: 13.0,
            line_numbers: true,
            show_indents: false,
            wrap: *wrap,
            rainbow: false,
            sticky: 0,
            whitespace: crate::config::WhitespaceMode::Off,
            ruler: 0,
            minimap: false,
            indent: None,
            problems: Vec::new(),
            breakpoints: Vec::new(),
            execution_line: None,
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 400.0),
            )),
            focused: true,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            if shortcuts
                && super::OxiApp::consume_shortcut(ui.ctx(), egui::Key::Z, false, false, true)
            {
                *wrap = !*wrap;
            }
            let _ = crate::ui::editor_view::show(ui, file, &theme, &style);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn alt_z_toggles_word_wrap_without_typing_z() {
        let ctx = headless();
        let mut file = crate::ui::editor_view::OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("wrap.txt")),
            "let x = 1;",
        ));
        file.view.want_focus = true;
        let mut wrap = false;
        draw_editor(&ctx, &mut file, &mut wrap, true, Vec::new());
        assert!(file.view.keyboard, "the editor holds the keyboard");
        draw_editor(&ctx, &mut file, &mut wrap, true, alt_z_events());
        assert!(wrap, "Alt+Z toggles word wrap while the editor has focus");
        assert_eq!(
            file.buffer.text(),
            "let x = 1;",
            "Alt+Z must not type z into the buffer"
        );
        assert!(file.view.keyboard, "the editor keeps the keyboard");
    }

    #[test]
    fn alt_z_text_would_leak_without_consuming() {
        let ctx = headless();
        let mut file = crate::ui::editor_view::OpenFile::new(Buffer::from_text(
            Some(PathBuf::from("raw.txt")),
            "let x = 1;",
        ));
        file.view.want_focus = true;
        let mut wrap = false;
        draw_editor(&ctx, &mut file, &mut wrap, false, Vec::new());
        draw_editor(&ctx, &mut file, &mut wrap, false, alt_z_events());
        assert_eq!(
            file.buffer.text(),
            "zlet x = 1;",
            "the raw Alt+Z event pair inserts z unless the shortcut consumes it"
        );
    }
}
