use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use crate::util::{fuzzy_indices, fuzzy_score, middle_ellipsis};
use egui::{
    pos2, vec2, Color32, CornerRadius, Key, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    Files,
    Commands,
    /// Go to Symbol in File: functions, types and headings of the open file.
    Symbols,
    /// Go to Symbol in Workspace: the same, across every indexed file.
    Workspace,
    /// Recent workspaces: switch to or remove a previously opened workspace.
    Recent,
    /// Color themes: Dark, Light and every imported VS Code theme.
    Themes,
    /// Change Language Mode: every language the highlighter knows.
    Languages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    OpenFolder,
    AddFolderToWorkspace,
    Save,
    SaveAll,
    ReopenTab,
    PinTab,
    GotoLine,
    GotoSymbol,
    GotoDefinition,
    FindReferences,
    ShowHover,
    RenameSymbol,
    QuickFix,
    SignatureHelp,
    FormatDocument,
    FormatSelection,
    ChangeLanguage,
    RunLint,
    ShowGit,
    ToggleTerminal,
    SplitTerminal,
    FindInTerminal,
    RunLastCommand,
    CopyLastCommandOutput,
    PreviousPrompt,
    NextPrompt,
    ToggleWrap,
    MarkdownPreview,
    ReplaceInFile,
    FindInFile,
    CloseTab,
    ToggleSidebar,
    ToggleAgent,
    ToggleFullAuto,
    Settings,
    NewSession,
    RefreshAgent,
    RestartAgent,
    CloseAllTabs,
    TrimWhitespace,
    CommentLines,
    UncommentLines,
    SplitEditor,
    ToggleComment,
    GoToNextEditor,
    GoToPreviousEditor,
    FoldRegion,
    UnfoldRegion,
    FoldAll,
    UnfoldAll,
    RunTestAtCursor,
    RunAllTests,
    OpenTrash,
    FileHistory,
    OpenRecentWorkspace,
    EditWithAi,
    ToggleInlineChanges,
    StashChanges,
    PopStash,
    DebugStart,
    DebugContinue,
    DebugStepOver,
    DebugStepInto,
    DebugStepOut,
    DebugPause,
    DebugStop,
    ToggleBreakpoint,
    ToggleMinimap,
    ManagePromptTemplates,
    SettingsJson,
    WorkspaceSettingsJson,
    SelectTheme,
    GenerateCommitMessage,
    PushOpenPr,
    OpenPullRequests,
}

pub struct PaletteState {
    pub open: bool,
    pub mode: PaletteMode,
    pub query: String,
    pub selected: usize,
    pub focus: bool,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self {
            open: false,
            mode: PaletteMode::Files,
            query: String::new(),
            selected: 0,
            focus: false,
        }
    }
}

/// What the theme palette can pick: a built-in mode or a stored import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Builtin(crate::theme::Mode),
    Imported(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum PaletteAction {
    OpenFile(String),
    Command(Command),
    /// Jump to a 1-based line in the focused editor.
    GotoLine(usize),
    /// Jump to a 1-based line in a workspace-relative file.
    GotoInFile(String, usize),
    /// Switch the colour theme from the palette.
    Theme(ThemeChoice),
    /// Set the active buffer's language by hand.
    Language(crate::lang::Lang),
}

/// The themes the palette offers: Dark, Light, then every imported theme.
pub fn theme_choices() -> Vec<(String, ThemeChoice)> {
    let mut out = vec![
        (
            "Dark".to_string(),
            ThemeChoice::Builtin(crate::theme::Mode::Dark),
        ),
        (
            "Light".to_string(),
            ThemeChoice::Builtin(crate::theme::Mode::Light),
        ),
    ];
    for imported in crate::theme_import::list() {
        out.push((imported.name, ThemeChoice::Imported(imported.key)));
    }
    out
}

pub fn commands() -> Vec<(&'static str, Command, &'static str)> {
    vec![
        ("Open Folder…", Command::OpenFolder, "Ctrl+O"),
        (
            "Add Folder to Workspace…",
            Command::AddFolderToWorkspace,
            "Ctrl+Alt+Shift+O",
        ),
        ("Open Recent Workspace…", Command::OpenRecentWorkspace, ""),
        ("Save File", Command::Save, "Ctrl+S"),
        ("Save All Files", Command::SaveAll, "Ctrl+Alt+S"),
        ("Reopen Closed Tab", Command::ReopenTab, "Ctrl+Shift+T"),
        ("Pin Tab", Command::PinTab, "Alt+P"),
        ("Close Tab", Command::CloseTab, "Ctrl+W"),
        ("Close All Editors", Command::CloseAllTabs, "Ctrl+K W"),
        ("Go to Line…", Command::GotoLine, "Ctrl+G"),
        ("Go to Symbol in File…", Command::GotoSymbol, "Ctrl+Shift+O"),
        ("Go to Definition", Command::GotoDefinition, "F12"),
        ("Find References", Command::FindReferences, "Shift+F12"),
        ("Show Hover", Command::ShowHover, "Ctrl+I"),
        ("Rename Symbol…", Command::RenameSymbol, "F2"),
        ("Quick Fix…", Command::QuickFix, "Ctrl+."),
        ("Signature Help", Command::SignatureHelp, "Ctrl+Shift+Space"),
        ("Format Document", Command::FormatDocument, "Shift+Alt+F"),
        ("Format Selection", Command::FormatSelection, ""),
        ("Change Language Mode", Command::ChangeLanguage, ""),
        ("Lint Workspace", Command::RunLint, ""),
        ("Find in File…", Command::FindInFile, "Ctrl+F"),
        ("Replace in File…", Command::ReplaceInFile, "Ctrl+H"),
        ("Toggle Comment", Command::ToggleComment, "Ctrl+/"),
        ("Comment Lines", Command::CommentLines, "Ctrl+K Ctrl+C"),
        ("Uncomment Lines", Command::UncommentLines, "Ctrl+K Ctrl+U"),
        (
            "Trim Trailing Whitespace",
            Command::TrimWhitespace,
            "Ctrl+K Ctrl+X",
        ),
        ("Fold Region", Command::FoldRegion, "Ctrl+Shift+["),
        ("Unfold Region", Command::UnfoldRegion, "Ctrl+Shift+]"),
        ("Fold All", Command::FoldAll, "Ctrl+K Ctrl+0"),
        ("Unfold All", Command::UnfoldAll, "Ctrl+K Ctrl+J"),
        ("Split Editor", Command::SplitEditor, "Ctrl+\\"),
        ("Next Editor", Command::GoToNextEditor, "Ctrl+Tab"),
        (
            "Previous Editor",
            Command::GoToPreviousEditor,
            "Ctrl+Shift+Tab",
        ),
        ("Show Git Changes", Command::ShowGit, "Ctrl+Shift+G"),
        ("Toggle Terminal", Command::ToggleTerminal, "Ctrl+`"),
        ("Split Terminal", Command::SplitTerminal, "Ctrl+Shift+5"),
        ("Find in Terminal", Command::FindInTerminal, "Ctrl+F"),
        (
            "Run Last Command",
            Command::RunLastCommand,
            "Ctrl+Alt+Shift+Up",
        ),
        (
            "Copy Last Command Output",
            Command::CopyLastCommandOutput,
            "Ctrl+Alt+Shift+Down",
        ),
        (
            "Jump to Previous Prompt",
            Command::PreviousPrompt,
            "Ctrl+Up",
        ),
        ("Jump to Next Prompt", Command::NextPrompt, "Ctrl+Down"),
        ("Word Wrap", Command::ToggleWrap, "Alt+Z"),
        ("Toggle Minimap", Command::ToggleMinimap, "Ctrl+Alt+Shift+M"),
        ("Markdown Preview", Command::MarkdownPreview, "Ctrl+K V"),
        ("Toggle Sidebar", Command::ToggleSidebar, "Ctrl+B"),
        ("Toggle Agent Panel", Command::ToggleAgent, "Ctrl+J"),
        ("Toggle Full Auto Approvals", Command::ToggleFullAuto, ""),
        ("New Agent Session", Command::NewSession, ""),
        ("Refresh Agent", Command::RefreshAgent, ""),
        ("Restart Kilo Kernel", Command::RestartAgent, ""),
        ("Open Settings", Command::Settings, "Ctrl+,"),
        ("Open Settings (UI)", Command::Settings, "Ctrl+,"),
        ("Open Settings (JSON)", Command::SettingsJson, ""),
        (
            "Open Workspace Settings (JSON)",
            Command::WorkspaceSettingsJson,
            "",
        ),
        ("Open Trash…", Command::OpenTrash, ""),
        ("File History…", Command::FileHistory, ""),
        (
            "Run Test at Cursor",
            Command::RunTestAtCursor,
            "Ctrl+Shift+R",
        ),
        ("Run All Tests", Command::RunAllTests, "Ctrl+Shift+Alt+R"),
        ("Edit with AI…", Command::EditWithAi, "Ctrl+Alt+E"),
        ("Toggle Inline Changes", Command::ToggleInlineChanges, ""),
        ("Stash Changes…", Command::StashChanges, ""),
        ("Pop Latest Stash", Command::PopStash, ""),
        ("Start Debugging", Command::DebugStart, "F5"),
        ("Continue", Command::DebugContinue, "F5"),
        ("Step Over", Command::DebugStepOver, "F10"),
        ("Step Into", Command::DebugStepInto, "F11"),
        ("Step Out", Command::DebugStepOut, "Shift+F11"),
        ("Pause Debugger", Command::DebugPause, ""),
        ("Stop Debugging", Command::DebugStop, "Shift+F5"),
        ("Toggle Breakpoint", Command::ToggleBreakpoint, "F9"),
        (
            "Manage Prompt Templates…",
            Command::ManagePromptTemplates,
            "",
        ),
        ("Select Color Theme…", Command::SelectTheme, "Ctrl+K Ctrl+T"),
        (
            "Generate Commit Message",
            Command::GenerateCommitMessage,
            "Ctrl+Alt+M",
        ),
        ("Push & Open PR", Command::PushOpenPr, "Ctrl+Alt+U"),
        (
            "Open Pull Requests",
            Command::OpenPullRequests,
            "Ctrl+Alt+L",
        ),
    ]
}

fn command_label(cmd: Command) -> &'static str {
    commands()
        .into_iter()
        .find(|(_, c, _)| *c == cmd)
        .map(|(label, _, _)| label)
        .unwrap_or("Command")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub path: String,
    pub score: i32,
    pub recent: bool,
}

/// Quick-open ordering for the file mode. With an empty query the recently
/// opened files come first in recency order, followed by the rest of the
/// workspace; a query scores by fuzzy match with a boost for recents.
pub fn file_hits(files: &[String], recent: &[String], query: &str) -> Vec<FileHit> {
    let q = query.trim();
    let mut hits: Vec<FileHit> = Vec::new();
    if q.is_empty() {
        for path in recent.iter().filter(|p| files.iter().any(|f| f == *p)) {
            if hits.len() >= 80 {
                break;
            }
            if hits.iter().any(|h| h.path == *path) {
                continue;
            }
            hits.push(FileHit {
                path: path.clone(),
                score: 0,
                recent: true,
            });
        }
        for p in files {
            if hits.len() >= 80 {
                break;
            }
            if !recent.iter().any(|r| r == p) {
                hits.push(FileHit {
                    path: p.clone(),
                    score: 0,
                    recent: false,
                });
            }
        }
    } else {
        for f in files {
            if let Some(score) = fuzzy_score(q, f) {
                let recent = recent.iter().any(|r| r == f);
                hits.push(FileHit {
                    path: f.clone(),
                    score: if recent { score + RECENT_BOOST } else { score },
                    recent,
                });
            }
        }
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
        hits.truncate(80);
    }
    hits
}

/// Combine the open tabs with their most-recently-used order: tabs that are
/// still open come back newest-first, and anything not yet visited follows in
/// tab order.
pub fn mru_order(open: &[String], mru: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in mru {
        if open.iter().any(|o| o == path) && !out.iter().any(|p| p == path) {
            out.push(path.clone());
        }
    }
    for path in open {
        if !out.iter().any(|p| p == path) {
            out.push(path.clone());
        }
    }
    out
}

/// The docked edge of the editor area a dragged tab is hovering over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitSide {
    Left,
    Right,
}

/// Which edge of the editor pane `pos` is over, if any. The outer fifth on
/// each side (below the tab strip) is the drop zone for a split.
pub fn split_zone(pane: egui::Rect, tab_strip_h: f32, pos: egui::Pos2) -> Option<SplitSide> {
    if pane.width() <= 0.0 || pos.y < pane.top() + tab_strip_h {
        return None;
    }
    if !pane.contains(pos) {
        return None;
    }
    let zone = (pane.width() * 0.20).clamp(36.0, 200.0);
    if pos.x <= pane.left() + zone {
        Some(SplitSide::Left)
    } else if pos.x >= pane.right() - zone {
        Some(SplitSide::Right)
    } else {
        None
    }
}

/// State of the Ctrl+Tab most-recently-used tab switcher popup.
#[derive(Default)]
pub struct SwitcherState {
    pub open: bool,
    /// Display paths in MRU order, newest first.
    pub order: Vec<String>,
    pub selected: usize,
}

/// Draw the Ctrl+Tab switcher: open tabs in most-recently-used order with the
/// selection highlighted.
pub fn show_switcher(ctx: &egui::Context, state: &SwitcherState, theme: &Theme) {
    if !state.open || state.order.is_empty() {
        return;
    }
    let screen = ctx.content_rect();
    let width = 440.0f32.min(screen.width() - 40.0);
    let anchor = pos2(
        screen.center().x - width / 2.0,
        (screen.top() + screen.height() * 0.22).max(screen.top() + 40.0),
    );
    egui::Area::new(egui::Id::unique("tab-switcher"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(anchor)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .inner_margin(Margin::same(theme::space::S as i8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 14],
                    blur: 36,
                    spread: 0,
                    color: Color32::from_black_alpha(170),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let shown = state.order.len().min(10);
                    let start = if state.selected >= shown {
                        state.selected + 1 - shown
                    } else {
                        0
                    };
                    for (idx, path) in state.order.iter().enumerate().skip(start).take(shown) {
                        let selected = idx == state.selected;
                        let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
                        if selected {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(4),
                                theme.accent_soft,
                            );
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(4),
                                Stroke::new(1.0, theme.accent_line),
                                egui::StrokeKind::Inside,
                            );
                        }
                        let (dir, name) = split_path(path);
                        let color = if selected { theme.text } else { theme.text_dim };
                        let name_w = ui
                            .painter()
                            .layout_no_wrap(name.clone(), theme::ui_font(12.5), color)
                            .size()
                            .x;
                        ui.painter().text(
                            pos2(rect.left() + 10.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            name,
                            if selected {
                                theme::ui_medium(12.5)
                            } else {
                                theme::ui_font(12.5)
                            },
                            color,
                        );
                        if !dir.is_empty() {
                            let dir_x = rect.left() + 10.0 + name_w + 8.0;
                            let available = (rect.right() - dir_x - 10.0).max(20.0);
                            ui.painter().text(
                                pos2(dir_x, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                crate::design::ellipsize(&dir, available, 5.6),
                                theme::ui_font(10.5),
                                theme.text_faint,
                            );
                        }
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Ctrl+Tab cycle · release Ctrl or Enter to switch · Esc cancels",
                            )
                            .size(9.5)
                            .color(theme.text_disabled),
                        );
                    });
                });
        });
}

/// The name a header line declares, for breadcrumbs: `fn draw(` gives `draw`.
pub fn header_name(line: &str) -> Option<String> {
    file_symbols(&[line])
        .into_iter()
        .next()
        .map(|(name, _)| name.trim().to_string())
}

/// What kind of definition an outline entry points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Method,
    Struct,
    Enum,
    Trait,
    Class,
    Interface,
    Const,
    Static,
    Type,
    Module,
    Impl,
    Macro,
    Heading,
    Namespace,
    Variable,
}

impl SymbolKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Function => "fn",
            Self::Method => "method",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Trait => "trait",
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Const => "const",
            Self::Static => "static",
            Self::Type => "type",
            Self::Module => "mod",
            Self::Impl => "impl",
            Self::Macro => "macro",
            Self::Heading => "heading",
            Self::Namespace => "ns",
            Self::Variable => "var",
        }
    }
}

/// One entry in the file outline: kind, name, 1-based line and nesting depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub line: usize,
    pub depth: usize,
}

/// Outline of a buffer with no path on disk (parsed as Rust, the OxiCode default).
pub fn file_outline(lines: &[&str]) -> Vec<OutlineSymbol> {
    file_outline_in(crate::lang::Lang::Rust, lines)
}

/// Outline for one file, choosing the parser from the path's language.
pub fn file_outline_for(path: &std::path::Path, lines: &[&str]) -> Vec<OutlineSymbol> {
    file_outline_in(crate::lang::detect(path), lines)
}

/// Names worth jumping to in a text buffer: definitions recognised across the
/// languages OxiCode highlights, plus markdown headings. Indentation is kept as
/// leading spaces so nesting reads at a glance.
pub fn file_symbols(lines: &[&str]) -> Vec<(String, usize)> {
    file_symbols_in(crate::lang::Lang::Rust, lines)
}

/// Symbols for one file, with markdown headings only where they are headings
/// rather than `#` comments in another language.
pub fn file_symbols_for(path: &std::path::Path, lines: &[&str]) -> Vec<(String, usize)> {
    file_symbols_in(crate::lang::detect(path), lines)
}

fn file_symbols_in(lang: crate::lang::Lang, lines: &[&str]) -> Vec<(String, usize)> {
    file_outline_in(lang, lines)
        .into_iter()
        .map(|sym| (format!("{}{}", " ".repeat(sym.depth), sym.name), sym.line))
        .collect()
}

const GENERIC_KEYWORDS: [(&str, SymbolKind); 13] = [
    ("fn ", SymbolKind::Function),
    ("def ", SymbolKind::Function),
    ("class ", SymbolKind::Class),
    ("struct ", SymbolKind::Struct),
    ("enum ", SymbolKind::Enum),
    ("trait ", SymbolKind::Trait),
    ("interface ", SymbolKind::Interface),
    ("impl ", SymbolKind::Impl),
    ("function ", SymbolKind::Function),
    ("module ", SymbolKind::Module),
    ("type ", SymbolKind::Type),
    ("func ", SymbolKind::Function),
    ("fun ", SymbolKind::Function),
];

const NOT_FUNCTIONS: [&str; 19] = [
    "if", "for", "while", "switch", "catch", "return", "else", "do", "try", "new", "delete",
    "sizeof", "match", "loop", "when", "throw", "await", "yield", "case",
];

#[derive(Default)]
struct Modifiers {
    is_const: bool,
    is_static: bool,
    is_final: bool,
}

fn strip_modifiers(mut s: &str) -> (&str, Modifiers) {
    let mut mods = Modifiers::default();
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("pub(") {
            if let Some(close) = rest.find(')') {
                s = &rest[close + 1..];
                continue;
            }
        }
        if let Some(rest) = s.strip_prefix("pub ") {
            s = rest;
            continue;
        }
        if let Some(rest) = s.strip_prefix("template") {
            let rest = rest.trim_start();
            if rest.starts_with('<') {
                if let Some(close) = rest.find('>') {
                    s = &rest[close + 1..];
                    continue;
                }
            }
        }
        let mut matched = false;
        for kw in [
            "export",
            "default",
            "public",
            "private",
            "protected",
            "abstract",
            "virtual",
            "async",
            "unsafe",
            "readonly",
            "declare",
            "override",
            "inline",
            "extern \"C\"",
            "extern",
            "typedef",
            "mut",
        ] {
            if let Some(rest) = s.strip_prefix(kw) {
                if rest.chars().next().map_or(false, |c| c.is_whitespace()) {
                    s = rest.trim_start();
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            continue;
        }
        if let Some(rest) = s.strip_prefix("const ") {
            mods.is_const = true;
            s = rest.trim_start();
            continue;
        }
        if let Some(rest) = s.strip_prefix("static ") {
            mods.is_static = true;
            s = rest.trim_start();
            continue;
        }
        if let Some(rest) = s.strip_prefix("final ") {
            mods.is_final = true;
            s = rest.trim_start();
            continue;
        }
        break;
    }
    (s, mods)
}

fn leading_ident(s: &str) -> String {
    s.trim_start()
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
        .collect()
}

fn call_name(s: &str) -> Option<String> {
    let open = s.find('(')?;
    let chars: Vec<char> = s[..open].trim_end().chars().collect();
    let mut end = chars.len();
    while end > 0 && (chars[end - 1].is_whitespace() || matches!(chars[end - 1], '*' | '&')) {
        end -= 1;
    }
    let mut start = end;
    while start > 0 {
        let c = chars[start - 1];
        if c.is_alphanumeric() || matches!(c, '_' | ':' | '~' | '$') {
            start -= 1;
        } else {
            break;
        }
    }
    if start >= end {
        return None;
    }
    let name: String = chars[start..end].iter().collect();
    let name = name.trim_start_matches(':').trim_start_matches('~');
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn c_like_call(body: &str, depth: usize) -> Option<(String, SymbolKind)> {
    let open = body.find('(')?;
    let before = &body[..open];
    if before.contains('=') {
        return None;
    }
    let first = before.split_whitespace().next()?;
    let first = leading_ident(first.trim_start_matches(['*', '&']));
    if NOT_FUNCTIONS.contains(&first.as_str()) {
        return None;
    }
    let name = call_name(body)?;
    let tail = name.rsplit("::").next().unwrap_or(&name);
    let tail_ident = leading_ident(tail);
    if tail_ident.is_empty() || NOT_FUNCTIONS.contains(&tail_ident.as_str()) {
        return None;
    }
    let has_brace = body.contains('{');
    if !has_brace && depth > 0 {
        return None;
    }
    let kind = if name.contains("::") || depth > 0 {
        SymbolKind::Method
    } else {
        SymbolKind::Function
    };
    Some((name, kind))
}

fn assigned_name(s: &str) -> Option<String> {
    let before = s.split('=').next()?.trim_end();
    let head = before.split(':').next().unwrap_or(before).trim_end();
    let candidate = head
        .split_whitespace()
        .last()?
        .trim_start_matches(['*', '&'])
        .trim_start();
    let id = leading_ident(candidate);
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

fn uppercase_const(s: &str) -> Option<String> {
    let name = leading_ident(s);
    if name.len() < 2
        || !name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        || !name.chars().any(|c| c.is_ascii_uppercase())
    {
        return None;
    }
    let rest = s[name.len()..].trim_start();
    if rest.starts_with('=') || rest.starts_with(':') {
        Some(name)
    } else {
        None
    }
}

fn markdown_heading(trimmed: &str) -> Option<String> {
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let after = &trimmed[level..];
    if !after.starts_with(' ') && !after.starts_with('\t') {
        return None;
    }
    let name = after.trim_end_matches('#').trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn is_comment_line(lang: crate::lang::Lang, trimmed: &str) -> bool {
    if trimmed.starts_with("//")
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
        || trimmed.starts_with("*/")
        || trimmed.starts_with("<!--")
        || trimmed.starts_with("-- ")
        || trimmed.starts_with('@')
        || trimmed.starts_with("\"\"\"")
        || trimmed.starts_with("'''")
    {
        return true;
    }
    if trimmed.starts_with('#') {
        return !matches!(
            lang,
            crate::lang::Lang::C | crate::lang::Lang::Cpp | crate::lang::Lang::ObjectiveC
        );
    }
    false
}

fn generic_keyword(body: &str, depth: usize, line: usize) -> Option<OutlineSymbol> {
    for (kw, kind) in GENERIC_KEYWORDS {
        if let Some(rest) = body.strip_prefix(kw) {
            let name = leading_ident(rest);
            if name.is_empty() {
                continue;
            }
            let kind = if depth > 0 && kind == SymbolKind::Function {
                SymbolKind::Method
            } else {
                kind
            };
            return Some(OutlineSymbol {
                name,
                kind,
                line,
                depth,
            });
        }
    }
    None
}

fn parse_line(
    lang: crate::lang::Lang,
    raw: &str,
    trimmed: &str,
    line_no: usize,
) -> Option<OutlineSymbol> {
    use crate::lang::Lang;
    let indent = raw.len() - trimmed.len();
    let depth = (indent / 2).min(10);
    if matches!(lang, Lang::C | Lang::Cpp | Lang::ObjectiveC) && trimmed.starts_with('#') {
        if let Some(rest) = trimmed.strip_prefix("#define") {
            let name = leading_ident(rest.trim_start());
            if !name.is_empty() {
                return Some(OutlineSymbol {
                    name,
                    kind: SymbolKind::Macro,
                    line: line_no,
                    depth,
                });
            }
        }
        return None;
    }
    let (body, mods) = strip_modifiers(trimmed);
    if body.is_empty() {
        return None;
    }
    let mk = |name: String, kind: SymbolKind| -> Option<OutlineSymbol> {
        if name.is_empty() {
            None
        } else {
            Some(OutlineSymbol {
                name,
                kind,
                line: line_no,
                depth,
            })
        }
    };
    match lang {
        Lang::Rust => {
            if let Some(rest) = body.strip_prefix("fn ") {
                let kind = if depth > 0 {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                return mk(leading_ident(rest), kind);
            }
            if let Some(rest) = body
                .strip_prefix("struct ")
                .or_else(|| body.strip_prefix("union "))
            {
                return mk(leading_ident(rest), SymbolKind::Struct);
            }
            if let Some(rest) = body.strip_prefix("enum ") {
                return mk(leading_ident(rest), SymbolKind::Enum);
            }
            if let Some(rest) = body.strip_prefix("trait ") {
                return mk(leading_ident(rest), SymbolKind::Trait);
            }
            if let Some(rest) = body.strip_prefix("type ") {
                return mk(leading_ident(rest), SymbolKind::Type);
            }
            if let Some(rest) = body.strip_prefix("mod ") {
                return mk(leading_ident(rest), SymbolKind::Module);
            }
            if let Some(rest) = body.strip_prefix("macro_rules!") {
                return mk(leading_ident(rest), SymbolKind::Macro);
            }
            if body == "impl" || body.starts_with("impl ") || body.starts_with("impl<") {
                let mut rest = body.trim_start_matches("impl").trim_start();
                if rest.starts_with('<') {
                    if let Some(close) = rest.find('>') {
                        rest = rest[close + 1..].trim_start();
                    }
                }
                let head = rest
                    .split(['{', ';'])
                    .next()
                    .unwrap_or(rest)
                    .split(" where ")
                    .next()
                    .unwrap_or(rest)
                    .trim()
                    .to_string();
                return mk(head, SymbolKind::Impl);
            }
            if mods.is_static {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Static);
                }
            }
            if mods.is_const {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Const);
                }
            }
            generic_keyword(body, depth, line_no)
        }
        Lang::JavaScript | Lang::TypeScript | Lang::Jsx | Lang::Tsx => {
            if let Some(rest) = body.strip_prefix("function ") {
                let kind = if depth > 0 {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                return mk(leading_ident(rest.trim_start_matches('*')), kind);
            }
            if let Some(rest) = body.strip_prefix("function*") {
                let kind = if depth > 0 {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                return mk(leading_ident(rest), kind);
            }
            if let Some(rest) = body.strip_prefix("class ") {
                return mk(leading_ident(rest), SymbolKind::Class);
            }
            if let Some(rest) = body.strip_prefix("interface ") {
                return mk(leading_ident(rest), SymbolKind::Interface);
            }
            if let Some(rest) = body.strip_prefix("enum ") {
                return mk(leading_ident(rest), SymbolKind::Enum);
            }
            if let Some(rest) = body.strip_prefix("type ") {
                if rest.contains('=') {
                    return mk(leading_ident(rest), SymbolKind::Type);
                }
            }
            if let Some(rest) = body
                .strip_prefix("namespace ")
                .or_else(|| body.strip_prefix("module "))
            {
                return mk(leading_ident(rest), SymbolKind::Namespace);
            }
            if mods.is_const {
                if let Some(name) = assigned_name(body) {
                    let rhs = body.split_once('=').map(|(_, r)| r).unwrap_or("");
                    let kind = if rhs.contains("=>") || rhs.contains("function") {
                        SymbolKind::Function
                    } else {
                        SymbolKind::Const
                    };
                    return mk(name, kind);
                }
            }
            for kw in ["let ", "var "] {
                if let Some(rest) = body.strip_prefix(kw) {
                    if let Some(name) = assigned_name(rest) {
                        let rhs = rest.split_once('=').map(|(_, r)| r).unwrap_or("");
                        if rhs.contains("=>") || rhs.contains("function") {
                            let kind = if depth > 0 {
                                SymbolKind::Method
                            } else {
                                SymbolKind::Function
                            };
                            return mk(name, kind);
                        }
                    }
                }
            }
            if depth > 0 && body.contains('(') && body.contains('{') {
                if let Some((name, kind)) = c_like_call(body, depth) {
                    return mk(name, kind);
                }
            }
            generic_keyword(body, depth, line_no)
        }
        Lang::Python => {
            if let Some(rest) = body.strip_prefix("def ") {
                let kind = if depth > 0 {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                return mk(leading_ident(rest), kind);
            }
            if let Some(rest) = body.strip_prefix("class ") {
                return mk(leading_ident(rest), SymbolKind::Class);
            }
            if depth == 0 {
                if let Some(name) = uppercase_const(trimmed) {
                    return mk(name, SymbolKind::Const);
                }
            }
            generic_keyword(body, depth, line_no)
        }
        Lang::Go => {
            if let Some(rest) = body.strip_prefix("func ") {
                let rest = rest.trim_start();
                if rest.starts_with('(') {
                    if let Some(close) = rest.find(')') {
                        let tail = rest[close + 1..].trim_start();
                        return mk(leading_ident(tail), SymbolKind::Method);
                    }
                }
                let kind = if depth > 0 {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                return mk(leading_ident(rest), kind);
            }
            if let Some(rest) = body.strip_prefix("type ") {
                let name = leading_ident(rest);
                let after = rest.get(name.len()..).unwrap_or("").trim_start();
                let kind = if after.starts_with("struct") {
                    SymbolKind::Struct
                } else if after.starts_with("interface") {
                    SymbolKind::Interface
                } else {
                    SymbolKind::Type
                };
                return mk(name, kind);
            }
            if mods.is_const {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Const);
                }
            }
            if let Some(rest) = body.strip_prefix("var ") {
                return mk(leading_ident(rest), SymbolKind::Variable);
            }
            generic_keyword(body, depth, line_no)
        }
        Lang::C | Lang::Cpp | Lang::ObjectiveC => {
            if let Some(rest) = body.strip_prefix("struct ") {
                return mk(leading_ident(rest), SymbolKind::Struct);
            }
            if lang == Lang::Cpp {
                if let Some(rest) = body.strip_prefix("class ") {
                    return mk(leading_ident(rest), SymbolKind::Class);
                }
            }
            if let Some(rest) = body.strip_prefix("enum ") {
                return mk(leading_ident(rest), SymbolKind::Enum);
            }
            if let Some(rest) = body.strip_prefix("union ") {
                return mk(leading_ident(rest), SymbolKind::Struct);
            }
            if let Some(rest) = body.strip_prefix("namespace ") {
                return mk(leading_ident(rest), SymbolKind::Namespace);
            }
            if trimmed.starts_with("typedef ") && !body.contains('(') {
                let left = body.trim_end_matches(';').trim_end();
                if let Some(candidate) = left.split_whitespace().last() {
                    let name = leading_ident(candidate.trim_start_matches(['*', '&']));
                    if !name.is_empty() {
                        return mk(name, SymbolKind::Type);
                    }
                }
            }
            if mods.is_static && depth == 0 {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Static);
                }
            }
            if body.contains('(') {
                if let Some((name, kind)) = c_like_call(body, depth) {
                    return mk(name, kind);
                }
            }
            generic_keyword(body, depth, line_no)
        }
        Lang::Java | Lang::CSharp | Lang::Kotlin | Lang::Scala | Lang::Swift | Lang::Dart => {
            if let Some(rest) = body.strip_prefix("class ") {
                return mk(leading_ident(rest), SymbolKind::Class);
            }
            if let Some(rest) = body.strip_prefix("interface ") {
                return mk(leading_ident(rest), SymbolKind::Interface);
            }
            if let Some(rest) = body.strip_prefix("enum ") {
                return mk(leading_ident(rest), SymbolKind::Enum);
            }
            if let Some(rest) = body.strip_prefix("record ") {
                return mk(leading_ident(rest), SymbolKind::Struct);
            }
            if let Some(rest) = body.strip_prefix("object ") {
                return mk(leading_ident(rest), SymbolKind::Class);
            }
            if mods.is_const || (mods.is_static && mods.is_final) {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Const);
                }
            }
            if body.contains('(') && body.contains('{') {
                if let Some((name, kind)) = c_like_call(body, depth) {
                    return mk(name, kind);
                }
            }
            generic_keyword(body, depth, line_no)
        }
        Lang::Shell | Lang::PowerShell => {
            if let Some(rest) = body
                .strip_prefix("function ")
                .or_else(|| body.strip_prefix("func "))
            {
                return mk(leading_ident(rest), SymbolKind::Function);
            }
            if body.contains("()") && body.contains('{') {
                if let Some(name) = call_name(body) {
                    return mk(name, SymbolKind::Function);
                }
            }
            None
        }
        _ => {
            if mods.is_static {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Static);
                }
            }
            if mods.is_const {
                if let Some(name) = assigned_name(body) {
                    return mk(name, SymbolKind::Const);
                }
            }
            generic_keyword(body, depth, line_no)
        }
    }
}

pub fn file_outline_in(lang: crate::lang::Lang, lines: &[&str]) -> Vec<OutlineSymbol> {
    use crate::lang::Lang;
    let mut out = Vec::new();
    let mut in_fence = false;
    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        if lang == Lang::Markdown {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            if let Some(name) = markdown_heading(trimmed) {
                let indent = line.len() - trimmed.len();
                out.push(OutlineSymbol {
                    name,
                    kind: SymbolKind::Heading,
                    line: line_no,
                    depth: (indent / 2).min(10),
                });
                continue;
            }
        }
        if is_comment_line(lang, trimmed) {
            continue;
        }
        if let Some(sym) = parse_line(lang, line, trimmed, line_no) {
            out.push(sym);
        }
    }
    out
}

const RECENT_BOOST: i32 = 120;

#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &egui::Context,
    state: &mut PaletteState,
    files: &[String],
    recent: &[String],
    symbols: &[OutlineSymbol],
    workspace_symbols: &[(String, String, usize)],
    theme: &Theme,
) -> Option<PaletteAction> {
    if !state.open || state.mode == PaletteMode::Recent {
        return None;
    }
    let screen = ctx.content_rect();
    let width = 640.0f32.min(screen.width() - 40.0);
    let mut action: Option<PaletteAction> = None;
    let mut close = false;

    let mut hits: Vec<FileHit> = Vec::new();
    let mut cmds: Vec<(&'static str, Command, &'static str)> = Vec::new();
    let mut syms: Vec<&OutlineSymbol> = Vec::new();
    let mut ws_syms: Vec<(String, String, usize)> = Vec::new();
    let mut theme_items: Vec<(String, ThemeChoice)> = Vec::new();
    let mut lang_items: Vec<crate::lang::Lang> = Vec::new();
    if state.mode == PaletteMode::Languages {
        let q = state.query.trim().to_lowercase();
        lang_items = crate::lang::Lang::ALL
            .iter()
            .copied()
            .filter(|lang| {
                q.is_empty()
                    || lang.label().to_lowercase().contains(&q)
                    || fuzzy_score(&q, lang.label()).is_some()
            })
            .collect();
    } else if state.mode == PaletteMode::Themes {
        let q = state.query.trim().to_lowercase();
        theme_items = theme_choices()
            .into_iter()
            .filter(|(label, _)| {
                q.is_empty()
                    || label.to_lowercase().contains(&q)
                    || fuzzy_score(&q, label).is_some()
            })
            .collect();
    } else if state.mode == PaletteMode::Workspace {
        let needle = state.query.trim().to_lowercase();
        ws_syms = workspace_symbols
            .iter()
            .filter(|(name, path, _)| {
                needle.is_empty()
                    || name.to_lowercase().contains(&needle)
                    || path.to_lowercase().contains(&needle)
                    || fuzzy_score(&needle, name).is_some()
            })
            .cloned()
            .collect();
        ws_syms.truncate(150);
    } else if state.mode == PaletteMode::Symbols {
        let needle = state.query.trim().to_lowercase();
        let mut scored: Vec<(i32, &OutlineSymbol)> = symbols
            .iter()
            .filter_map(|sym| {
                if needle.is_empty() {
                    return Some((0, sym));
                }
                let name = sym.name.to_lowercase();
                if name.contains(&needle) {
                    Some((200 + (needle.len() as i32) * 4, sym))
                } else {
                    fuzzy_score(&needle, &sym.name).map(|score| (score, sym))
                }
            })
            .collect();
        if !needle.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.line.cmp(&b.1.line)));
        }
        syms = scored.into_iter().map(|(_, sym)| sym).take(120).collect();
    } else if state.mode == PaletteMode::Files {
        hits = file_hits(files, recent, &state.query);
    } else if state.mode == PaletteMode::Commands {
        let q = state.query.trim().to_lowercase();
        cmds = commands()
            .into_iter()
            .filter(|(label, _, _)| q.is_empty() || label.to_lowercase().contains(&q))
            .collect();
    }
    let count = match state.mode {
        PaletteMode::Files => hits.len(),
        PaletteMode::Commands => cmds.len(),
        PaletteMode::Symbols => syms.len(),
        PaletteMode::Workspace => ws_syms.len(),
        PaletteMode::Recent => 0,
        PaletteMode::Themes => theme_items.len(),
        PaletteMode::Languages => lang_items.len(),
    };
    state.selected = state.selected.min(count.saturating_sub(1));

    // Scrim.
    egui::Area::new(egui::Id::unique("palette-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(pos2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(140));
            if resp.clicked() {
                close = true;
            }
        });

    let panel_w = width;
    let anchor = pos2(
        screen.center().x - panel_w / 2.0,
        (screen.top() + (screen.height() * 0.16).max(56.0))
            .min((screen.bottom() - 300.0).max(screen.top() + 24.0)),
    );
    egui::Area::new(egui::Id::unique("palette"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(anchor)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .inner_margin(Margin::ZERO)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 48,
                    spread: 0,
                    color: Color32::from_black_alpha(200),
                })
                .show(ui, |ui| {
                    ui.set_width(panel_w);
                    // Fixed header band so the field sits centred instead of
                    // drifting to the top of an over-tall row.
                    ui.allocate_ui_with_layout(
                        vec2(panel_w, 52.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(theme::space::L);
                            let icon = if state.mode == PaletteMode::Files {
                                Icon::Search
                            } else {
                                Icon::Code
                            };
                            let (irect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            icons::paint(ui.painter(), irect, icon, theme.text_faint, 1.3);
                            let (field_rect, _) = ui.allocate_exact_size(
                                vec2((panel_w - 92.0).max(80.0), crate::ui::FIELD_H),
                                Sense::hover(),
                            );
                            let edit = crate::ui::input(
                                ui,
                                field_rect,
                                &mut state.query,
                                crate::ui::Field::new("palette-input", 14.0, theme).hint(
                                    match state.mode {
                                        PaletteMode::Files => "Search files by name…",
                                        PaletteMode::Commands => "Run a command…",
                                        PaletteMode::Symbols => "Go to symbol in this file…",
                                        PaletteMode::Workspace => {
                                            "Search symbols across the workspace…"
                                        }
                                        PaletteMode::Recent => "Search recent workspaces…",
                                        PaletteMode::Themes => "Pick a color theme…",
                                        PaletteMode::Languages => "Pick a language mode…",
                                    },
                                ),
                            );
                            if state.focus {
                                edit.request_focus();
                                state.focus = false;
                            }
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
                            let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
                            let esc = ui.input(|i| i.key_pressed(Key::Escape));
                            if esc {
                                close = true;
                            }
                            if up && count > 0 {
                                state.selected = (state.selected + count - 1) % count;
                            }
                            if down && count > 0 {
                                state.selected = (state.selected + 1) % count;
                            }
                            if enter && count > 0 {
                                action = Some(match state.mode {
                                    PaletteMode::Files => {
                                        PaletteAction::OpenFile(hits[state.selected].path.clone())
                                    }
                                    PaletteMode::Commands => {
                                        PaletteAction::Command(cmds[state.selected].1)
                                    }
                                    PaletteMode::Symbols => {
                                        PaletteAction::GotoLine(syms[state.selected].line)
                                    }
                                    PaletteMode::Workspace => {
                                        let hit = &ws_syms[state.selected];
                                        PaletteAction::GotoInFile(hit.1.clone(), hit.2)
                                    }
                                    PaletteMode::Recent => PaletteAction::GotoLine(0),
                                    PaletteMode::Themes => {
                                        PaletteAction::Theme(theme_items[state.selected].1.clone())
                                    }
                                    PaletteMode::Languages => {
                                        PaletteAction::Language(lang_items[state.selected])
                                    }
                                });
                                close = true;
                            }
                        },
                    );
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::XS);
                    crate::ui::vscroll(ui, "palette-results")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if state.mode == PaletteMode::Files {
                                if hits.is_empty() {
                                    empty_hint(ui, "No matching files", theme);
                                }
                                let mut last_kind: Option<bool> = None;
                                for (idx, hit) in hits.iter().enumerate() {
                                    if state.query.trim().is_empty()
                                        && last_kind != Some(hit.recent)
                                    {
                                        let label = if hit.recent {
                                            "RECENT"
                                        } else {
                                            "WORKSPACE FILES"
                                        };
                                        ui.horizontal(|ui| {
                                            ui.add_space(theme::space::L);
                                            ui.label(
                                                RichText::new(label)
                                                    .size(9.5)
                                                    .color(theme.text_disabled),
                                            );
                                        });
                                        last_kind = Some(hit.recent);
                                    }
                                    let selected = idx == state.selected;
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        let (dir, name) = split_path(&hit.path);
                                        file_row(ui, &dir, &name, &state.query, theme);
                                        if hit.recent {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(theme::space::M);
                                                    ui.label(
                                                        RichText::new("recent")
                                                            .size(9.5)
                                                            .color(theme.text_disabled),
                                                    );
                                                },
                                            );
                                        }
                                    });
                                    if resp.clicked() {
                                        action = Some(PaletteAction::OpenFile(hit.path.clone()));
                                        close = true;
                                    }
                                }
                            } else if state.mode == PaletteMode::Workspace {
                                if ws_syms.is_empty() {
                                    empty_hint(ui, "Indexing symbols…", theme);
                                }
                                for (idx, (name, path, line)) in ws_syms.iter().enumerate() {
                                    let selected = idx == state.selected;
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        ui.label(
                                            RichText::new(name.as_str())
                                                .size(12.5)
                                                .color(theme.text),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(theme::space::M);
                                                ui.label(
                                                    RichText::new(format!("{path}:{line}"))
                                                        .size(10.0)
                                                        .color(theme.text_faint),
                                                );
                                            },
                                        );
                                    });
                                    if resp.clicked() {
                                        action =
                                            Some(PaletteAction::GotoInFile(path.clone(), *line));
                                        close = true;
                                    }
                                }
                            } else if state.mode == PaletteMode::Symbols {
                                if syms.is_empty() {
                                    empty_hint(ui, "No symbols in this file", theme);
                                }
                                for (idx, sym) in syms.iter().enumerate() {
                                    let selected = idx == state.selected;
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        let pad = (sym.depth as f32 * 8.0).min(80.0);
                                        if pad > 0.0 {
                                            ui.add_space(pad);
                                        }
                                        egui::Frame::new()
                                            .fill(theme.bg)
                                            .stroke(Stroke::new(1.0, theme.border))
                                            .corner_radius(CornerRadius::same(3))
                                            .inner_margin(Margin::symmetric(4, 1))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(sym.kind.label())
                                                        .size(9.0)
                                                        .color(kind_color(sym.kind, theme)),
                                                );
                                            });
                                        ui.add_space(theme::space::XS + 2.0);
                                        symbol_name(ui, &sym.name, &state.query, theme);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(theme::space::M);
                                                ui.label(
                                                    RichText::new(format!("Ln {}", sym.line))
                                                        .size(10.0)
                                                        .color(theme.text_faint),
                                                );
                                            },
                                        );
                                    });
                                    if resp.clicked() {
                                        action = Some(PaletteAction::GotoLine(sym.line));
                                        close = true;
                                    }
                                }
                            } else if state.mode == PaletteMode::Themes {
                                if theme_items.is_empty() {
                                    empty_hint(ui, "No matching themes", theme);
                                }
                                let custom_name = theme::custom_name();
                                for (idx, (label, choice)) in theme_items.iter().enumerate() {
                                    let selected = idx == state.selected;
                                    let current = match choice {
                                        ThemeChoice::Imported(_) => {
                                            custom_name.as_deref() == Some(label.as_str())
                                        }
                                        ThemeChoice::Builtin(mode) => {
                                            custom_name.is_none()
                                                && match mode {
                                                    crate::theme::Mode::Dark => !theme::is_light(),
                                                    crate::theme::Mode::Light => theme::is_light(),
                                                    crate::theme::Mode::System => {
                                                        theme::mode() == crate::theme::Mode::System
                                                    }
                                                }
                                        }
                                    };
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        ui.label(
                                            RichText::new(label.as_str())
                                                .size(12.5)
                                                .color(theme.text),
                                        );
                                        if current {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.add_space(theme::space::M);
                                                    ui.label(
                                                        RichText::new("current")
                                                            .size(9.5)
                                                            .color(theme.text_disabled),
                                                    );
                                                },
                                            );
                                        }
                                    });
                                    if resp.clicked() {
                                        action = Some(PaletteAction::Theme(choice.clone()));
                                        close = true;
                                    }
                                }
                            } else if state.mode == PaletteMode::Languages {
                                if lang_items.is_empty() {
                                    empty_hint(ui, "No matching languages", theme);
                                }
                                for (idx, lang) in lang_items.iter().enumerate() {
                                    let selected = idx == state.selected;
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        ui.label(
                                            RichText::new(lang.label())
                                                .size(12.5)
                                                .color(theme.text),
                                        );
                                    });
                                    if resp.clicked() {
                                        action = Some(PaletteAction::Language(*lang));
                                        close = true;
                                    }
                                }
                            } else {
                                if cmds.is_empty() {
                                    empty_hint(ui, "No matching commands", theme);
                                }
                                for (idx, (label, cmd, key)) in cmds.iter().enumerate() {
                                    let selected = idx == state.selected;
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        ui.label(
                                            RichText::new(*label).size(12.5).color(theme.text),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if !key.is_empty() {
                                                    egui::Frame::new()
                                                        .fill(theme.bg)
                                                        .stroke(Stroke::new(1.0, theme.border))
                                                        .corner_radius(CornerRadius::same(4))
                                                        .inner_margin(Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(*key)
                                                                    .size(10.0)
                                                                    .color(theme.text_faint),
                                                            );
                                                        });
                                                }
                                            },
                                        );
                                    });
                                    if resp.clicked() {
                                        action = Some(PaletteAction::Command(*cmd));
                                        close = true;
                                    }
                                }
                            }
                        });
                    crate::ui::hline(ui, theme);
                    ui.horizontal(|ui| {
                        ui.add_space(theme::space::L);
                        ui.label(
                            RichText::new(match state.mode {
                                PaletteMode::Files => "Ctrl+Shift+P  commands",
                                PaletteMode::Commands => "Ctrl+P  files",
                                PaletteMode::Symbols => "Ctrl+Shift+O  go to symbol in file",
                                PaletteMode::Workspace => "Ctrl+T  symbols in workspace",
                                PaletteMode::Recent => "recent workspaces",
                                PaletteMode::Themes => "color themes",
                                PaletteMode::Languages => "language modes",
                            })
                            .size(10.0)
                            .color(theme.text_faint),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(theme::space::L);
                            ui.label(
                                RichText::new(format!(
                                    "{} result{}",
                                    count,
                                    if count == 1 { "" } else { "s" }
                                ))
                                .size(10.0)
                                .color(theme.text_disabled),
                            );
                            ui.add_space(theme::space::M);
                            ui.label(RichText::new("esc").size(10.0).color(theme.text_faint));
                        });
                    });
                    ui.add_space(theme::space::S);
                });
        });

    if close {
        state.open = false;
        state.query.clear();
        state.selected = 0;
    }
    action
}

/// One row in the recent-workspaces palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentWorkspaceItem {
    pub name: String,
    pub path: String,
    pub detail: String,
}

/// What the recent-workspaces palette asked for this frame.
#[derive(Debug, PartialEq, Eq)]
pub enum RecentAction {
    Open(usize),
    Remove(usize),
    Close,
}

/// The "Open Recent Workspace" palette: lists recent workspaces with their
/// root paths, switches to one, or removes it from the list.
pub fn show_recent(
    ctx: &egui::Context,
    state: &mut PaletteState,
    items: &[RecentWorkspaceItem],
    theme: &Theme,
) -> Option<RecentAction> {
    if !state.open {
        return None;
    }
    let screen = ctx.content_rect();
    let width = 640.0f32.min(screen.width() - 40.0);
    let panel_w = width;
    let query = state.query.trim().to_lowercase();
    let shown: Vec<(usize, &RecentWorkspaceItem)> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            query.is_empty()
                || item.name.to_lowercase().contains(&query)
                || item.path.to_lowercase().contains(&query)
                || fuzzy_score(&query, &item.name).is_some()
        })
        .collect();
    state.selected = state.selected.min(shown.len().saturating_sub(1));
    let mut action: Option<RecentAction> = None;
    let mut close = false;

    egui::Area::new(egui::Id::unique("palette-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(pos2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(140));
            if resp.clicked() {
                close = true;
            }
        });
    let anchor = pos2(
        screen.center().x - panel_w / 2.0,
        (screen.top() + (screen.height() * 0.16).max(56.0))
            .min((screen.bottom() - 300.0).max(screen.top() + 24.0)),
    );
    egui::Area::new(egui::Id::unique("palette"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(anchor)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .inner_margin(Margin::ZERO)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 48,
                    spread: 0,
                    color: Color32::from_black_alpha(200),
                })
                .show(ui, |ui| {
                    ui.set_width(panel_w);
                    ui.allocate_ui_with_layout(
                        vec2(panel_w, 52.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(theme::space::L);
                            let (irect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            icons::paint(ui.painter(), irect, Icon::Folder, theme.text_faint, 1.3);
                            let (field_rect, _) = ui.allocate_exact_size(
                                vec2((panel_w - 92.0).max(80.0), crate::ui::FIELD_H),
                                Sense::hover(),
                            );
                            let edit = crate::ui::input(
                                ui,
                                field_rect,
                                &mut state.query,
                                crate::ui::Field::new("palette-input", 14.0, theme)
                                    .hint("Search recent workspaces…"),
                            );
                            if state.focus {
                                edit.request_focus();
                                state.focus = false;
                            }
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
                            let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
                            let esc = ui.input(|i| i.key_pressed(Key::Escape));
                            if esc {
                                close = true;
                            }
                            if up && !shown.is_empty() {
                                state.selected = (state.selected + shown.len() - 1) % shown.len();
                            }
                            if down && !shown.is_empty() {
                                state.selected = (state.selected + 1) % shown.len();
                            }
                            if enter && !shown.is_empty() {
                                action = Some(RecentAction::Open(shown[state.selected].0));
                                close = true;
                            }
                        },
                    );
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::XS);
                    crate::ui::vscroll(ui, "palette-results")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if shown.is_empty() {
                                empty_hint(ui, "No recent workspaces", theme);
                            }
                            for (idx, (real, item)) in shown.iter().enumerate() {
                                let selected = idx == state.selected;
                                let resp = row(ui, panel_w, selected, theme, |ui| {
                                    ui.label(
                                        RichText::new(item.name.as_str())
                                            .size(12.5)
                                            .color(theme.text),
                                    );
                                    ui.label(
                                        RichText::new(item.path.as_str())
                                            .size(10.5)
                                            .color(theme.text_faint),
                                    );
                                    if !item.detail.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(theme::space::M);
                                                ui.label(
                                                    RichText::new(item.detail.as_str())
                                                        .size(10.0)
                                                        .color(theme.text_disabled),
                                                );
                                            },
                                        );
                                    }
                                });
                                let remove_rect = egui::Rect::from_min_max(
                                    pos2(resp.rect.right() - 74.0, resp.rect.top() + 6.0),
                                    pos2(resp.rect.right() - 8.0, resp.rect.bottom() - 6.0),
                                );
                                let remove = ui.interact(
                                    remove_rect,
                                    ui.scope_id().with(("recent-remove", *real)),
                                    Sense::click(),
                                );
                                if remove.hovered() {
                                    ui.painter().rect_filled(
                                        remove_rect,
                                        CornerRadius::same(3),
                                        theme.wash(12),
                                    );
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                ui.painter().text(
                                    remove_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "Remove",
                                    theme::ui_font(10.0),
                                    if remove.hovered() {
                                        theme.text
                                    } else {
                                        theme.text_faint
                                    },
                                );
                                if remove.clicked() {
                                    action = Some(RecentAction::Remove(*real));
                                    close = true;
                                } else if resp.clicked() {
                                    action = Some(RecentAction::Open(*real));
                                    close = true;
                                }
                            }
                        });
                    crate::ui::hline(ui, theme);
                    ui.horizontal(|ui| {
                        ui.add_space(theme::space::L);
                        ui.label(
                            RichText::new("Enter  open  ·  Remove  forget")
                                .size(10.0)
                                .color(theme.text_faint),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(theme::space::L);
                            ui.label(
                                RichText::new(format!("{} recent", items.len()))
                                    .size(10.0)
                                    .color(theme.text_disabled),
                            );
                        });
                    });
                    ui.add_space(theme::space::S);
                });
        });

    if close || action.is_some() {
        state.open = false;
        state.query.clear();
        state.selected = 0;
    }
    if let Some(a) = action {
        return Some(a);
    }
    if close {
        return Some(RecentAction::Close);
    }
    None
}

fn row(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    theme: &Theme,
    content: impl FnOnce(&mut Ui),
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width - 12.0, 32.0), Sense::hover());
    if selected || ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(6.0, 0.0)),
            CornerRadius::same(theme::space::RADIUS_S),
            if selected {
                theme.surface_hi
            } else {
                theme.surface
            },
        );
        if selected {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    pos2(rect.left() + 6.0, rect.top() + 7.0),
                    pos2(rect.left() + 8.0, rect.bottom() - 7.0),
                ),
                CornerRadius::same(1),
                theme.accent,
            );
        }
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(20.0, 3.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    content(&mut child);
    crate::ui::pointer(
        ui.interact(
            rect,
            ui.scope_id()
                .with(("palette-row", rect.min.x.to_bits(), rect.min.y.to_bits())),
            Sense::click(),
        ),
    )
}

fn file_row(ui: &mut Ui, dir: &str, name: &str, query: &str, theme: &Theme) {
    let indices = fuzzy_indices(query, name);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let font = theme::ui_font(12.5);
    let chars: Vec<char> = name.chars().collect();
    let mut cursor = 0usize;
    for idx in indices {
        if idx >= chars.len() {
            continue;
        }
        if idx > cursor {
            let plain: String = chars[cursor..idx].iter().collect();
            job.append(
                &plain,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: theme.text,
                    ..Default::default()
                },
            );
        }
        job.append(
            &chars[idx].to_string(),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: theme.accent,
                ..Default::default()
            },
        );
        cursor = idx + 1;
    }
    if cursor < chars.len() {
        let rest: String = chars[cursor..].iter().collect();
        job.append(
            &rest,
            0.0,
            egui::TextFormat {
                font_id: font,
                color: theme.text,
                ..Default::default()
            },
        );
    }
    ui.add(egui::Label::new(job));
    if !dir.is_empty() {
        ui.label(
            RichText::new(middle_ellipsis(dir, 46))
                .size(10.5)
                .color(theme.text_faint),
        );
    }
}

fn kind_color(kind: SymbolKind, theme: &Theme) -> Color32 {
    match kind {
        SymbolKind::Function | SymbolKind::Method => theme.syn_func,
        SymbolKind::Struct
        | SymbolKind::Class
        | SymbolKind::Interface
        | SymbolKind::Trait
        | SymbolKind::Type => theme.syn_type,
        SymbolKind::Enum | SymbolKind::Const | SymbolKind::Static | SymbolKind::Variable => {
            theme.syn_num
        }
        SymbolKind::Macro => theme.syn_macro,
        SymbolKind::Heading => theme.syn_heading,
        SymbolKind::Module | SymbolKind::Impl | SymbolKind::Namespace => theme.syn_prop,
    }
}

fn symbol_name(ui: &mut Ui, name: &str, query: &str, theme: &Theme) {
    let needle = query.trim();
    if needle.is_empty() {
        ui.label(RichText::new(name).size(12.5).color(theme.text));
        return;
    }
    let indices = fuzzy_indices(needle, name);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let font = theme::ui_font(12.5);
    let chars: Vec<char> = name.chars().collect();
    let mut cursor = 0usize;
    for idx in indices {
        if idx >= chars.len() || idx < cursor {
            continue;
        }
        if idx > cursor {
            let plain: String = chars[cursor..idx].iter().collect();
            job.append(
                &plain,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: theme.text,
                    ..Default::default()
                },
            );
        }
        job.append(
            &chars[idx].to_string(),
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: theme.accent,
                ..Default::default()
            },
        );
        cursor = idx + 1;
    }
    if cursor < chars.len() {
        let rest: String = chars[cursor..].iter().collect();
        job.append(
            &rest,
            0.0,
            egui::TextFormat {
                font_id: font,
                color: theme.text,
                ..Default::default()
            },
        );
    }
    ui.add(egui::Label::new(job));
}

fn split_path(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(idx) => (path[..idx].to_string(), path[idx + 1..].to_string()),
        None => (String::new(), path.to_string()),
    }
}

fn empty_hint(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(text).size(11.5).color(theme.text_faint));
    });
    ui.add_space(8.0);
}

/// Public for the status bar/command descriptions.
pub fn describe(cmd: Command) -> &'static str {
    command_label(cmd)
}

/// One find-references row shown in the reference list overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceItem {
    pub rel: String,
    /// 1-based line.
    pub line: usize,
    /// 0-based char column.
    pub col: usize,
    pub snippet: String,
}

/// Open/selection state for the references overlay (Shift+F12).
#[derive(Default)]
pub struct ReferencesUi {
    pub open: bool,
    pub title: String,
    pub selected: usize,
    pub focus: bool,
}

/// Palette-style list of reference hits: file:line plus the matching source
/// line. Enter or a click returns the row's index; Escape closes.
pub fn show_references(
    ctx: &egui::Context,
    state: &mut ReferencesUi,
    items: &[ReferenceItem],
    theme: &Theme,
) -> Option<usize> {
    if !state.open {
        return None;
    }
    let screen = ctx.content_rect();
    let panel_w = 640.0f32.min(screen.width() - 40.0);
    let mut chosen: Option<usize> = None;
    let mut close = false;
    let count = items.len();
    state.selected = state.selected.min(count.saturating_sub(1));

    egui::Area::new(egui::Id::unique("references-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(pos2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(140));
            if resp.clicked() {
                close = true;
            }
        });

    let anchor = pos2(
        screen.center().x - panel_w / 2.0,
        (screen.top() + (screen.height() * 0.16).max(56.0))
            .min((screen.bottom() - 300.0).max(screen.top() + 24.0)),
    );
    egui::Area::new(egui::Id::unique("references-panel"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(anchor)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .inner_margin(Margin::ZERO)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 48,
                    spread: 0,
                    color: Color32::from_black_alpha(200),
                })
                .show(ui, |ui| {
                    ui.set_width(panel_w);
                    ui.allocate_ui_with_layout(
                        vec2(panel_w, 48.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(theme::space::L);
                            let (irect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            icons::paint(ui.painter(), irect, Icon::Search, theme.text_faint, 1.3);
                            ui.add_space(theme::space::XS);
                            ui.label(
                                RichText::new(format!(
                                    "References to {}  ·  {} result{}",
                                    state.title,
                                    count,
                                    if count == 1 { "" } else { "s" }
                                ))
                                .size(13.0)
                                .color(theme.text),
                            );
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
                            let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
                            let esc = ui.input(|i| i.key_pressed(Key::Escape));
                            if esc {
                                close = true;
                            }
                            if up && count > 0 {
                                state.selected = (state.selected + count - 1) % count;
                            }
                            if down && count > 0 {
                                state.selected = (state.selected + 1) % count;
                            }
                            if enter && count > 0 {
                                chosen = Some(state.selected);
                            }
                        },
                    );
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::XS);
                    crate::ui::vscroll(ui, "references-results")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if items.is_empty() {
                                empty_hint(ui, "No references found", theme);
                            }
                            for (idx, item) in items.iter().enumerate() {
                                let selected = idx == state.selected;
                                let resp = row(ui, panel_w, selected, theme, |ui| {
                                    ui.label(
                                        RichText::new(format!("{}:{}", item.rel, item.line))
                                            .size(11.0)
                                            .color(theme.text_faint),
                                    );
                                    ui.add_space(theme::space::S);
                                    ui.label(
                                        RichText::new(item.snippet.as_str())
                                            .size(12.0)
                                            .color(theme.text),
                                    );
                                });
                                if resp.clicked() {
                                    chosen = Some(idx);
                                }
                            }
                        });
                    crate::ui::hline(ui, theme);
                    ui.horizontal(|ui| {
                        ui.add_space(theme::space::L);
                        ui.label(
                            RichText::new("↑↓ select  ·  Enter open  ·  esc close")
                                .size(10.0)
                                .color(theme.text_faint),
                        );
                    });
                    ui.add_space(theme::space::S);
                });
        });

    if chosen.is_some() || close {
        state.open = false;
        state.selected = 0;
    }
    chosen
}

/// Height of the breadcrumb strip above the editor.
pub const BREADCRUMB_H: f32 = 22.0;

/// Compact breadcrumb bar: path segments first, then the enclosing symbols
/// (outermost to innermost). Segments with a line target are clickable and
/// return that 1-based line. Returns `None` when nothing was clicked.
pub fn breadcrumb_bar(
    ui: &mut Ui,
    crumbs: &[(String, Option<usize>)],
    theme: &Theme,
) -> Option<usize> {
    if crumbs.is_empty() {
        return None;
    }
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), BREADCRUMB_H), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.panel);
    let live = ui.rect_contains_pointer(rect);
    let font = theme::ui_font(11.0);
    let sep_font = font.clone();
    let sep = ui
        .painter()
        .layout_no_wrap("›".to_owned(), sep_font, theme.text_disabled);
    let sep_w = sep.size().x;
    let gap = sep_w + 8.0;
    let pad = theme::space::M;
    let avail = (rect.width() - 2.0 * pad).max(1.0);

    let widths: Vec<f32> = crumbs
        .iter()
        .map(|(label, _)| {
            ui.painter()
                .layout_no_wrap(label.clone(), font.clone(), theme.text_dim)
                .size()
                .x
        })
        .collect();
    let mut total: f32 = widths.iter().sum::<f32>() + gap * (crumbs.len().saturating_sub(1)) as f32;
    // Drop leading path crumbs until the trail fits, always keeping at least
    // the file name and the innermost symbol so the end stays readable.
    let mut start = 0usize;
    while total > avail && crumbs.len().saturating_sub(start) > 2 {
        total -= widths[start] + gap;
        start += 1;
    }

    let painter = ui.painter().with_clip_rect(rect);
    let mut x = rect.left() + pad;
    let mut jump: Option<usize> = None;
    if start > 0 {
        let dots = painter.layout_no_wrap("…".to_owned(), font.clone(), theme.text_disabled);
        let w = dots.size().x;
        if x + w <= rect.right() - pad {
            painter.galley(
                pos2(x, rect.top() + (BREADCRUMB_H - dots.size().y) * 0.5),
                dots,
                theme.text_disabled,
            );
            x += w + gap;
        }
    }
    for (offset, (label, target)) in crumbs[start..].iter().enumerate() {
        let i = start + offset;
        let w = widths[i];
        if x > rect.right() - pad {
            break;
        }
        let item = Rect::from_min_size(
            pos2(x, rect.top() + (BREADCRUMB_H - 16.0) * 0.5),
            vec2(w.max(1.0), 16.0),
        );
        let sense = if live && target.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(item, ui.make_persistent_id(("crumb-bar", i)), sense);
        let resp = if target.is_some() {
            crate::ui::pointer(resp)
        } else {
            resp
        };
        let color = match target {
            Some(_) if resp.hovered() => theme.text,
            Some(_) => theme.text_dim,
            None => theme.text_faint,
        };
        let galley = painter.layout_no_wrap(label.clone(), font.clone(), color);
        painter.galley(
            pos2(
                item.left(),
                rect.top() + (BREADCRUMB_H - galley.size().y) * 0.5,
            ),
            galley,
            color,
        );
        if resp.clicked() {
            jump = *target;
        }
        x += w;
        if i + 1 < crumbs.len() {
            painter.galley(
                pos2(x + 4.0, rect.top() + (BREADCRUMB_H - sep.size().y) * 0.5),
                sep.clone(),
                theme.text_disabled,
            );
            x += gap;
        }
    }
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    jump
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_paths_for_display() {
        assert_eq!(
            split_path("src/main.rs"),
            ("src".to_string(), "main.rs".to_string())
        );
        assert_eq!(
            split_path("README.md"),
            (String::new(), "README.md".to_string())
        );
    }

    #[test]
    fn command_list_is_nonempty() {
        assert!(commands().len() >= 8);
    }

    #[test]
    fn symbols_find_definitions_and_headings() {
        let lines = [
            "# Title",
            "",
            "pub struct Settings {",
            "    value: usize,",
            "}",
            "",
            "impl Settings {",
            "    pub fn new() -> Self {",
            "    }",
            "}",
            "// fn commented_out() {}",
            "fn helper<T>(v: T) {}",
        ];
        let found = file_symbols_for(std::path::Path::new("README.md"), &lines);
        let names: Vec<&str> = found.iter().map(|(l, _)| l.trim()).collect();
        assert_eq!(names, ["Title", "Settings", "Settings", "new", "helper",]);
        let lines_of: Vec<usize> = found.iter().map(|(_, l)| *l).collect();
        assert_eq!(lines_of, [1, 3, 7, 8, 12]);
    }

    #[test]
    fn hash_lines_are_only_headings_in_markdown() {
        let lines = ["# include <stdio.h>", "fn real() {}"];
        let rust = file_symbols_for(std::path::Path::new("a.rs"), &lines);
        assert_eq!(rust.len(), 1);
        assert_eq!(rust[0].0, "real");
        let md = file_symbols_for(std::path::Path::new("a.md"), &lines);
        assert_eq!(md.len(), 2);
    }

    #[test]
    fn symbols_ignore_comments() {
        let lines = ["// fn hidden() {}", "    // class Nope:", "let x = 1;"];
        assert!(file_symbols(&lines).is_empty());
    }

    fn outline<'a>(path: &str, lines: &'a [&'a str]) -> Vec<(String, SymbolKind, usize)> {
        file_outline_for(std::path::Path::new(path), lines)
            .into_iter()
            .map(|s| (s.name, s.kind, s.line))
            .collect()
    }

    fn has(got: &[(String, SymbolKind, usize)], name: &str, kind: SymbolKind, line: usize) -> bool {
        got.iter()
            .any(|(n, k, l)| n == name && *k == kind && *l == line)
    }

    #[test]
    fn outline_extracts_rust_kinds_and_lines() {
        let lines = [
            "pub struct Config {",
            "}",
            "pub enum Mode { Fast, Slow }",
            "pub trait Runner {",
            "    fn run(&self);",
            "}",
            "pub type Id = u64;",
            "pub const LIMIT: usize = 10;",
            "static CACHE: usize = 0;",
            "mod inner;",
            "impl Config {",
            "    pub fn new() -> Self { Config {} }",
            "    pub async fn load(&self) {}",
            "}",
            "pub fn main() {}",
            "macro_rules! say {",
        ];
        let got = outline("src/main.rs", &lines);
        assert!(has(&got, "Config", SymbolKind::Struct, 1));
        assert!(has(&got, "Mode", SymbolKind::Enum, 3));
        assert!(has(&got, "Runner", SymbolKind::Trait, 4));
        assert!(has(&got, "run", SymbolKind::Method, 5));
        assert!(has(&got, "Id", SymbolKind::Type, 7));
        assert!(has(&got, "LIMIT", SymbolKind::Const, 8));
        assert!(has(&got, "CACHE", SymbolKind::Static, 9));
        assert!(has(&got, "inner", SymbolKind::Module, 10));
        assert!(has(&got, "Config", SymbolKind::Impl, 11));
        assert!(has(&got, "new", SymbolKind::Method, 12));
        assert!(has(&got, "load", SymbolKind::Method, 13));
        assert!(has(&got, "main", SymbolKind::Function, 15));
        assert!(has(&got, "say", SymbolKind::Macro, 16));
    }

    #[test]
    fn outline_extracts_typescript_symbols() {
        let lines = [
            "export interface Shape {",
            "  area(): number;",
            "}",
            "export type ID = string | number;",
            "export enum Color { Red }",
            "export class Circle implements Shape {",
            "  area() { return 1; }",
            "}",
            "export function render(shape: Shape) {}",
            "export const MAX = 100;",
            "export const make = () => ({});",
            "const internal = function () {};",
        ];
        let got = outline("src/app.ts", &lines);
        assert!(has(&got, "Shape", SymbolKind::Interface, 1));
        assert!(has(&got, "ID", SymbolKind::Type, 4));
        assert!(has(&got, "Color", SymbolKind::Enum, 5));
        assert!(has(&got, "Circle", SymbolKind::Class, 6));
        assert!(has(&got, "area", SymbolKind::Method, 7));
        assert!(has(&got, "render", SymbolKind::Function, 9));
        assert!(has(&got, "MAX", SymbolKind::Const, 10));
        assert!(has(&got, "make", SymbolKind::Function, 11));
        assert!(has(&got, "internal", SymbolKind::Function, 12));
    }

    #[test]
    fn outline_extracts_python_symbols() {
        let lines = [
            "import os",
            "MAX_RETRIES = 3",
            "class Client:",
            "    def __init__(self):",
            "        pass",
            "    async def fetch(self):",
            "        pass",
            "def main():",
            "    pass",
        ];
        let got = outline("script.py", &lines);
        assert!(has(&got, "MAX_RETRIES", SymbolKind::Const, 2));
        assert!(has(&got, "Client", SymbolKind::Class, 3));
        assert!(has(&got, "__init__", SymbolKind::Method, 4));
        assert!(has(&got, "fetch", SymbolKind::Method, 6));
        assert!(has(&got, "main", SymbolKind::Function, 8));
    }

    #[test]
    fn outline_extracts_go_symbols() {
        let lines = [
            "package main",
            "const MaxItems = 100",
            "type Server struct {",
            "}",
            "type Handler interface {",
            "}",
            "type ID string",
            "func New() *Server {",
            "}",
            "func (s *Server) Handle(w http.ResponseWriter) {",
            "}",
        ];
        let got = outline("main.go", &lines);
        assert!(has(&got, "MaxItems", SymbolKind::Const, 2));
        assert!(has(&got, "Server", SymbolKind::Struct, 3));
        assert!(has(&got, "Handler", SymbolKind::Interface, 5));
        assert!(has(&got, "ID", SymbolKind::Type, 7));
        assert!(has(&got, "New", SymbolKind::Function, 8));
        assert!(has(&got, "Handle", SymbolKind::Method, 10));
    }

    #[test]
    fn outline_extracts_c_and_cpp_symbols() {
        let cpp = [
            "#define MAX 10",
            "struct Point {",
            "};",
            "enum Color { RED };",
            "typedef unsigned long ulong;",
            "static int counter = 0;",
            "int add(int a, int b) {",
            "    return a + b;",
            "}",
            "namespace util {",
            "}",
            "class Widget {",
            "public:",
            "    void draw() {",
            "    }",
            "};",
            "int Widget::size() const {",
            "}",
        ];
        let got = outline("src/widget.cpp", &cpp);
        assert!(has(&got, "MAX", SymbolKind::Macro, 1));
        assert!(has(&got, "Point", SymbolKind::Struct, 2));
        assert!(has(&got, "Color", SymbolKind::Enum, 4));
        assert!(has(&got, "ulong", SymbolKind::Type, 5));
        assert!(has(&got, "counter", SymbolKind::Static, 6));
        assert!(has(&got, "add", SymbolKind::Function, 7));
        assert!(has(&got, "util", SymbolKind::Namespace, 10));
        assert!(has(&got, "Widget", SymbolKind::Class, 12));
        assert!(has(&got, "draw", SymbolKind::Method, 14));
        assert!(has(&got, "Widget::size", SymbolKind::Method, 17));

        let c = ["struct Node {", "};", "void walk(struct Node *n) {", "}"];
        let got = outline("node.c", &c);
        assert!(has(&got, "Node", SymbolKind::Struct, 1));
        assert!(has(&got, "walk", SymbolKind::Function, 3));
    }

    #[test]
    fn outline_extracts_java_symbols() {
        let lines = [
            "package app;",
            "public class Main {",
            "    private static final int MAX = 10;",
            "    public Main() {",
            "    }",
            "    public static void main(String[] args) {",
            "    }",
            "    public String greet(String name) {",
            "        return \"hi \" + name;",
            "    }",
            "}",
            "interface Runnable {",
            "    void run();",
            "}",
            "enum State { ON, OFF }",
        ];
        let got = outline("Main.java", &lines);
        assert!(has(&got, "Main", SymbolKind::Class, 2));
        assert!(has(&got, "MAX", SymbolKind::Const, 3));
        assert!(has(&got, "Main", SymbolKind::Method, 4));
        assert!(has(&got, "main", SymbolKind::Method, 6));
        assert!(has(&got, "greet", SymbolKind::Method, 8));
        assert!(has(&got, "Runnable", SymbolKind::Interface, 12));
        assert!(has(&got, "State", SymbolKind::Enum, 15));
    }

    #[test]
    fn outline_extracts_markdown_headings_and_skips_fences() {
        let lines = [
            "# Title",
            "Some text",
            "## Section",
            "```rust",
            "fn not_a_symbol() {}",
            "```",
            "### Details ##",
            "- item",
        ];
        let got = outline("docs/guide.md", &lines);
        let headings: Vec<(&str, usize)> = got
            .iter()
            .filter(|(_, k, _)| *k == SymbolKind::Heading)
            .map(|(n, _, l)| (n.as_str(), *l))
            .collect();
        assert_eq!(headings, vec![("Title", 1), ("Section", 3), ("Details", 7)]);
    }

    #[test]
    fn outline_falls_back_for_unlisted_languages() {
        let lines = ["class Thing", "  def act", "  end", "end", "def top", "end"];
        let got = outline("thing.rb", &lines);
        assert!(has(&got, "Thing", SymbolKind::Class, 1));
        assert!(has(&got, "act", SymbolKind::Method, 2));
        assert!(has(&got, "top", SymbolKind::Function, 5));
    }
}
