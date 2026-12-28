//! Workspace-wide symbol index behind go-to-definition, find-references and
//! the breadcrumb trail. The index is a pure in-memory cache of per-file
//! outlines extracted by the existing `palette::file_outline_for` parsers, so
//! it can be rebuilt or patched for one file whenever the workspace changes.

use crate::lang::{self, Lang};
use crate::ui::palette::{self, OutlineSymbol, SymbolKind};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Files larger than this are treated as data, not source.
pub const MAX_FILE_BYTES: u64 = 400_000;
/// Upper bound on files walked for one index build.
pub const MAX_FILES: usize = 6_000;
/// Upper bound on symbols kept across the workspace.
pub const MAX_SYMBOLS: usize = 60_000;
/// Upper bound on references collected for one query.
pub const MAX_REFERENCES: usize = 500;

const SKIP_DIRS: &[&str] = &[
    "target",
    "node_modules",
    ".git",
    "dist",
    "build",
    ".next",
    ".cache",
    "vendor",
    "coverage",
    "__pycache__",
    ".idea",
    ".vscode",
    "out",
];

/// One symbol in one file: name, kind and 1-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolEntry {
    pub name: String,
    pub kind: SymbolKind,
    pub line: usize,
}

/// The symbols extracted from one workspace-relative source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSymbols {
    pub rel: String,
    pub lang: Lang,
    pub symbols: Vec<SymbolEntry>,
}

/// Where a symbol is defined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub kind: SymbolKind,
    /// Workspace-relative path, or the file's own path string for same-file
    /// lookups against an unsaved buffer.
    pub rel: String,
    /// 1-based line.
    pub line: usize,
}

/// One word-boundary usage of an identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub rel: String,
    /// 1-based line.
    pub line: usize,
    /// 0-based char column.
    pub col: usize,
    pub snippet: String,
}

/// In-memory cache of workspace symbols keyed by workspace-relative path.
#[derive(Clone, Debug, Default)]
pub struct SymbolIndex {
    files: BTreeMap<String, FileSymbols>,
    total: usize,
    /// Files skipped because they are not source, binary or too large.
    skipped: usize,
}

impl SymbolIndex {
    /// Walk `root`, reading every source file that is small enough and
    /// extracting its outline.
    pub fn build(root: &Path) -> Self {
        let mut index = SymbolIndex::default();
        for rel in walk_source_files(root, MAX_FILES) {
            if index.total >= MAX_SYMBOLS {
                break;
            }
            let path = root.join(&rel);
            let Some(text) = read_source_text(&path) else {
                index.skipped += 1;
                continue;
            };
            index.insert_text(&rel, &text);
        }
        index
    }

    /// Build the cache across several workspace roots, skipping paths matched
    /// by the exclude patterns. Files under the first root keep relative keys;
    /// later roots use their absolute path as the key.
    pub fn build_roots(roots: &[PathBuf], excludes: &[String]) -> Self {
        let mut index = SymbolIndex::default();
        for (i, root) in roots.iter().enumerate() {
            for rel in walk_source_files(root, MAX_FILES) {
                if index.total >= MAX_SYMBOLS {
                    break;
                }
                if crate::fs_ops::is_excluded(&rel, false, excludes) {
                    continue;
                }
                let path = root.join(&rel);
                let Some(text) = read_source_text(&path) else {
                    index.skipped += 1;
                    continue;
                };
                let key = if i == 0 {
                    rel
                } else {
                    path.to_string_lossy().replace('\\', "/")
                };
                index.insert_text(&key, &text);
            }
        }
        index
    }

    /// Rebuild the cache from disk (workspace change or explicit refresh).
    pub fn refresh(&mut self, root: &Path) {
        *self = Self::build(root);
    }

    /// Replace one file's symbols from its current text, e.g. after a save or
    /// while checking an unsaved buffer.
    pub fn update_file_text(&mut self, rel: &str, text: &str) {
        self.insert_text(rel, text);
    }

    /// Re-read one workspace-relative file; removes its symbols if the file
    /// vanished or became unreadable.
    pub fn refresh_file(&mut self, root: &Path, rel: &str) {
        let path = root.join(rel);
        match read_source_text(&path) {
            Some(text) => self.insert_text(rel, &text),
            None => {
                if let Some(old) = self.files.remove(rel) {
                    self.total = self.total.saturating_sub(old.symbols.len());
                }
            }
        }
    }

    fn insert_text(&mut self, rel: &str, text: &str) {
        let path = Path::new(rel);
        let lang = lang::detect(path);
        let lines: Vec<&str> = text.lines().collect();
        let outline = palette::file_outline_for(path, &lines);
        let symbols: Vec<SymbolEntry> = outline
            .into_iter()
            .map(|sym| SymbolEntry {
                name: sym.name,
                kind: sym.kind,
                line: sym.line,
            })
            .collect();
        if let Some(old) = self.files.remove(rel) {
            self.total = self.total.saturating_sub(old.symbols.len());
        }
        if self.total + symbols.len() > MAX_SYMBOLS {
            return;
        }
        self.total += symbols.len();
        self.files.insert(
            rel.to_string(),
            FileSymbols {
                rel: rel.to_string(),
                lang,
                symbols,
            },
        );
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn symbol_count(&self) -> usize {
        self.total
    }

    pub fn skipped(&self) -> usize {
        self.skipped
    }

    pub fn files(&self) -> impl Iterator<Item = &FileSymbols> {
        self.files.values()
    }

    pub fn symbols_in(&self, rel: &str) -> &[SymbolEntry] {
        self.files
            .get(rel)
            .map(|f| f.symbols.as_slice())
            .unwrap_or(&[])
    }

    /// Flattened `(name, rel, line)` rows for the workspace symbol palette.
    pub fn workspace_symbols(&self) -> Vec<(String, String, usize)> {
        let mut out: Vec<(String, String, usize)> = Vec::new();
        for file in self.files.values() {
            for sym in &file.symbols {
                out.push((sym.name.clone(), file.rel.clone(), sym.line));
            }
        }
        out.sort_by_key(|(name, rel, line)| (name.to_lowercase(), rel.clone(), *line));
        out
    }

    /// Every definition of `name` across the workspace, ranked: same file
    /// first, then same language, then nearest path (shared directory prefix),
    /// then shortest path and line.
    pub fn definitions(
        &self,
        name: &str,
        current_rel: Option<&str>,
        current_lang: Lang,
    ) -> Vec<Definition> {
        let mut hits: Vec<(Definition, bool)> = Vec::new();
        for file in self.files.values() {
            let same_lang = file.lang == current_lang;
            for sym in &file.symbols {
                if sym.name != name {
                    continue;
                }
                hits.push((
                    Definition {
                        name: sym.name.clone(),
                        kind: sym.kind,
                        rel: file.rel.clone(),
                        line: sym.line,
                    },
                    same_lang,
                ));
            }
        }
        let current = current_rel.unwrap_or("");
        hits.sort_by(|(a, a_lang), (b, b_lang)| {
            rank_key(a, current, *a_lang).cmp(&rank_key(b, current, *b_lang))
        });
        hits.into_iter().map(|(def, _)| def).collect()
    }

    /// The best definition for `name`, or `None` when nothing matches.
    pub fn find_definition(
        &self,
        name: &str,
        current_rel: Option<&str>,
        current_lang: Lang,
    ) -> Option<Definition> {
        self.definitions(name, current_rel, current_lang)
            .into_iter()
            .next()
    }
}

/// Sort key for definition candidates: 0 beats 1. Same language (0) comes
/// before path proximity, which prefers more shared leading path components.
fn rank_key(
    def: &Definition,
    current_rel: &str,
    same_lang: bool,
) -> (bool, bool, usize, usize, String, usize) {
    let same_file = !current_rel.is_empty() && def.rel == current_rel;
    let shared = if current_rel.is_empty() {
        0
    } else {
        current_rel
            .split('/')
            .zip(def.rel.split('/'))
            .take_while(|(a, b)| a == b)
            .count()
    };
    (
        !same_file,
        !same_lang,
        usize::MAX - shared.min(usize::MAX - 1),
        def.rel.len(),
        def.rel.clone(),
        def.line,
    )
}

/// Look up `name` in a buffer's own lines (unsaved text included). Returns
/// the first outline symbol with that exact name.
pub fn definition_in_lines(path: Option<&Path>, lines: &[&str], name: &str) -> Option<Definition> {
    let outline = match path {
        Some(path) => palette::file_outline_for(path, lines),
        None => palette::file_outline(lines),
    };
    outline
        .into_iter()
        .find(|sym| sym.name == name)
        .map(|sym| Definition {
            name: sym.name,
            kind: sym.kind,
            rel: path
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default(),
            line: sym.line,
        })
}

/// Outline entries that enclose a 1-based line, outermost to innermost.
/// Depth and source order drive the stack: each symbol pops back to its own
/// depth before pushing, and the deepest stack reached at or before `line`
/// is what contains it.
pub fn enclosing_symbols(outline: &[OutlineSymbol], line: usize) -> Vec<OutlineSymbol> {
    let mut stack: Vec<OutlineSymbol> = Vec::new();
    let mut best: Vec<OutlineSymbol> = Vec::new();
    for sym in outline {
        if sym.line > line {
            continue;
        }
        let depth = sym.depth.min(stack.len());
        stack.truncate(depth);
        stack.push(sym.clone());
        best = stack.clone();
    }
    best
}

/// The identifier token under a 0-based char column on `line`.
pub fn word_at(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let mut start = col.min(chars.len());
    if start == chars.len() && start > 0 {
        start -= 1;
    }
    while start > 0 && is_ident_char(chars[start - 1]) {
        start -= 1;
    }
    if !is_ident_char(*chars.get(start)?) {
        return None;
    }
    let mut end = start;
    while end < chars.len() && is_ident_char(chars[end]) {
        end += 1;
    }
    let word: String = chars[start..end].iter().collect();
    if word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(word)
}

/// Characters that continue an identifier for boundary checks.
pub fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_boundary(prev: Option<char>, next: Option<char>) -> bool {
    !prev.is_some_and(is_ident_char) && !next.is_some_and(is_ident_char)
}

fn snippet_of(line: &str) -> String {
    let trimmed = line.trim();
    const MAX_CHARS: usize = 140;
    if trimmed.chars().count() <= MAX_CHARS {
        return trimmed.to_string();
    }
    let head: String = trimmed.chars().take(MAX_CHARS).collect();
    format!("{head}…")
}

/// Append every word-boundary occurrence of `name` in `text` to `out`.
/// Returns how many were added.
pub fn references_in_text(rel: &str, name: &str, text: &str, out: &mut Vec<Reference>) -> usize {
    if name.is_empty() {
        return 0;
    }
    let mut added = 0;
    for (idx, line) in text.lines().enumerate() {
        let mut from = 0usize;
        while let Some(pos) = line[from..].find(name) {
            let at = from + pos;
            let before = line[..at].chars().next_back();
            let after = line[at + name.len()..].chars().next();
            if is_boundary(before, after) {
                let col = line[..at].chars().count();
                out.push(Reference {
                    rel: rel.to_string(),
                    line: idx + 1,
                    col,
                    snippet: snippet_of(line),
                });
                added += 1;
            }
            from = at + name.len();
            if from >= line.len() {
                break;
            }
            // Advance by one char so overlapping candidates cannot loop.
            if !line.is_char_boundary(from) {
                from += line[from..]
                    .chars()
                    .next()
                    .map(|c| c.len_utf8())
                    .unwrap_or(1);
            }
        }
    }
    added
}

/// Collect word-boundary references to `name` across every indexed source
/// file under `root`, stopping at `limit`.
pub fn collect_references(root: &Path, name: &str, limit: usize) -> Vec<Reference> {
    let mut out = Vec::new();
    if name.is_empty() || limit == 0 {
        return out;
    }
    for rel in walk_source_files(root, MAX_FILES) {
        if out.len() >= limit {
            break;
        }
        let path = root.join(&rel);
        let Some(text) = read_source_text(&path) else {
            continue;
        };
        references_in_text(&rel, name, &text, &mut out);
        if out.len() > limit {
            out.truncate(limit);
        }
    }
    out
}

/// Whether a path looks like a source file we index: known language, not plain
/// text.
pub fn is_source_file(path: &Path) -> bool {
    !matches!(lang::detect(path), Lang::Plain)
}

fn is_skipped_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(name))
}

/// Walk `root` for indexable source files, workspace-relative, sorted.
pub fn walk_source_files(root: &Path, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if out.len() >= max {
            break;
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in read.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            let Ok(ft) = item.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let path = item.path();
            if ft.is_dir() {
                if !is_skipped_dir(&name) {
                    stack.push(path);
                }
            } else if ft.is_file() {
                if !is_source_file(&path) {
                    continue;
                }
                let Ok(meta) = item.metadata() else { continue };
                if meta.len() == 0 || meta.len() > MAX_FILE_BYTES {
                    continue;
                }
                if let Ok(rel) = path.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
                if out.len() >= max {
                    break;
                }
            }
        }
    }
    out.sort_by_key(|a| a.to_lowercase());
    out
}

/// Read a file as UTF-8 source, rejecting binary content and oversized files.
pub fn read_source_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let probe = &bytes[..bytes.len().min(8192)];
    if probe.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxicode-symbols-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    #[test]
    fn index_extracts_symbols_and_skips_noise() {
        let root = temp_root("index");
        write(
            &root,
            "src/main.rs",
            "fn helper() {}\nstruct Thing;\nfn main() {\n    helper();\n}\n",
        );
        write(&root, "src/util.ts", "export function helperTs() {}\n");
        write(&root, "target/debug/gen.rs", "fn ignored() {}\n");
        write(
            &root,
            "node_modules/pkg/index.js",
            "function ignoredToo() {}\n",
        );
        write(&root, "README.md", "# Title\n\n## Section\n");
        write(&root, "src/blob.rs", "fn binary() {}\0garbage");
        let big = format!("fn big() {{}}\n{}", "// filler\n".repeat(60_000));
        write(&root, "src/big.rs", &big);

        let index = SymbolIndex::build(&root);
        let files: Vec<&str> = index.files().map(|f| f.rel.as_str()).collect();
        assert!(files.contains(&"src/main.rs"));
        assert!(files.contains(&"src/util.ts"));
        assert!(files.contains(&"README.md"));
        assert!(!files.iter().any(|f| f.starts_with("target/")));
        assert!(!files.iter().any(|f| f.starts_with("node_modules/")));
        assert!(!files.contains(&"src/blob.rs"), "binary skipped");
        assert!(!files.contains(&"src/big.rs"), "oversized skipped");

        let main: Vec<&str> = index
            .symbols_in("src/main.rs")
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert!(main.contains(&"helper"));
        assert!(main.contains(&"Thing"));
        assert!(main.contains(&"main"));
        assert!(index.skipped() >= 1);
    }

    #[test]
    fn refresh_picks_up_edits_and_deleted_files() {
        let root = temp_root("refresh");
        write(&root, "a.rs", "fn old_name() {}\n");
        let mut index = SymbolIndex::build(&root);
        assert_eq!(index.symbol_count(), 1);

        index.update_file_text("a.rs", "fn new_name() {}\nfn second() {}\n");
        assert_eq!(index.symbol_count(), 2);
        let names: Vec<&str> = index
            .symbols_in("a.rs")
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, vec!["new_name", "second"]);

        write(&root, "a.rs", "fn third() {}\n");
        index.refresh_file(&root, "a.rs");
        assert_eq!(index.symbols_in("a.rs")[0].name, "third");
        fs::remove_file(root.join("a.rs")).unwrap();
        index.refresh_file(&root, "a.rs");
        assert!(index.symbols_in("a.rs").is_empty());
    }

    #[test]
    fn definitions_prefer_same_file_then_language_then_near_path() {
        let root = temp_root("defs");
        write(&root, "src/render/view.rs", "fn draw() {}\n");
        write(&root, "src/render.py", "def draw():\n    pass\n");
        write(&root, "src/ui/helper.rs", "fn draw() {}\n");
        write(&root, "src/core/mod.rs", "fn draw() {}\n");
        write(&root, "lib/other.ts", "export function draw() {}\n");
        let index = SymbolIndex::build(&root);

        let best = index
            .find_definition("draw", Some("src/render/view.rs"), Lang::Rust)
            .unwrap();
        assert_eq!(best.rel, "src/render/view.rs", "same file wins");

        let best = index
            .find_definition("draw", Some("src/ui/other.rs"), Lang::Rust)
            .unwrap();
        assert_eq!(best.rel, "src/ui/helper.rs", "same language + nearest path");

        let best = index
            .find_definition("draw", Some("lib/other.ts"), Lang::TypeScript)
            .unwrap();
        assert_eq!(best.rel, "lib/other.ts", "same file wins for TS");

        let best = index
            .find_definition("draw", Some("src/ui/view.tsx"), Lang::Tsx)
            .unwrap();
        assert_eq!(
            best.rel, "src/ui/helper.rs",
            "nearest path among no same-language match"
        );
        assert!(index.find_definition("missing", None, Lang::Rust).is_none());
    }

    #[test]
    fn same_file_definition_uses_live_lines() {
        let path = Path::new("src/live.rs");
        let lines = ["fn alpha() {}", "fn beta() {", "    alpha();", "}"];
        let def = definition_in_lines(Some(path), &lines, "alpha").unwrap();
        assert_eq!(def.line, 1);
        assert_eq!(def.kind, SymbolKind::Function);
        assert!(definition_in_lines(Some(path), &lines, "gamma").is_none());
    }

    #[test]
    fn references_match_word_boundaries_only() {
        let text = "fn draw() {}\nlet redraw = draw();\n// draw_extra and draw\n";
        let mut refs = Vec::new();
        references_in_text("src/a.rs", "draw", text, &mut refs);
        let lines: Vec<(usize, usize)> = refs.iter().map(|r| (r.line, r.col)).collect();
        assert_eq!(lines, vec![(1, 3), (2, 13), (3, 18)]);
        assert!(refs[0].snippet.starts_with("fn draw"));
        assert_eq!(references_in_text("a.rs", "", text, &mut refs), 0);
    }

    #[test]
    fn collect_references_scans_workspace_sources() {
        let root = temp_root("refs");
        write(
            &root,
            "src/a.rs",
            "fn target() {}\nfn caller() { target(); }\n",
        );
        write(&root, "src/b.ts", "target(); // target\n");
        write(&root, "notes.txt", "target in plain text\n");
        write(&root, "target/gen.rs", "fn x() { target(); }\n");
        let refs = collect_references(&root, "target", 50);
        assert!(refs.iter().any(|r| r.rel == "src/a.rs" && r.line == 1));
        assert!(refs.iter().any(|r| r.rel == "src/a.rs" && r.line == 2));
        assert!(refs.iter().any(|r| r.rel == "src/b.ts" && r.line == 1));
        assert!(!refs.iter().any(|r| r.rel == "notes.txt"));
        assert!(!refs.iter().any(|r| r.rel.starts_with("target/")));
        let limited = collect_references(&root, "target", 1);
        assert_eq!(limited.len(), 1);
    }

    #[test]
    fn enclosing_symbols_walk_the_outline_nest() {
        let lines = [
            "impl Foo {",
            "    fn outer(&self) {",
            "        let x = 1;",
            "        inner();",
            "    }",
            "    fn inner(&self) {}",
            "}",
        ];
        let outline = palette::file_outline_for(Path::new("src/foo.rs"), &lines);
        let at_outer = enclosing_symbols(&outline, 3);
        let names: Vec<&str> = at_outer.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"Foo"));
        assert!(names.contains(&"outer"));
        assert!(!names.contains(&"inner"));

        let at_inner = enclosing_symbols(&outline, 6);
        let names: Vec<&str> = at_inner.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"Foo"));
        assert!(names.contains(&"inner"));

        let at_top = enclosing_symbols(&outline, 1);
        assert_eq!(at_top.len(), 1);
        assert!(enclosing_symbols(&[], 4).is_empty());
    }

    #[test]
    fn word_at_reads_identifiers_under_and_beside_caret() {
        assert_eq!(word_at("let value = call();", 6).as_deref(), Some("value"));
        assert_eq!(word_at("let value = call();", 16).as_deref(), Some("call"));
        assert_eq!(word_at("0123", 1), None);
        assert_eq!(word_at("   ", 1), None);
    }
}
