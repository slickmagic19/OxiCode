use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use crate::util::{fuzzy_indices, fuzzy_score, middle_ellipsis};
use egui::{pos2, vec2, Color32, CornerRadius, Key, Margin, RichText, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    Files,
    Commands,
    /// Go to Symbol in Editor: functions, types and headings of the open file.
    Symbols,
    /// Go to Symbol in Workspace: the same, across every indexed file.
    Workspace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    OpenFolder,
    Save,
    SaveAll,
    ReopenTab,
    GotoLine,
    GotoSymbol,
    GotoDefinition,
    FindReferences,
    FormatDocument,
    ShowGit,
    ToggleTerminal,
    ToggleWrap,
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

pub enum PaletteAction {
    OpenFile(String),
    Command(Command),
    /// Jump to a 1-based line in the focused editor.
    GotoLine(usize),
    /// Jump to a 1-based line in a workspace-relative file.
    GotoInFile(String, usize),
}

pub fn commands() -> Vec<(&'static str, Command, &'static str)> {
    vec![
        ("Open Folder…", Command::OpenFolder, "Ctrl+O"),
        ("Save File", Command::Save, "Ctrl+S"),
        ("Save All Files", Command::SaveAll, "Ctrl+K S"),
        ("Reopen Closed Tab", Command::ReopenTab, "Ctrl+Shift+T"),
        ("Close Tab", Command::CloseTab, "Ctrl+W"),
        ("Close All Editors", Command::CloseAllTabs, "Ctrl+K W"),
        ("Go to Line…", Command::GotoLine, "Ctrl+G"),
        (
            "Go to Symbol in Editor…",
            Command::GotoSymbol,
            "Ctrl+Shift+O",
        ),
        ("Go to Definition", Command::GotoDefinition, "F12"),
        ("Go to References", Command::FindReferences, "Shift+F12"),
        ("Format Document", Command::FormatDocument, "Shift+Alt+F"),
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
        ("Word Wrap", Command::ToggleWrap, "Alt+Z"),
        ("Toggle Sidebar", Command::ToggleSidebar, "Ctrl+B"),
        ("Toggle Agent Panel", Command::ToggleAgent, "Ctrl+J"),
        ("Toggle Full Auto Approvals", Command::ToggleFullAuto, ""),
        ("New Agent Session", Command::NewSession, ""),
        ("Refresh Agent", Command::RefreshAgent, ""),
        ("Restart Kilo Kernel", Command::RestartAgent, ""),
        ("Open Settings", Command::Settings, "Ctrl+,"),
    ]
}

fn command_label(cmd: Command) -> &'static str {
    commands()
        .into_iter()
        .find(|(_, c, _)| *c == cmd)
        .map(|(label, _, _)| label)
        .unwrap_or("Command")
}

struct FileHit {
    path: String,
    score: i32,
    recent: bool,
}

/// The name a header line declares, for breadcrumbs: `fn draw(` gives `draw`.
pub fn header_name(line: &str) -> Option<String> {
    file_symbols(&[line])
        .into_iter()
        .next()
        .map(|(name, _)| name.trim().to_string())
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
    const KEYWORDS: [&str; 12] = [
        "fn ",
        "def ",
        "class ",
        "struct ",
        "enum ",
        "trait ",
        "interface ",
        "impl ",
        "function ",
        "module ",
        "type ",
        "func ",
    ];
    let mut out = Vec::new();
    for (idx, raw) in lines.iter().enumerate() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') && !trimmed.starts_with("#[") {
            if matches!(lang, crate::lang::Lang::Markdown) {
                let level = trimmed.chars().take_while(|c| *c == '#').count();
                if level <= 6 && trimmed.chars().nth(level) == Some(' ') {
                    out.push((trimmed[level..].trim().to_string(), idx + 1));
                }
            }
            continue;
        }
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        let stripped = trimmed
            .trim_start_matches("pub(crate) ")
            .trim_start_matches("pub(super) ")
            .trim_start_matches("pub ")
            .trim_start_matches("export ")
            .trim_start_matches("public ")
            .trim_start_matches("private ")
            .trim_start_matches("protected ")
            .trim_start_matches("static ")
            .trim_start_matches("async ")
            .trim_start_matches("unsafe ")
            .trim_start_matches("default ")
            .trim_start_matches("const ")
            .trim_start_matches("abstract ");
        let Some(rest) = KEYWORDS.iter().find_map(|kw| stripped.strip_prefix(kw)) else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '.'))
            .collect();
        let name = name.trim_end_matches('.');
        if name.is_empty() {
            continue;
        }
        let pad = " ".repeat((indent / 2).min(10));
        out.push((format!("{pad}{name}"), idx + 1));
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
    symbols: &[(String, usize)],
    workspace_symbols: &[(String, String, usize)],
    theme: &Theme,
) -> Option<PaletteAction> {
    if !state.open {
        return None;
    }
    let screen = ctx.content_rect();
    let width = 640.0f32.min(screen.width() - 40.0);
    let mut action: Option<PaletteAction> = None;
    let mut close = false;

    let mut hits: Vec<FileHit> = Vec::new();
    let mut cmds: Vec<(&'static str, Command, &'static str)> = Vec::new();
    let mut syms: Vec<(String, usize)> = Vec::new();
    let mut ws_syms: Vec<(String, String, usize)> = Vec::new();
    if state.mode == PaletteMode::Workspace {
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
        syms = symbols
            .iter()
            .filter(|(label, _)| {
                needle.is_empty()
                    || label.trim().to_lowercase().contains(&needle)
                    || fuzzy_score(&needle, label.trim()).is_some()
            })
            .cloned()
            .collect();
        syms.truncate(120);
    } else if state.mode == PaletteMode::Files {
        let q = state.query.trim();
        if q.is_empty() {
            for path in recent.iter().filter(|p| files.iter().any(|f| f == *p)) {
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
    } else {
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
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut state.query)
                                    .id_salt("palette-input")
                                    .desired_width(panel_w - 92.0)
                                    .frame(egui::Frame::NONE)
                                    .hint_text(
                                        RichText::new(match state.mode {
                                            PaletteMode::Files => "Search files by name…",
                                            PaletteMode::Commands => "Run a command…",
                                            PaletteMode::Symbols => "Go to symbol in this file…",
                                            PaletteMode::Workspace => {
                                                "Search symbols across the workspace…"
                                            }
                                        })
                                        .size(14.0)
                                        .color(theme.text_faint),
                                    )
                                    .font(theme::ui_font(14.0))
                                    .text_color(theme.text)
                                    .margin(Vec2::new(0.0, 6.0)),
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
                                        PaletteAction::GotoLine(syms[state.selected].1)
                                    }
                                    PaletteMode::Workspace => {
                                        let hit = &ws_syms[state.selected];
                                        PaletteAction::GotoInFile(hit.1.clone(), hit.2)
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
                                for (idx, hit) in hits.iter().enumerate() {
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
                                for (idx, (label, line)) in syms.iter().enumerate() {
                                    let selected = idx == state.selected;
                                    let resp = row(ui, panel_w, selected, theme, |ui| {
                                        ui.label(
                                            RichText::new(label.trim())
                                                .size(12.5)
                                                .color(theme.text),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(theme::space::M);
                                                ui.label(
                                                    RichText::new(format!("Ln {line}"))
                                                        .size(10.0)
                                                        .color(theme.text_faint),
                                                );
                                            },
                                        );
                                    });
                                    if resp.clicked() {
                                        action = Some(PaletteAction::GotoLine(*line));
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
                                PaletteMode::Symbols => "Ctrl+Shift+O  symbols in workspace",
                                PaletteMode::Workspace => "Ctrl+Shift+O  symbols in this file",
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

fn row(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    theme: &Theme,
    content: impl FnOnce(&mut Ui),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width - 12.0, 32.0), Sense::click());
    if selected || resp.hovered() {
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
    resp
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
        let lines = ["// fn ghost() {}", "    // class Nope:", "let x = 1;"];
        assert!(file_symbols(&lines).is_empty());
    }
}
