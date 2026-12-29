//! Link detection shared by terminal output, the tests panel and the agent
//! transcript: HTTP(S) URLs plus file references with optional `:line[:col]`.

use std::ops::Range;
use std::path::{Path, PathBuf};

use egui::{pos2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui};

use crate::theme::Theme;

/// What a detected link points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    File {
        path: String,
        line: Option<usize>,
        col: Option<usize>,
    },
}

/// One link inside a text, addressed by byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub start: usize,
    pub end: usize,
    pub target: LinkTarget,
}

/// One link inside laid-out text, addressed by character offsets (what an
/// egui galley uses for its rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharLink {
    pub chars: Range<usize>,
    pub target: LinkTarget,
}

/// What a click on a link should do once its path has been resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAction {
    OpenUrl(String),
    OpenFile {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
}

const KNOWN_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "jsonc", "toml", "yaml", "yml", "md",
    "mdx", "py", "pyi", "go", "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "cs", "java", "kt", "kts",
    "scala", "rb", "php", "lua", "pl", "swift", "m", "mm", "dart", "html", "htm", "css", "scss",
    "sass", "less", "xml", "svg", "sql", "sh", "bash", "zsh", "fish", "ps1", "bat", "cmd", "ini",
    "cfg", "conf", "env", "lock", "txt", "log", "csv", "tsv", "vue", "svelte", "astro", "zig",
    "nim", "ex", "exs", "erl", "hrl", "hs", "ml", "mli", "fs", "fsx", "clj", "cljs", "lisp", "scm",
    "rkt", "jl", "r", "tex", "diff", "patch", "proto", "graphql", "gql", "tf", "hcl", "nix", "v",
    "sv", "vhd", "vhdl", "asm", "s", "f90", "pas", "groovy", "gradle", "blade", "prisma",
];

const KNOWN_NAMES: &[&str] = &[
    "makefile",
    "dockerfile",
    "cmakelists.txt",
    "cargo.toml",
    "cargo.lock",
    ".gitignore",
    ".gitattributes",
    ".env",
    "readme",
    "license",
    "justfile",
    "gemfile",
    "rakefile",
    "procfile",
    "tsconfig.json",
    "package.json",
];

/// Find every URL and file reference in `text`, as byte ranges.
pub fn detect(text: &str) -> Vec<LinkSpan> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        let boundary = match text[..i].chars().next_back() {
            None => true,
            Some(prev) => !(prev.is_alphanumeric() || matches!(prev, '_' | '/' | '\\' | '.' | '-')),
        };
        if boundary {
            if let Some((len, target)) = match_url(&text[i..]) {
                out.push(LinkSpan {
                    start: i,
                    end: i + len,
                    target,
                });
                i += len;
                continue;
            }
            if let Some((len, target)) = match_file(&text[i..]) {
                out.push(LinkSpan {
                    start: i,
                    end: i + len,
                    target,
                });
                i += len;
                continue;
            }
        }
        i += ch.len_utf8();
    }
    out
}

/// Find every link in `text` as character ranges, for galley interaction.
pub fn detect_chars(text: &str) -> Vec<CharLink> {
    detect(text)
        .into_iter()
        .map(|span| CharLink {
            chars: text[..span.start].chars().count()..text[..span.end].chars().count(),
            target: span.target,
        })
        .collect()
}

/// Resolve a clicked target against candidate base folders (first match wins).
pub fn resolve_target(target: &LinkTarget, bases: &[&Path]) -> LinkAction {
    match target {
        LinkTarget::Url(url) => LinkAction::OpenUrl(url.clone()),
        LinkTarget::File { path, line, col } => {
            let native = if std::path::MAIN_SEPARATOR == '/' {
                path.replace('\\', "/")
            } else {
                path.replace('/', "\\")
            };
            let resolved = if is_absolute_path(path) {
                PathBuf::from(native)
            } else {
                bases
                    .iter()
                    .map(|base| base.join(&native))
                    .find(|candidate| candidate.exists())
                    .or_else(|| bases.first().map(|base| base.join(&native)))
                    .unwrap_or_else(|| PathBuf::from(native))
            };
            LinkAction::OpenFile {
                path: resolved,
                line: *line,
                col: *col,
            }
        }
    }
}

/// Build a text layout job where links take `link_color`.
pub fn linkified_job(
    text: &str,
    base: egui::TextFormat,
    link_color: Color32,
    wrap_width: f32,
) -> (egui::text::LayoutJob, Vec<CharLink>) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width.max(40.0);
    let spans = detect(text);
    let mut links = Vec::with_capacity(spans.len());
    let mut cursor = 0usize;
    let mut chars_so_far = 0usize;
    for span in spans {
        if span.start > cursor {
            let piece = &text[cursor..span.start];
            chars_so_far += piece.chars().count();
            job.append(piece, 0.0, base.clone());
        }
        let piece = &text[span.start..span.end];
        let count = piece.chars().count();
        let mut format = base.clone();
        format.color = link_color;
        job.append(piece, 0.0, format);
        links.push(CharLink {
            chars: chars_so_far..chars_so_far + count,
            target: span.target,
        });
        chars_so_far += count;
        cursor = span.end;
    }
    if cursor < text.len() {
        job.append(&text[cursor..], 0.0, base);
    }
    (job, links)
}

/// Screen rectangles (grouped per link, then per wrapped row) that a laid-out
/// galley covers for each link.
pub fn link_rects(
    galley: &egui::epaint::text::Galley,
    origin: Pos2,
    links: &[CharLink],
) -> Vec<Vec<Rect>> {
    let mut out: Vec<Vec<Rect>> = vec![Vec::new(); links.len()];
    let mut char_idx = 0usize;
    for row in &galley.rows {
        let y0 = origin.y + row.pos.y;
        let y1 = y0 + row.size.y;
        let mut row_slot: Vec<Option<usize>> = vec![None; links.len()];
        for glyph in &row.glyphs {
            if let Some(li) = links.iter().position(|l| l.chars.contains(&char_idx)) {
                let x0 = origin.x + row.pos.x + glyph.pos.x;
                let x1 = x0 + glyph.advance_width;
                if let Some(slot) = row_slot[li] {
                    let rect = &mut out[li][slot];
                    rect.min.x = rect.min.x.min(x0);
                    rect.max.x = rect.max.x.max(x1);
                } else {
                    out[li].push(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)));
                    row_slot[li] = Some(out[li].len() - 1);
                }
            }
            char_idx += 1;
        }
        if row.ends_with_newline {
            char_idx += 1;
        }
    }
    out
}

/// Make the links in an already painted galley clickable. Returns the clicked
/// target, if any; hovered links get a pointing hand and an accent underline.
pub fn overlay_links(
    ui: &mut Ui,
    origin: Pos2,
    galley: &egui::epaint::text::Galley,
    links: &[CharLink],
    theme: &Theme,
    salt: &str,
) -> Option<LinkTarget> {
    if links.is_empty() {
        return None;
    }
    let rects = link_rects(galley, origin, links);
    let mut clicked = None;
    for (i, segments) in rects.iter().enumerate() {
        for (j, rect) in segments.iter().enumerate() {
            if rect.width() <= 0.0 {
                continue;
            }
            let hit = rect.expand2(egui::vec2(0.0, 1.0));
            let id = egui::Id::unique((
                "oxi-link",
                salt,
                rect.min.x.to_bits(),
                rect.min.y.to_bits(),
                i,
                j,
            ));
            let resp = ui.interact(hit, id, Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom() + 1.0,
                    Stroke::new(1.0, theme.accent),
                );
            }
            if resp.clicked() {
                clicked = Some(links[i].target.clone());
            }
        }
    }
    clicked
}

fn match_url(s: &str) -> Option<(usize, LinkTarget)> {
    let bytes = s.as_bytes();
    let scheme_len = if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        8
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        7
    } else {
        return None;
    };
    let mut end = 0usize;
    for (i, ch) in s.char_indices() {
        if ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '|')
        {
            break;
        }
        end = i + ch.len_utf8();
    }
    if end <= scheme_len {
        return None;
    }
    let trimmed = trim_url(&s[..end]);
    if trimmed.len() <= scheme_len {
        return None;
    }
    Some((trimmed.len(), LinkTarget::Url(trimmed.to_string())))
}

fn trim_url(raw: &str) -> &str {
    let mut end = raw.len();
    loop {
        let Some(last) = raw[..end].chars().next_back() else {
            break;
        };
        match last {
            c if ".,;:!?'\"".contains(c) => end -= c.len_utf8(),
            ')' if has_unbalanced(raw[..end].chars(), '(', ')') => end -= 1,
            ']' if has_unbalanced(raw[..end].chars(), '[', ']') => end -= 1,
            '}' if has_unbalanced(raw[..end].chars(), '{', '}') => end -= 1,
            _ => break,
        }
    }
    &raw[..end]
}

fn has_unbalanced(chars: impl Iterator<Item = char>, open: char, close: char) -> bool {
    let mut depth = 0i32;
    for ch in chars {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
        }
    }
    depth < 0
}

fn match_file(s: &str) -> Option<(usize, LinkTarget)> {
    let mut end = 0usize;
    for (i, ch) in s.char_indices() {
        if is_path_char(ch) {
            end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    let mut token = &s[..end];
    while let Some(last) = token.chars().next_back() {
        if matches!(last, '.' | ':' | ';' | ',' | '!' | '?') {
            token = &token[..token.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    if token.is_empty() {
        return None;
    }
    let (path, line, col) = parse_file_ref(token)?;
    Some((token.len(), LinkTarget::File { path, line, col }))
}

fn is_path_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '/' | '\\' | ':' | '~')
}

fn parse_file_ref(token: &str) -> Option<(String, Option<usize>, Option<usize>)> {
    if token.is_empty() || token.contains("://") {
        return None;
    }
    let mut nums: Vec<usize> = Vec::new();
    let mut head_end = token.len();
    while nums.len() < 2 {
        let Some(pos) = token[..head_end].rfind(':') else {
            break;
        };
        let digits = &token[pos + 1..head_end];
        if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        let before = &token[..pos];
        if before.len() == 1 && before.as_bytes()[0].is_ascii_alphabetic() {
            break;
        }
        nums.push(digits.parse::<usize>().ok()?);
        head_end = pos;
    }
    let path = &token[..head_end];
    let (line, col) = match nums.as_slice() {
        [] => (None, None),
        [l] => (Some(*l), None),
        [c, l, ..] => (Some(*l), Some(*c)),
    };
    if path.is_empty() || !valid_path_shape(path, line.is_some()) {
        return None;
    }
    Some((path.to_string(), line, col))
}

/// True for `/abs`, `\\unc`, `C:\drive` style paths.
pub fn is_absolute_path(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with("\\\\") {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn valid_path_shape(path: &str, has_line: bool) -> bool {
    if path.contains("://") {
        return false;
    }
    let drive =
        path.len() >= 2 && path.as_bytes()[0].is_ascii_alphabetic() && path.as_bytes()[1] == b':';
    let after_drive = if drive { &path[2..] } else { path };
    if after_drive.contains(':') {
        return false;
    }
    if path.ends_with('/') || path.ends_with('\\') {
        return false;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    let has_sep = path.contains('/') || path.contains('\\');
    let prefixed = path.starts_with("./")
        || path.starts_with("../")
        || path.starts_with("~/")
        || path.starts_with('/')
        || path.starts_with("\\\\")
        || drive;
    let known_name = is_known_filename(name);
    if prefixed || has_sep {
        has_any_extension(name) || has_line || known_name
    } else {
        known_name || has_known_extension(name) || (has_line && has_any_extension(name))
    }
}

fn is_known_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    KNOWN_NAMES.contains(&lower.as_str())
}

fn has_known_extension(name: &str) -> bool {
    match extension(name) {
        Some(ext) => KNOWN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()),
        None => false,
    }
}

fn has_any_extension(name: &str) -> bool {
    extension(name).is_some()
}

fn extension(name: &str) -> Option<&str> {
    let dot = name.rfind('.')?;
    let stem = &name[..dot];
    let ext = &name[dot + 1..];
    if stem.is_empty()
        || ext.is_empty()
        || ext.len() > 8
        || !ext.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    Some(ext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn targets(text: &str) -> Vec<LinkTarget> {
        detect(text).into_iter().map(|s| s.target).collect()
    }

    fn file(path: &str, line: Option<usize>, col: Option<usize>) -> LinkTarget {
        LinkTarget::File {
            path: path.to_string(),
            line,
            col,
        }
    }

    fn url(u: &str) -> LinkTarget {
        LinkTarget::Url(u.to_string())
    }

    #[test]
    fn detects_http_and_https_urls() {
        assert_eq!(
            targets("open https://example.com/docs?a=1#top now"),
            vec![url("https://example.com/docs?a=1#top")]
        );
        assert_eq!(
            targets("http://localhost:3000/api"),
            vec![url("http://localhost:3000/api")]
        );
    }

    #[test]
    fn url_trims_trailing_punctuation_and_keeps_balanced_parens() {
        assert_eq!(
            targets("See https://example.com/page."),
            vec![url("https://example.com/page")]
        );
        assert_eq!(
            targets("(https://example.com/page)"),
            vec![url("https://example.com/page")]
        );
        assert_eq!(
            targets("https://en.wikipedia.org/wiki/Rust_(programming_language)"),
            vec![url(
                "https://en.wikipedia.org/wiki/Rust_(programming_language)"
            )]
        );
        assert_eq!(
            targets("go to https://example.com/a, or https://example.com/b!"),
            vec![url("https://example.com/a"), url("https://example.com/b")]
        );
    }

    #[test]
    fn detects_relative_and_absolute_paths_with_line_and_col() {
        assert_eq!(
            targets("at src/main.rs:42:7: error"),
            vec![file("src/main.rs", Some(42), Some(7))]
        );
        assert_eq!(
            targets("see ./foo/bar.ts:5"),
            vec![file("./foo/bar.ts", Some(5), None)]
        );
        assert_eq!(
            targets("/usr/src/app.py:10"),
            vec![file("/usr/src/app.py", Some(10), None)]
        );
        assert_eq!(
            targets("src/ui/sidebar.rs"),
            vec![file("src/ui/sidebar.rs", None, None)]
        );
    }

    #[test]
    fn detects_windows_paths() {
        assert_eq!(
            targets(r"failed in C:\path\file.rs:10:3 here"),
            vec![file(r"C:\path\file.rs", Some(10), Some(3))]
        );
        assert_eq!(
            targets(r"open C:/Users/me/project/src/app.rs:120"),
            vec![file("C:/Users/me/project/src/app.rs", Some(120), None)]
        );
        assert_eq!(
            targets(r"watch \\server\share\notes.md"),
            vec![file(r"\\server\share\notes.md", None, None)]
        );
    }

    #[test]
    fn paths_with_trailing_punctuation_or_quotes_are_trimmed() {
        assert_eq!(
            targets("(see 'src/app.rs:120')."),
            vec![file("src/app.rs", Some(120), None)]
        );
        assert_eq!(
            targets("error in src/lib.rs:12, next"),
            vec![file("src/lib.rs", Some(12), None)]
        );
    }

    #[test]
    fn leaves_non_links_alone() {
        for text in [
            "plain prose with no links",
            "the time is 12:30 sharp",
            "std::vector<int> and std::string",
            "version 0.1.25 shipped",
            "e.g. this and/or that",
            "I/O and TCP/IP",
            "http:// not a url",
            "a.b",
        ] {
            assert!(
                detect(text).is_empty(),
                "{text:?} should have no links: {:?}",
                detect(text)
            );
        }
    }

    #[test]
    fn urls_do_not_fall_through_to_file_detection() {
        let found = detect("https://github.com/slickmagic19/OxiCode/blob/main/src/app.rs#L10");
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].target,
            url("https://github.com/slickmagic19/OxiCode/blob/main/src/app.rs#L10")
        );
    }

    #[test]
    fn char_links_use_character_offsets() {
        let links = detect_chars("é src/app.rs:7 ok");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].chars, 2..14);
    }

    #[test]
    fn resolves_relative_paths_against_bases() {
        let dir = std::env::temp_dir().join("oxi-links-resolve");
        let _ = std::fs::create_dir_all(dir.join("src"));
        let target = std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        let _ = target;
        let action = resolve_target(
            &file("src/main.rs", Some(3), None),
            &[Path::new("/definitely/not/here"), dir.as_path()],
        );
        match action {
            LinkAction::OpenFile { path, line, col } => {
                assert_eq!(path, dir.join("src/main.rs"));
                assert_eq!(line, Some(3));
                assert_eq!(col, None);
            }
            other => panic!("unexpected action: {other:?}"),
        }
        match resolve_target(&url("https://example.com"), &[]) {
            LinkAction::OpenUrl(u) => assert_eq!(u, "https://example.com"),
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn absolute_paths_are_kept_verbatim() {
        assert!(is_absolute_path("/tmp/a.rs"));
        assert!(is_absolute_path(r"C:\temp\a.rs"));
        assert!(is_absolute_path("C:/temp/a.rs"));
        assert!(!is_absolute_path("src/a.rs"));
        assert!(!is_absolute_path("./a.rs"));
    }
}
