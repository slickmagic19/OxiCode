//! `@workspace` context: a compact summary of the workspace the agent can see
//! without reading every file — top-level entries, detected languages and the
//! key symbols from the symbol index, trimmed to a small token budget.

use crate::symbols::SymbolIndex;
use std::collections::BTreeMap;
use std::path::Path;

/// Characters the generated block may use (roughly 800–900 tokens).
pub const DEFAULT_BUDGET: usize = 3200;
/// Top-level entries listed at most.
pub const MAX_TOP_LEVEL: usize = 40;
/// Symbols shown per file.
pub const MAX_SYMBOLS_PER_FILE: usize = 8;
/// Source files whose symbols are listed.
pub const MAX_SYMBOL_FILES: usize = 14;

pub const WORKSPACE_TOKEN: &str = "workspace";

/// The `@workspace` token as typed in the composer.
pub fn has_workspace_mention(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '@' {
            let boundary = i == 0
                || chars[i - 1].is_whitespace()
                || matches!(
                    chars[i - 1],
                    '(' | '[' | '{' | '<' | '"' | '\'' | ',' | ';' | ':' | '>'
                );
            if boundary {
                let mut end = i + 1;
                while end < chars.len()
                    && (chars[end].is_alphanumeric() || chars[end] == '_' || chars[end] == '-')
                {
                    end += 1;
                }
                let token: String = chars[i + 1..end].iter().collect();
                if token.eq_ignore_ascii_case(WORKSPACE_TOKEN) {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Remove the first `@workspace` token from a prompt draft.
pub fn strip_workspace_mention(text: &str) -> String {
    let lower = text.to_lowercase();
    if let Some(pos) = lower.find("@workspace") {
        let end = pos + "@workspace".len();
        let boundary = text[end..]
            .chars()
            .next()
            .map(|c| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(true);
        let start_ok = pos == 0
            || text[..pos]
                .chars()
                .next_back()
                .map(|c| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(true);
        if boundary && start_ok {
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..pos]);
            let rest = text[end..].trim_start_matches(' ');
            out.push_str(rest);
            return out;
        }
    }
    text.to_string()
}

fn top_level_entries(root: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            dirs.push(format!("{name}/"));
        } else {
            files.push(name);
        }
    }
    dirs.sort();
    files.sort();
    dirs.into_iter().chain(files).collect()
}

fn language_counts(symbols: &SymbolIndex, root: &Path) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for file in symbols.files() {
        *counts.entry(file.lang.label().to_string()).or_default() += 1;
    }
    if counts.is_empty() {
        // Fall back to a quick extension tally when the index is not built.
        for rel in crate::symbols::walk_source_files(root, 400) {
            let label = crate::lang::detect(Path::new(&rel)).label().to_string();
            *counts.entry(label).or_default() += 1;
        }
    }
    let mut rows: Vec<(String, usize)> = counts.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(8);
    rows
}

fn symbol_lines(symbols: &SymbolIndex) -> Vec<String> {
    let mut files: Vec<_> = symbols.files().filter(|f| !f.symbols.is_empty()).collect();
    files.sort_by(|a, b| {
        b.symbols
            .len()
            .cmp(&a.symbols.len())
            .then_with(|| a.rel.cmp(&b.rel))
    });
    let mut lines = Vec::new();
    for file in files.into_iter().take(MAX_SYMBOL_FILES) {
        let mut names: Vec<String> = Vec::new();
        for sym in &file.symbols {
            if !names.iter().any(|n| n == &sym.name) {
                names.push(sym.name.clone());
            }
            if names.len() >= MAX_SYMBOLS_PER_FILE {
                break;
            }
        }
        if !names.is_empty() {
            lines.push(format!("{}: {}", file.rel, names.join(", ")));
        }
    }
    lines
}

fn truncate_to_chars(text: &str, budget: usize) -> String {
    if text.chars().count() <= budget {
        return text.to_string();
    }
    let clipped: String = text.chars().take(budget.saturating_sub(16)).collect();
    format!("{}\n…(truncated)", clipped.trim_end())
}

/// Build the compact context block, guaranteed to fit `budget` characters.
pub fn build(root: &Path, symbols: &SymbolIndex, budget: usize) -> String {
    let mut out = String::new();
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root.display().to_string());
    out.push_str(&format!("# Workspace: {name}\n"));

    let top = top_level_entries(root);
    if !top.is_empty() {
        out.push_str("\n## Top-level files\n");
        let shown: Vec<String> = top.iter().take(MAX_TOP_LEVEL).cloned().collect();
        out.push_str(&shown.join(", "));
        if top.len() > shown.len() {
            out.push_str(&format!(" … (+{} more)", top.len() - shown.len()));
        }
        out.push('\n');
    }

    let langs = language_counts(symbols, root);
    if !langs.is_empty() {
        out.push_str("\n## Languages\n");
        let rows: Vec<String> = langs
            .iter()
            .map(|(label, count)| format!("{label} ({count} files)"))
            .collect();
        out.push_str(&rows.join(", "));
        out.push('\n');
    }

    let syms = symbol_lines(symbols);
    if !syms.is_empty() {
        out.push_str("\n## Key symbols\n");
        for line in syms {
            out.push_str(&line);
            out.push('\n');
        }
    }
    truncate_to_chars(out.trim_end(), budget)
}

/// Prompt block appended when `@workspace` is present in the draft.
pub fn block(root: &Path, symbols: &SymbolIndex, budget: usize) -> String {
    let body = build(root, symbols, budget);
    format!("\n\nWorkspace context:\n```\n{body}\n```")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxicode-wsctx-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
        std::fs::write(
            dir.join("src").join("main.rs"),
            "fn main() { helper(); }\nfn helper() {}\nstruct Widget;\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src").join("lib.rs"),
            "pub fn run() {}\npub struct Engine;\n",
        )
        .unwrap();
        std::fs::write(dir.join("docs").join("notes.md"), "notes\n").unwrap();
        dir
    }

    #[test]
    fn detects_workspace_mentions_only_at_boundaries() {
        assert!(has_workspace_mention("look at @workspace please"));
        assert!(has_workspace_mention("@workspace"));
        assert!(has_workspace_mention("(@Workspace)"));
        assert!(!has_workspace_mention("email me@workspace.com"));
        assert!(!has_workspace_mention("@workspaces"));
        assert!(!has_workspace_mention("@src/main.rs"));
        assert_eq!(
            strip_workspace_mention("look at @workspace please"),
            "look at please"
        );
        assert_eq!(strip_workspace_mention("@src/lib.rs"), "@src/lib.rs");
    }

    #[test]
    fn context_lists_files_languages_and_symbols() {
        let dir = workspace("content");
        let index = SymbolIndex::build(&dir);
        let ctx = build(&dir, &index, DEFAULT_BUDGET);
        assert!(ctx.contains("# Workspace: oxicode-wsctx-content-"), "{ctx}");
        assert!(ctx.contains("## Top-level files"), "{ctx}");
        assert!(ctx.contains("src/"), "{ctx}");
        assert!(ctx.contains("Cargo.toml"), "{ctx}");
        assert!(ctx.contains("## Languages"), "{ctx}");
        assert!(ctx.contains("Rust"), "{ctx}");
        assert!(ctx.contains("Markdown"), "{ctx}");
        assert!(ctx.contains("## Key symbols"), "{ctx}");
        assert!(ctx.contains("main"), "{ctx}");
        assert!(ctx.contains("helper"), "{ctx}");
        assert!(ctx.contains("Widget"), "{ctx}");
        assert!(
            ctx.chars().count() <= DEFAULT_BUDGET,
            "context fits the default budget"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn context_respects_a_small_budget() {
        let dir = workspace("budget");
        let index = SymbolIndex::build(&dir);
        for budget in [80usize, 160, 400] {
            let ctx = build(&dir, &index, budget);
            assert!(
                ctx.chars().count() <= budget,
                "budget {budget}: got {} chars",
                ctx.chars().count()
            );
            assert!(ctx.starts_with("# Workspace:"), "{ctx}");
        }
        let blk = block(&dir, &index, 300);
        assert!(blk.starts_with("\n\nWorkspace context:\n```\n"), "{blk}");
        assert!(blk.ends_with("\n```"), "{blk}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
