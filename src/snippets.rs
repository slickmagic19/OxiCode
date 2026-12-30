//! Snippets / live templates: built-in templates per language, user snippets
//! from `snippets.json` in the config folder, Tab-stop expansion, an inline
//! picker for a typed prefix that matches more than one template, and a
//! searchable Insert Snippet palette for the active language.
//!
//! Bodies use the familiar placeholder syntax: `$1`, `$2`, … with an optional
//! default (`${1:name}`) that is selected so typing replaces it, and `$0` for
//! the final caret position. `\$` writes a literal dollar sign.

use crate::editor::{Buffer, Pos};
use crate::icons::{self, Icon};
use crate::lang::Lang;
use crate::theme::{self, Theme};
use crate::util::fuzzy_score;
use egui::{pos2, vec2, Color32, CornerRadius, Key, Margin, RichText, Sense, Stroke, Ui, Vec2};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// Identifier inside its language table (the key in `snippets.json`).
    pub name: String,
    /// What is typed before Tab to expand it.
    pub prefix: String,
    /// Template body with `$1` / `${1:default}` placeholders and `$0`.
    pub body: String,
    pub description: String,
}

impl Snippet {
    fn new(name: &str, body: &str, description: &str) -> Self {
        Self {
            name: name.to_string(),
            prefix: name.to_string(),
            body: body.to_string(),
            description: description.to_string(),
        }
    }
}

fn rust_builtin() -> Vec<Snippet> {
    vec![
        Snippet::new("fn", "fn ${1:name}(${2:args}) {\n    $0\n}", "Function"),
        Snippet::new(
            "test",
            "#[test]\nfn ${1:test_name}() {\n    $0\n}",
            "Unit test",
        ),
        Snippet::new(
            "struct",
            "struct ${1:Name} {\n    ${2:field}: ${3:Type},\n    $0\n}",
            "Struct definition",
        ),
        Snippet::new("for", "for ${1:item} in ${2:iter} {\n    $0\n}", "For loop"),
        Snippet::new("if", "if ${1:condition} {\n    $0\n}", "If expression"),
        Snippet::new(
            "match",
            "match ${1:value} {\n    ${2:pattern} => ${3:result},\n    _ => $0,\n}",
            "Match expression",
        ),
        Snippet::new(
            "impl",
            "impl ${1:Type} {\n    ${2:pub fn method(&self) {}}\n    $0\n}",
            "Impl block",
        ),
    ]
}

fn js_builtin() -> Vec<Snippet> {
    vec![
        Snippet::new(
            "fn",
            "function ${1:name}(${2:params}) {\n    $0\n}",
            "Function declaration",
        ),
        Snippet::new("log", "console.log(${1:value});$0", "Log to the console"),
        Snippet::new(
            "for",
            "for (const ${1:item} of ${2:items}) {\n    $0\n}",
            "For-of loop",
        ),
        Snippet::new(
            "foreach",
            "${1:items}.forEach((${2:item}) => {\n    $0\n});",
            "forEach callback",
        ),
        Snippet::new("if", "if (${1:condition}) {\n    $0\n}", "If statement"),
        Snippet::new(
            "class",
            "class ${1:Name} {\n    constructor(${2:args}) {\n        $0\n    }\n}",
            "Class with constructor",
        ),
    ]
}

fn python_builtin() -> Vec<Snippet> {
    vec![
        Snippet::new(
            "def",
            "def ${1:name}(${2:args}):\n    $0",
            "Function definition",
        ),
        Snippet::new("for", "for ${1:item} in ${2:items}:\n    $0", "For loop"),
        Snippet::new("if", "if ${1:condition}:\n    $0", "If statement"),
        Snippet::new(
            "class",
            "class ${1:Name}:\n    def __init__(self${2:, args}):\n        $0",
            "Class with __init__",
        ),
    ]
}

fn go_builtin() -> Vec<Snippet> {
    vec![
        Snippet::new(
            "func",
            "func ${1:name}(${2:args}) {\n    $0\n}",
            "Function declaration",
        ),
        Snippet::new(
            "for",
            "for ${1:i} := range ${2:items} {\n    $0\n}",
            "Range loop",
        ),
        Snippet::new("if", "if ${1:err} != nil {\n    $0\n}", "Error check"),
    ]
}

fn html_builtin() -> Vec<Snippet> {
    vec![Snippet::new(
        "html5",
        "<!DOCTYPE html>\n<html lang=\"${1:en}\">\n<head>\n    <meta charset=\"UTF-8\">\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n    <title>${2:Document}</title>\n</head>\n<body>\n    $0\n</body>\n</html>",
        "HTML5 page skeleton",
    )]
}

fn css_builtin() -> Vec<Snippet> {
    vec![Snippet::new(
        "class",
        ".${1:class-name} {\n    ${2:property}: ${3:value};\n    $0\n}",
        "CSS class rule",
    )]
}

/// The language key a snippet table is filed under, for both the built-ins
/// and the user's `snippets.json`.
pub fn lang_key(lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Rust => Some("rust"),
        Lang::JavaScript | Lang::Jsx => Some("javascript"),
        Lang::TypeScript | Lang::Tsx => Some("typescript"),
        Lang::Python => Some("python"),
        Lang::Go => Some("go"),
        Lang::Html => Some("html"),
        Lang::Css => Some("css"),
        _ => None,
    }
}

fn normalize_key(key: &str) -> String {
    match key.trim().to_lowercase().as_str() {
        "rs" | "rust" => "rust".to_string(),
        "js" | "javascript" | "javascript (jsx)" | "jsx" => "javascript".to_string(),
        "ts" | "typescript" | "tsx" => "typescript".to_string(),
        "py" | "python" => "python".to_string(),
        "go" | "golang" => "go".to_string(),
        "html" => "html".to_string(),
        "css" => "css".to_string(),
        other => other.to_string(),
    }
}

pub fn builtin(lang: Lang) -> Vec<Snippet> {
    match lang {
        Lang::Rust => rust_builtin(),
        Lang::JavaScript | Lang::Jsx => js_builtin(),
        Lang::TypeScript | Lang::Tsx => js_builtin(),
        Lang::Python => python_builtin(),
        Lang::Go => go_builtin(),
        Lang::Html => html_builtin(),
        Lang::Css => css_builtin(),
        _ => Vec::new(),
    }
}

/// User snippets parsed from `snippets.json`, grouped by normalized language
/// key.
#[derive(Clone, Debug, Default)]
pub struct UserSnippets {
    pub by_lang: BTreeMap<String, Vec<Snippet>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn joined(&self) -> String {
        match self {
            OneOrMany::One(s) => s.clone(),
            OneOrMany::Many(list) => list.join("\n"),
        }
    }
}

#[derive(Deserialize)]
struct RawSnippet {
    #[serde(default)]
    prefix: Option<OneOrMany>,
    body: OneOrMany,
    #[serde(default)]
    description: String,
}

/// Parse the `snippets.json` shape: a per-language map of
/// `name -> { prefix, body, description }`. `prefix` may be a string or a list
/// and `body` may be a string or a list of lines (the VS Code form). Malformed
/// JSON yields no user snippets rather than an error.
pub fn parse_user(text: &str) -> UserSnippets {
    let Ok(raw) = serde_json::from_str::<BTreeMap<String, BTreeMap<String, RawSnippet>>>(text)
    else {
        return UserSnippets::default();
    };
    let mut by_lang: BTreeMap<String, Vec<Snippet>> = BTreeMap::new();
    for (lang, entries) in raw {
        let key = normalize_key(&lang);
        for (name, raw) in entries {
            let prefix = raw
                .prefix
                .as_ref()
                .map(|p| p.joined())
                .unwrap_or_else(|| name.clone());
            let prefix = prefix.trim().to_string();
            let body = raw.body.joined();
            if prefix.is_empty() || body.is_empty() {
                continue;
            }
            by_lang.entry(key.clone()).or_default().push(Snippet {
                name,
                prefix,
                body,
                description: raw.description,
            });
        }
    }
    UserSnippets { by_lang }
}

pub fn user_path() -> PathBuf {
    crate::config::Settings::dir().join("snippets.json")
}

pub fn load_user_from(path: &Path) -> UserSnippets {
    std::fs::read_to_string(path)
        .map(|text| parse_user(&text))
        .unwrap_or_default()
}

struct Registry {
    stamp: Option<std::time::SystemTime>,
    user: UserSnippets,
}

fn cache() -> &'static Mutex<Registry> {
    static CACHE: OnceLock<Mutex<Registry>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(Registry {
            stamp: None,
            user: UserSnippets::default(),
        })
    })
}

/// The user's snippets, reloaded only when `snippets.json` changes on disk.
pub fn user() -> UserSnippets {
    let path = user_path();
    let stamp = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok());
    let mut reg = cache().lock().unwrap_or_else(|e| e.into_inner());
    if reg.stamp != stamp {
        reg.user = load_user_from(&path);
        reg.stamp = stamp;
    }
    reg.user.clone()
}

/// Built-in snippets for `lang` merged with the user's: the first user snippet
/// with a built-in's prefix replaces it, the rest come after (so two user
/// snippets may share a prefix and show the picker).
pub fn snippets_for(lang: Lang, user: &UserSnippets) -> Vec<Snippet> {
    let mut out = builtin(lang);
    if let Some(key) = lang_key(lang) {
        if let Some(list) = user.by_lang.get(key) {
            let mut consumed = vec![false; list.len()];
            for existing in out.iter_mut() {
                let pick = list
                    .iter()
                    .enumerate()
                    .find(|(i, s)| !consumed[*i] && s.prefix == existing.prefix)
                    .map(|(i, _)| i);
                if let Some(idx) = pick {
                    consumed[idx] = true;
                    *existing = list[idx].clone();
                }
            }
            for (i, s) in list.iter().enumerate() {
                if !consumed[i] {
                    out.push(s.clone());
                }
            }
        }
    }
    out
}

/// The snippets available in `lang` right now (built-ins + the user file).
pub fn active_for(lang: Lang) -> Vec<Snippet> {
    snippets_for(lang, &user())
}

enum Tok {
    Ch(char),
    Stop { num: usize, default: String },
}

fn tokenize(body: &str) -> Vec<Tok> {
    let chars: Vec<char> = body.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            let next = chars[i + 1];
            if matches!(next, '$' | '\\' | '}') {
                out.push(Tok::Ch(next));
                i += 2;
                continue;
            }
            out.push(Tok::Ch(c));
            i += 1;
            continue;
        }
        if c == '$' && i + 1 < chars.len() {
            let next = chars[i + 1];
            if next.is_ascii_digit() {
                let mut j = i + 1;
                let mut num = 0usize;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    num = num.saturating_mul(10) + (chars[j] as usize - '0' as usize);
                    j += 1;
                }
                out.push(Tok::Stop {
                    num,
                    default: String::new(),
                });
                i = j;
                continue;
            }
            if next == '{' {
                let mut j = i + 2;
                let mut num = 0usize;
                let mut digits = 0usize;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    num = num.saturating_mul(10) + (chars[j] as usize - '0' as usize);
                    digits += 1;
                    j += 1;
                }
                if digits > 0 {
                    if j < chars.len() && chars[j] == '}' {
                        out.push(Tok::Stop {
                            num,
                            default: String::new(),
                        });
                        i = j + 1;
                        continue;
                    }
                    if j < chars.len() && chars[j] == ':' {
                        j += 1;
                        let mut default = String::new();
                        let mut depth = 0usize;
                        while j < chars.len() {
                            let d = chars[j];
                            if d == '\\'
                                && j + 1 < chars.len()
                                && matches!(chars[j + 1], '}' | '$' | '\\')
                            {
                                default.push(chars[j + 1]);
                                j += 2;
                                continue;
                            }
                            if d == '{' {
                                depth += 1;
                            }
                            if d == '}' {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                            }
                            default.push(d);
                            j += 1;
                        }
                        if j < chars.len() && chars[j] == '}' {
                            out.push(Tok::Stop { num, default });
                            i = j + 1;
                            continue;
                        }
                    }
                }
            }
        }
        out.push(Tok::Ch(c));
        i += 1;
    }
    out
}

/// A snippet body expanded at a caret sitting at column 0: the resulting text
/// plus its Tab stops as `(start, end)` char offsets into `text`, in the order
/// Tab visits them (`$1`, `$2`, … and `$0` last).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expansion {
    pub text: String,
    pub stops: Vec<(usize, usize)>,
}

fn push_str(text: &mut String, count: &mut usize, s: &str) {
    text.push_str(s);
    *count += s.chars().count();
}

/// Expand `body` for a caret on a line whose leading whitespace is `indent`;
/// every line after the first is prefixed with that indentation. Leading tabs
/// in the body are written as `unit`.
pub fn expand(body: &str, indent: &str, unit: &str) -> Expansion {
    let toks = tokenize(body);
    let mut lines: Vec<Vec<Tok>> = vec![Vec::new()];
    for t in toks {
        match t {
            Tok::Ch('\n') => lines.push(Vec::new()),
            other => lines.last_mut().expect("at least one line").push(other),
        }
    }
    let mut text = String::new();
    let mut count = 0usize;
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        if li > 0 {
            text.push('\n');
            count += 1;
            let blank = line
                .iter()
                .all(|t| matches!(t, Tok::Ch(c) if *c == ' ' || *c == '\t'));
            if blank {
                continue;
            }
            push_str(&mut text, &mut count, indent);
        }
        let mut leading = true;
        for t in line {
            match t {
                Tok::Ch(c) => {
                    if leading && *c == '\t' && !unit.is_empty() {
                        push_str(&mut text, &mut count, unit);
                    } else {
                        text.push(*c);
                        count += 1;
                        if *c != ' ' && *c != '\t' {
                            leading = false;
                        }
                    }
                }
                Tok::Stop { num, default } => {
                    leading = false;
                    let start = count;
                    if !default.is_empty() {
                        push_str(&mut text, &mut count, default);
                    }
                    found.push((*num, start, count));
                }
            }
        }
    }
    let mut numbered: Vec<(usize, (usize, usize))> = Vec::new();
    let mut final_at: Option<(usize, usize)> = None;
    for (num, start, end) in found {
        if num == 0 {
            if final_at.is_none() {
                final_at = Some((start, end));
            }
        } else if !numbered.iter().any(|(n, _)| *n == num) {
            numbered.push((num, (start, end)));
        }
    }
    numbered.sort_by_key(|(n, _)| *n);
    let mut stops: Vec<(usize, usize)> = numbered.into_iter().map(|(_, r)| r).collect();
    stops.push(final_at.unwrap_or((count, count)));
    Expansion { text, stops }
}

/// Char-level common prefix/suffix diff: `(at, deleted, inserted)` such that
/// `before[..at] + inserted + before[at + deleted..] == after`.
pub fn diff(before: &str, after: &str) -> (usize, usize, usize) {
    let a: Vec<char> = before.chars().collect();
    let b: Vec<char> = after.chars().collect();
    let mut prefix = 0usize;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < a.len() - prefix
        && suffix < b.len() - prefix
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    (prefix, a.len() - prefix - suffix, b.len() - prefix - suffix)
}

/// Flat character offset of a caret in the newline-joined buffer text (each
/// line break counts as one character).
pub fn flat_offset(buffer: &Buffer, pos: Pos) -> usize {
    let mut off = 0usize;
    for i in 0..pos.line.min(buffer.line_count()) {
        off += buffer.line(i).chars().count() + 1;
    }
    off + pos.col.min(buffer.len_of_line(pos.line))
}

pub fn pos_of_offset(buffer: &Buffer, mut off: usize) -> Pos {
    for i in 0..buffer.line_count() {
        let len = buffer.line(i).chars().count();
        if off <= len {
            return Pos::new(i, off);
        }
        off -= len + 1;
    }
    let last = buffer.line_count().saturating_sub(1);
    Pos::new(last, buffer.len_of_line(last))
}

fn map_start(p: usize, at: usize, del: usize, ins: usize) -> usize {
    if p <= at {
        p
    } else if p >= at + del {
        p - del + ins
    } else {
        at
    }
}

fn map_end(p: usize, at: usize, del: usize, ins: usize) -> usize {
    if p < at {
        p
    } else if p >= at + del {
        p - del + ins
    } else {
        at + ins
    }
}

/// A live snippet being filled in: where its Tab stops moved to in the buffer
/// and which stop the caret is on.
#[derive(Clone, Debug)]
pub struct Session {
    pub prefix: String,
    pub stops: Vec<(usize, usize)>,
    pub index: usize,
}

impl Session {
    pub fn new(prefix: impl Into<String>, stops: Vec<(usize, usize)>) -> Self {
        Self {
            prefix: prefix.into(),
            stops,
            index: 0,
        }
    }

    pub fn active(&self) -> (usize, usize) {
        self.stops
            .get(self.index)
            .copied()
            .or_else(|| self.stops.last().copied())
            .unwrap_or((0, 0))
    }

    /// Move to the next stop; false when already on the last one.
    pub fn advance(&mut self) -> bool {
        if self.index + 1 < self.stops.len() {
            self.index += 1;
            true
        } else {
            false
        }
    }

    /// Move to the previous stop; false when already on the first one.
    pub fn retreat(&mut self) -> bool {
        if self.index > 0 {
            self.index -= 1;
            true
        } else {
            false
        }
    }

    pub fn at_last(&self) -> bool {
        self.index + 1 >= self.stops.len()
    }

    /// Follow an edit that replaced `del` chars at `at` with `ins` chars.
    pub fn apply_edit(&mut self, at: usize, del: usize, ins: usize) {
        for (s, e) in &mut self.stops {
            let ns = map_start(*s, at, del, ins);
            let ne = map_end(*e, at, del, ins).max(ns);
            *s = ns;
            *e = ne;
        }
    }

    /// Whether the caret (and its anchor, if selecting) is inside the stop the
    /// session is on; leaving it ends snippet mode.
    pub fn contains(&self, cursor: usize, anchor: Option<usize>) -> bool {
        let (s, e) = self.active();
        let inside = |p: usize| p >= s && p <= e;
        inside(cursor) && anchor.is_none_or(inside)
    }
}

/// Candidates shown next to the caret when a typed prefix matches more than
/// one snippet.
#[derive(Clone, Debug)]
pub struct Picker {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub items: Vec<Snippet>,
    pub selected: usize,
}

impl Picker {
    pub fn cycle(&mut self, down: bool) {
        if self.items.is_empty() {
            return;
        }
        let n = self.items.len();
        self.selected = if down {
            (self.selected + 1) % n
        } else {
            (self.selected + n - 1) % n
        };
    }

    pub fn chosen(&self) -> Option<&Snippet> {
        self.items.get(self.selected)
    }
}

/// The Insert Snippet palette: a searchable list of the active language's
/// snippets.
#[derive(Default)]
pub struct SnippetPaletteState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub focus: bool,
    pub items: Vec<Snippet>,
    pub lang: Option<Lang>,
}

impl SnippetPaletteState {
    pub fn open_for(&mut self, lang: Lang) {
        self.items = active_for(lang);
        self.lang = Some(lang);
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
    }

    fn filtered(&self) -> Vec<Snippet> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return self.items.clone();
        }
        let mut scored: Vec<(i32, Snippet)> = self
            .items
            .iter()
            .filter_map(|s| {
                let prefix = s.prefix.to_lowercase();
                let desc = s.description.to_lowercase();
                if prefix == q {
                    Some((600, s.clone()))
                } else if prefix.starts_with(&q) {
                    Some((400 + q.len() as i32 * 4, s.clone()))
                } else if desc.contains(&q) || s.name.to_lowercase().contains(&q) {
                    Some((300, s.clone()))
                } else {
                    fuzzy_score(&q, &s.prefix)
                        .or_else(|| fuzzy_score(&q, &s.description))
                        .map(|score| (score, s.clone()))
                }
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.prefix.cmp(&b.1.prefix)));
        scored.into_iter().map(|(_, s)| s).collect()
    }
}

pub fn show_palette(
    ctx: &egui::Context,
    state: &mut SnippetPaletteState,
    theme: &Theme,
) -> Option<Snippet> {
    if !state.open {
        return None;
    }
    let hits = state.filtered();
    let count = hits.len();
    state.selected = state.selected.min(count.saturating_sub(1));
    let screen = ctx.content_rect();
    let width = 560.0f32.min(screen.width() - 40.0);
    let mut close = false;
    let mut picked: Option<Snippet> = None;

    egui::Area::new(egui::Id::unique("snippet-palette-scrim"))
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
        screen.center().x - width / 2.0,
        (screen.top() + (screen.height() * 0.16).max(56.0))
            .min((screen.bottom() - 300.0).max(screen.top() + 24.0)),
    );
    egui::Area::new(egui::Id::unique("snippet-palette"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(anchor)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 48,
                    spread: 0,
                    color: Color32::from_black_alpha(200),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.allocate_ui_with_layout(
                        vec2(width, 52.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(theme::space::L);
                            let (irect, _) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            icons::paint(ui.painter(), irect, Icon::Code, theme.text_faint, 1.3);
                            let (field_rect, _) = ui.allocate_exact_size(
                                vec2((width - 92.0).max(80.0), crate::ui::FIELD_H),
                                Sense::hover(),
                            );
                            let edit = crate::ui::input(
                                ui,
                                field_rect,
                                &mut state.query,
                                crate::ui::Field::new("snippet-palette-input", 14.0, theme)
                                    .hint("Insert snippet…"),
                            );
                            if state.focus {
                                edit.request_focus();
                                state.focus = false;
                            }
                            let enter = ui.input(|i| i.key_pressed(Key::Enter));
                            let up = ui.input(|i| i.key_pressed(Key::ArrowUp));
                            let down = ui.input(|i| i.key_pressed(Key::ArrowDown));
                            if ui.input(|i| i.key_pressed(Key::Escape)) {
                                close = true;
                            }
                            if up && count > 0 {
                                state.selected = (state.selected + count - 1) % count;
                            }
                            if down && count > 0 {
                                state.selected = (state.selected + 1) % count;
                            }
                            if enter && count > 0 {
                                picked = Some(hits[state.selected].clone());
                                close = true;
                            }
                        },
                    );
                    crate::ui::hline(ui, theme);
                    ui.add_space(theme::space::XS);
                    crate::ui::vscroll(ui, "snippet-palette-results")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if hits.is_empty() {
                                let msg = if state.items.is_empty() {
                                    "No snippets for this language"
                                } else {
                                    "No matching snippets"
                                };
                                ui.allocate_ui_with_layout(
                                    vec2(width, 46.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(theme::space::L);
                                        ui.label(
                                            RichText::new(msg).size(12.0).color(theme.text_faint),
                                        );
                                    },
                                );
                            }
                            for (idx, snippet) in hits.iter().enumerate() {
                                let selected = idx == state.selected;
                                let resp = row(ui, width, selected, theme, |ui| {
                                    egui::Frame::new()
                                        .fill(theme.bg)
                                        .stroke(Stroke::new(1.0, theme.border))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(5, 1))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(&snippet.prefix)
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(theme.accent),
                                            );
                                        });
                                    ui.add_space(6.0);
                                    let label = if snippet.description.is_empty() {
                                        snippet.name.as_str()
                                    } else {
                                        snippet.description.as_str()
                                    };
                                    ui.label(RichText::new(label).size(12.5).color(theme.text));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.add_space(6.0);
                                            ui.label(
                                                RichText::new(snippet.name.as_str())
                                                    .size(10.5)
                                                    .color(theme.text_faint),
                                            );
                                        },
                                    );
                                });
                                if resp.clicked() {
                                    picked = Some(snippet.clone());
                                    close = true;
                                }
                            }
                        });
                    crate::ui::hline(ui, theme);
                    ui.horizontal(|ui| {
                        ui.add_space(theme::space::L);
                        ui.label(
                            RichText::new("Enter  insert at cursor")
                                .size(10.0)
                                .color(theme.text_faint),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(theme::space::L);
                            ui.label(
                                RichText::new(format!(
                                    "{} snippet{}",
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
        state.close();
    }
    picked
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
                .with(("snippet-row", rect.min.x.to_bits(), rect.min.y.to_bits())),
            Sense::click(),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_replaces_defaults_and_orders_stops() {
        let expansion = expand("fn ${1:name}(${2:args}) {\n    $0\n}", "", "    ");
        assert_eq!(expansion.text, "fn name(args) {\n    \n}");
        let name: String = expansion.text.chars().skip(3).take(4).collect();
        assert_eq!(name, "name");
        assert_eq!(expansion.stops.len(), 3);
        let (s, e) = expansion.stops[0];
        assert_eq!((s, e), (3, 7));
        let (s, e) = expansion.stops[1];
        assert_eq!((s, e), (8, 12));
        let (s, e) = expansion.stops[2];
        assert_eq!(s, e);
        assert_eq!(s, expansion.text.chars().count() - 2);
    }

    #[test]
    fn expand_puts_dollar_zero_last() {
        let expansion = expand(
            "match ${1:value} {\n    ${3:result} => ${2:pattern},\n    _ => $0,\n}",
            "",
            "    ",
        );
        let text = &expansion.text;
        let slice =
            |(s, e): (usize, usize)| -> String { text.chars().skip(s).take(e - s).collect() };
        assert_eq!(slice(expansion.stops[0]), "value");
        assert_eq!(slice(expansion.stops[1]), "pattern");
        assert_eq!(slice(expansion.stops[2]), "result");
        let (s, e) = expansion.stops[3];
        assert_eq!(s, e, "the final caret is an empty stop");
        assert!(text.chars().skip(s).collect::<String>().starts_with(",\n}"));
    }

    #[test]
    fn dollar_signs_can_be_escaped() {
        let expansion = expand("cost: \\$$1", "", "    ");
        assert_eq!(expansion.text, "cost: $");
        assert_eq!(expansion.stops.len(), 2);
        assert_eq!(expansion.stops[0], (7, 7));
    }

    #[test]
    fn parse_user_accepts_strings_arrays_and_prefixes() {
        let json = r#"{
            "Rust": {
                "myfn": { "prefix": "myfn", "body": "fn $1() {}", "description": "mine" },
                "lines": { "prefix": "ln", "body": ["let $1 = $2;", "$0"] }
            },
            "py": {
                "hello": { "prefix": ["hi", "hello"], "body": "print('$1')" }
            }
        }"#;
        let user = parse_user(json);
        let rust = user.by_lang.get("rust").expect("rust key");
        assert_eq!(rust.len(), 2);
        let myfn = rust.iter().find(|s| s.name == "myfn").unwrap();
        assert_eq!(myfn.prefix, "myfn");
        assert_eq!(myfn.description, "mine");
        let lines = rust.iter().find(|s| s.name == "lines").unwrap();
        assert_eq!(lines.body, "let $1 = $2;\n$0");
        let py = user.by_lang.get("python").expect("python alias");
        assert_eq!(py.len(), 1);
        assert_eq!(py[0].body, "print('$1')");
    }

    #[test]
    fn parse_user_ignores_malformed_json() {
        let user = parse_user("{ not json");
        assert!(user.by_lang.is_empty());
    }

    #[test]
    fn user_snippets_merge_with_builtins_and_override_same_prefix() {
        let user = parse_user(
            r#"{ "rust": {
                "fn": { "prefix": "fn", "body": "fn $1() {\n    $0\n}", "description": "short" },
                "eprint": { "prefix": "eprint", "body": "eprintln!(\"$1\");" },
                "myone": { "prefix": "my", "body": "one()" },
                "mytwo": { "prefix": "my", "body": "two()" }
            } }"#,
        );
        let list = snippets_for(Lang::Rust, &user);
        let fn_snips: Vec<&Snippet> = list.iter().filter(|s| s.prefix == "fn").collect();
        assert_eq!(fn_snips.len(), 1, "user override replaces the built-in");
        assert_eq!(fn_snips[0].description, "short");
        assert!(list.iter().any(|s| s.prefix == "eprint"));
        assert!(list.iter().any(|s| s.prefix == "struct"));
        let my: Vec<&Snippet> = list.iter().filter(|s| s.prefix == "my").collect();
        assert_eq!(my.len(), 2, "user snippets sharing a prefix both survive");
        let go = snippets_for(Lang::Go, &user);
        assert!(go.iter().all(|s| s.prefix != "eprint"));
    }

    #[test]
    fn javascript_has_an_ambiguous_prefix_for_the_picker() {
        let list = builtin(Lang::JavaScript);
        let shared: Vec<&str> = list
            .iter()
            .filter(|s| s.prefix.starts_with("fo"))
            .map(|s| s.prefix.as_str())
            .collect();
        assert_eq!(shared, vec!["for", "foreach"]);
        let rust = builtin(Lang::Rust);
        for prefix in ["fn", "test", "struct", "for", "if", "match", "impl"] {
            assert!(rust.iter().any(|s| s.prefix == prefix), "missing {prefix}");
        }
    }

    #[test]
    fn session_moves_through_stops_and_follows_edits() {
        let mut session = Session::new("fn", vec![(3, 7), (8, 12), (20, 20)]);
        assert!(session.advance());
        assert_eq!(session.active(), (8, 12));
        assert!(session.advance());
        assert!(session.at_last());
        assert!(!session.advance());
        assert!(session.retreat());
        assert_eq!(session.active(), (8, 12));

        // Typing over the selected placeholder swaps it for the typed text.
        session.apply_edit(8, 4, 6);
        assert_eq!(session.active(), (8, 14));
        assert_eq!(session.stops[2], (22, 22));
        // Deleting inside the active placeholder shrinks it.
        session.apply_edit(13, 1, 0);
        assert_eq!(session.active(), (8, 13));
        assert_eq!(session.stops[2], (21, 21));
        assert!(session.contains(10, None));
        assert!(!session.contains(21, None));
    }

    #[test]
    fn diff_finds_the_edited_span() {
        assert_eq!(diff("hello world", "hello brave world"), (6, 0, 6));
        assert_eq!(diff("abcdef", "abef"), (2, 2, 0));
        assert_eq!(diff("same", "same"), (4, 0, 0));
    }

    #[test]
    fn flat_offsets_round_trip_across_lines() {
        let buffer = Buffer::from_text(None, "ab\ncde\nf");
        let pos = Pos::new(1, 2);
        let off = flat_offset(&buffer, pos);
        assert_eq!(off, 5);
        assert_eq!(pos_of_offset(&buffer, off), pos);
        assert_eq!(flat_offset(&buffer, Pos::new(0, 2)), 2);
        assert_eq!(pos_of_offset(&buffer, 3), Pos::new(1, 0));
    }
}
