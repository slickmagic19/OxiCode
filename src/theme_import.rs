//! Import VS Code colour themes into OxiCode's [`Theme`].
//!
//! A VS Code theme is a JSONC document (comments and trailing commas are
//! fine): a `colors` map of workbench keys, `tokenColors` TextMate rules and
//! an optional `semanticTokenColors` map. Import maps the workbench keys
//! OxiCode paints with onto [`Theme`] surfaces and folds the token rules into
//! the fixed `syn_*` palette. Anything the theme leaves out falls back to the
//! built-in dark or light palette, picked from the theme's `type` field (or
//! the editor background luminance when that is missing).

use crate::config::Settings;
use crate::theme::{self, Theme};
use egui::Color32;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A theme copied into the app's `themes/` folder.
#[derive(Clone)]
pub struct ImportedTheme {
    /// File stem inside the themes folder.
    pub key: String,
    /// Display name read from the theme JSON.
    pub name: String,
    pub theme: Theme,
}

/// The syntax buckets a VS Code theme can colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenClass {
    Comment,
    String,
    Keyword,
    Number,
    Type,
    Function,
    Property,
    Attribute,
    Macro,
    Punct,
    Heading,
    Link,
}

impl TokenClass {
    const ALL: [TokenClass; 12] = [
        TokenClass::Comment,
        TokenClass::String,
        TokenClass::Keyword,
        TokenClass::Number,
        TokenClass::Type,
        TokenClass::Function,
        TokenClass::Property,
        TokenClass::Attribute,
        TokenClass::Macro,
        TokenClass::Punct,
        TokenClass::Heading,
        TokenClass::Link,
    ];

    /// Slot in the `[syn_kw, syn_type, syn_func, syn_str, syn_num, syn_comment,
    /// syn_macro, syn_attr, syn_punct, syn_prop, syn_heading, syn_link]` table.
    fn index(self) -> usize {
        match self {
            TokenClass::Keyword => 0,
            TokenClass::Type => 1,
            TokenClass::Function => 2,
            TokenClass::String => 3,
            TokenClass::Number => 4,
            TokenClass::Comment => 5,
            TokenClass::Macro => 6,
            TokenClass::Attribute => 7,
            TokenClass::Punct => 8,
            TokenClass::Property => 9,
            TokenClass::Heading => 10,
            TokenClass::Link => 11,
        }
    }

    /// TextMate scopes probed for this bucket, most preferred first.
    fn probes(self) -> &'static [&'static str] {
        match self {
            TokenClass::Comment => &["comment"],
            TokenClass::String => &["string"],
            TokenClass::Keyword => &["keyword", "storage.type", "storage.modifier"],
            TokenClass::Number => &["constant.numeric", "constant"],
            TokenClass::Type => &[
                "entity.name.type",
                "support.type",
                "entity.name.class",
                "entity.name.struct",
                "entity.name.enum",
                "entity.name.interface",
                "storage.type",
            ],
            TokenClass::Function => &["entity.name.function", "support.function"],
            TokenClass::Property => &[
                "variable.other.property",
                "variable.other.member",
                "support.type.property-name",
                "meta.object-literal.key",
                "variable.other",
                "variable",
            ],
            TokenClass::Attribute => &["entity.other.attribute-name", "entity.name.tag"],
            TokenClass::Macro => &[
                "meta.preprocessor",
                "keyword.control.directive",
                "support.macro",
                "macro",
            ],
            TokenClass::Punct => &["punctuation", "keyword.operator"],
            TokenClass::Heading => &["markup.heading"],
            TokenClass::Link => &["markup.underline.link", "string.other.link"],
        }
    }
}

fn semantic_class(key: &str) -> Option<TokenClass> {
    match key {
        "comment" => Some(TokenClass::Comment),
        "string" => Some(TokenClass::String),
        "keyword" => Some(TokenClass::Keyword),
        "number" => Some(TokenClass::Number),
        "type" | "class" | "struct" | "enum" | "interface" | "typeParameter" | "enumMember" => {
            Some(TokenClass::Type)
        }
        "function" | "method" => Some(TokenClass::Function),
        "property" => Some(TokenClass::Property),
        "decorator" => Some(TokenClass::Attribute),
        "macro" => Some(TokenClass::Macro),
        _ => None,
    }
}

struct Rule {
    selectors: Vec<String>,
    color: Color32,
}

/// Strip JSONC comments and trailing commas, leaving strings untouched.
pub fn strip_jsonc(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_str = false;
    let mut esc = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            out.push(' ');
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Parse `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
pub fn parse_hex(text: &str) -> Option<Color32> {
    let s = text.trim().strip_prefix('#')?;
    if !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let nib = |c: char| c.to_digit(16).unwrap_or(0) as u8;
    let pair = |a: char, b: char| nib(a) * 16 + nib(b);
    let chars: Vec<char> = s.chars().collect();
    match chars.len() {
        3 => Some(Color32::from_rgb(
            pair(chars[0], chars[0]),
            pair(chars[1], chars[1]),
            pair(chars[2], chars[2]),
        )),
        4 => Some(Color32::from_rgba_unmultiplied(
            pair(chars[0], chars[0]),
            pair(chars[1], chars[1]),
            pair(chars[2], chars[2]),
            pair(chars[3], chars[3]),
        )),
        6 => Some(Color32::from_rgb(
            pair(chars[0], chars[1]),
            pair(chars[2], chars[3]),
            pair(chars[4], chars[5]),
        )),
        8 => Some(Color32::from_rgba_unmultiplied(
            pair(chars[0], chars[1]),
            pair(chars[2], chars[3]),
            pair(chars[4], chars[5]),
            pair(chars[6], chars[7]),
        )),
        _ => None,
    }
}

fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

fn is_light_theme(kind: Option<&str>, bg: Option<Color32>) -> bool {
    match kind.map(str::to_ascii_lowercase).as_deref() {
        Some("light") | Some("vs") | Some("hclight") => true,
        Some("dark") | Some("hc") | Some("hcblack") | Some("hcdark") => false,
        _ => bg.is_some_and(|c| theme::luminance(c) > 0.45),
    }
}

/// A rule selector matches a probe when it is the probe itself or a more
/// specific descendant (`comment.line` for `comment`), never a broader parent.
fn scope_score(selector: &str, probe: &str) -> Option<usize> {
    let hit = selector == probe
        || (selector.starts_with(probe) && selector.as_bytes().get(probe.len()) == Some(&b'.'));
    if !hit {
        return None;
    }
    Some(probe.len() * 100 + selector.len())
}

fn token_rules(obj: &serde_json::Map<String, Value>) -> Vec<Rule> {
    let list = match obj.get("tokenColors") {
        Some(Value::Array(list)) => list,
        Some(Value::Object(map)) => match map.get("textMateRules").and_then(|v| v.as_array()) {
            Some(list) => list,
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let mut rules = Vec::new();
    for entry in list {
        let Some(fg) = entry
            .get("settings")
            .and_then(|s| s.get("foreground"))
            .and_then(|v| v.as_str())
            .and_then(parse_hex)
        else {
            continue;
        };
        let mut selectors: Vec<String> = Vec::new();
        let mut push = |s: &str| {
            for part in s.split(',') {
                let part = part.trim().to_ascii_lowercase();
                if !part.is_empty() {
                    selectors.push(part);
                }
            }
        };
        match entry.get("scope") {
            Some(Value::String(s)) => push(s),
            Some(Value::Array(items)) => {
                for item in items {
                    if let Some(s) = item.as_str() {
                        push(s);
                    }
                }
            }
            _ => {}
        }
        if !selectors.is_empty() {
            rules.push(Rule {
                selectors,
                color: fg,
            });
        }
    }
    rules
}

fn resolve_rule(rules: &[Rule], probes: &[&str]) -> Option<Color32> {
    for probe in probes {
        let mut best: Option<(usize, usize, Color32)> = None;
        for (idx, rule) in rules.iter().enumerate() {
            for selector in &rule.selectors {
                let Some(score) = scope_score(selector, probe) else {
                    continue;
                };
                let better = match best {
                    None => true,
                    Some((best_score, best_idx, _)) => {
                        score > best_score || (score == best_score && idx >= best_idx)
                    }
                };
                if better {
                    best = Some((score, idx, rule.color));
                }
            }
        }
        if let Some((_, _, color)) = best {
            return Some(color);
        }
    }
    None
}

/// Semantic token colours, most specific variant first so a bare key wins.
fn semantic_rules(obj: &serde_json::Map<String, Value>) -> Vec<(TokenClass, Color32)> {
    let Some(map) = obj.get("semanticTokenColors").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_by(|a, b| b.0.matches('.').count().cmp(&a.0.matches('.').count()));
    let mut out = Vec::new();
    for (key, value) in entries {
        let color = match value {
            Value::String(s) => parse_hex(s),
            Value::Object(m) => m
                .get("foreground")
                .and_then(|v| v.as_str())
                .and_then(parse_hex),
            _ => None,
        };
        let Some(color) = color else {
            continue;
        };
        let base = key.split('.').next().unwrap_or(key.as_str());
        if let Some(class) = semantic_class(base) {
            out.push((class, color));
        }
    }
    out
}

fn build_theme(obj: &serde_json::Map<String, Value>) -> Theme {
    let colors = obj.get("colors").and_then(|v| v.as_object());
    let get = |key: &str| -> Option<Color32> {
        colors
            .and_then(|m| m.get(key))
            .and_then(|v| v.as_str())
            .and_then(parse_hex)
    };
    let bg_raw = get("editor.background");
    let light = is_light_theme(obj.get("type").and_then(|v| v.as_str()), bg_raw);
    let base = if light { theme::LIGHT } else { theme::DARK };
    let bg = bg_raw.unwrap_or(base.bg);
    let text = get("editor.foreground").unwrap_or(base.text);
    let panel = get("sideBar.background")
        .or_else(|| get("activityBar.background"))
        .or_else(|| get("titleBar.activeBackground"))
        .or_else(|| get("statusBar.background"))
        .unwrap_or(base.panel);
    let panel_soft = get("activityBar.background")
        .or_else(|| get("editorGroupHeader.tabsBackground"))
        .or_else(|| get("sideBar.background"))
        .unwrap_or(base.panel_soft);
    let surface = get("tab.activeBackground")
        .or_else(|| get("editorGroupHeader.tabsBackground"))
        .or_else(|| get("sideBar.background"))
        .unwrap_or(base.surface);
    let surface_hi = get("list.hoverBackground")
        .or_else(|| get("button.secondaryBackground"))
        .or_else(|| get("tab.hoverBackground"))
        .unwrap_or(base.surface_hi);
    let border_soft = get("tab.border")
        .or_else(|| get("editorGroupHeader.tabsBorder"))
        .unwrap_or(base.border_soft);
    let border = get("panel.border")
        .or_else(|| get("sideBar.border"))
        .or_else(|| get("editorGroup.border"))
        .unwrap_or(base.border);
    let border_strong = get("focusBorder")
        .or_else(|| get("contrastBorder"))
        .unwrap_or(base.border_strong);
    let text_dim = get("sideBar.foreground").unwrap_or_else(|| theme::tint_alpha(text, 0.18, bg));
    let text_faint =
        get("descriptionForeground").unwrap_or_else(|| theme::tint_alpha(text, 0.38, bg));
    let text_disabled =
        get("disabledForeground").unwrap_or_else(|| theme::tint_alpha(text, 0.55, bg));
    let accent = get("button.background")
        .or_else(|| get("activityBarBadge.background"))
        .or_else(|| get("focusBorder"))
        .unwrap_or(base.accent);
    let accent_hover = theme::tint_alpha(accent, 0.22, text);
    let accent_pressed = theme::tint_alpha(accent, 0.28, bg);
    let accent_text = if theme::contrast(accent, bg) >= 3.0 {
        accent
    } else {
        theme::tint_alpha(accent, 0.35, text)
    };
    let accent_soft = with_alpha(accent, 0x24);
    let accent_line = with_alpha(accent, 0x8c);
    let selection = get("editor.selectionBackground")
        .or_else(|| get("list.activeSelectionBackground"))
        .unwrap_or(base.selection);
    let line_hl = get("editor.lineHighlightBackground").unwrap_or(base.line_hl);
    let green = get("terminal.ansiGreen").unwrap_or(base.green);
    let red = get("terminal.ansiRed").unwrap_or(base.red);
    let yellow = get("terminal.ansiYellow").unwrap_or(base.yellow);
    let blue = get("terminal.ansiBlue").unwrap_or(base.blue);

    let rules = token_rules(obj);
    let mut syn = [
        base.syn_kw,
        base.syn_type,
        base.syn_func,
        base.syn_str,
        base.syn_num,
        base.syn_comment,
        base.syn_macro,
        base.syn_attr,
        base.syn_punct,
        base.syn_prop,
        base.syn_heading,
        base.syn_link,
    ];
    for class in TokenClass::ALL {
        if let Some(color) = resolve_rule(&rules, class.probes()) {
            syn[class.index()] = color;
        }
    }
    for (class, color) in semantic_rules(obj) {
        syn[class.index()] = color;
    }

    Theme {
        bg,
        panel,
        panel_soft,
        surface,
        surface_hi,
        border_soft,
        border,
        border_strong,
        text,
        text_dim,
        text_faint,
        text_disabled,
        accent,
        accent_hover,
        accent_pressed,
        accent_text,
        accent_soft,
        accent_line,
        selection,
        line_hl,
        green,
        red,
        yellow,
        blue,
        syn_kw: syn[0],
        syn_type: syn[1],
        syn_func: syn[2],
        syn_str: syn[3],
        syn_num: syn[4],
        syn_comment: syn[5],
        syn_macro: syn[6],
        syn_attr: syn[7],
        syn_punct: syn[8],
        syn_prop: syn[9],
        syn_heading: syn[10],
        syn_link: syn[11],
    }
}

/// Parse a VS Code theme JSONC document into its display name and palette.
pub fn parse_theme(jsonc: &str) -> Result<(String, Theme), String> {
    let cleaned = strip_jsonc(jsonc.trim_start_matches('\u{feff}'));
    let value: Value =
        serde_json::from_str(&cleaned).map_err(|e| format!("not valid JSON: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "a theme must be a JSON object".to_string())?;
    if obj.get("colors").and_then(|v| v.as_object()).is_none() && obj.get("tokenColors").is_none() {
        return Err("no colors or tokenColors found in this file".to_string());
    }
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported Theme")
        .to_string();
    Ok((name, build_theme(obj)))
}

/// Lower-case, dash-separated file stem for a theme name.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if out.is_empty() {
        "theme".to_string()
    } else {
        out
    }
}

fn safe_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains('/')
        && !key.contains('\\')
        && !key.contains("..")
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Parse a theme document and copy its JSON into `dir`, one file per theme.
/// Re-importing a theme with the same name replaces the stored copy.
pub fn import_from_str(dir: &Path, raw: &str) -> Result<ImportedTheme, String> {
    let (name, theme) = parse_theme(raw)?;
    let key = slugify(&name);
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create themes folder: {e}"))?;
    std::fs::write(dir.join(format!("{key}.json")), raw)
        .map_err(|e| format!("could not save theme: {e}"))?;
    Ok(ImportedTheme { key, name, theme })
}

/// Import the theme file at `path` into `dir`.
pub fn import_file(dir: &Path, path: &Path) -> Result<ImportedTheme, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    import_from_str(dir, &raw)
}

fn is_theme_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("jsonc"))
}

/// Every readable imported theme in `dir`, sorted by display name.
pub fn list_in(dir: &Path) -> Vec<ImportedTheme> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<ImportedTheme> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_theme_file(path))
        .filter_map(|path| {
            let key = path.file_stem()?.to_string_lossy().to_string();
            let raw = std::fs::read_to_string(&path).ok()?;
            let (name, theme) = parse_theme(&raw).ok()?;
            Some(ImportedTheme { key, name, theme })
        })
        .collect();
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    out
}

/// Load one stored theme by its file stem.
pub fn load_in(dir: &Path, key: &str) -> Option<ImportedTheme> {
    if !safe_key(key) {
        return None;
    }
    for ext in ["json", "jsonc"] {
        let path = dir.join(format!("{key}.{ext}"));
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Ok((name, theme)) = parse_theme(&raw) {
            return Some(ImportedTheme {
                key: key.to_string(),
                name,
                theme,
            });
        }
    }
    None
}

/// Delete a stored theme; true when at least one file was removed.
pub fn remove_in(dir: &Path, key: &str) -> bool {
    if !safe_key(key) {
        return false;
    }
    let mut removed = false;
    for ext in ["json", "jsonc"] {
        let path = dir.join(format!("{key}.{ext}"));
        if path.is_file() && std::fs::remove_file(&path).is_ok() {
            removed = true;
        }
    }
    removed
}

/// The app's import folder (`<config>/themes`).
pub fn themes_dir() -> PathBuf {
    Settings::themes_dir()
}

/// Imported themes available to the settings view and the palette.
pub fn list() -> Vec<ImportedTheme> {
    list_in(&themes_dir())
}

/// Activate `key`'s imported theme, or the built-in palette when it is absent
/// or no longer readable.
pub fn apply_choice(key: Option<&str>) {
    match key
        .filter(|k| !k.is_empty())
        .and_then(|k| load_in(&themes_dir(), k))
    {
        Some(imported) => theme::set_custom(imported.theme, &imported.name),
        None => theme::clear_custom(),
    }
}
