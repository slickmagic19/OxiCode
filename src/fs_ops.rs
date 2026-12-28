use std::path::{Path, PathBuf};

use crate::util::is_likely_binary;

pub const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_SEARCH_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_INDEX_FILES: usize = 25_000;

/// Opening a file past this size or line count asks for confirmation first.
pub const LARGE_FILE_BYTES: u64 = 1_500_000;
pub const LARGE_FILE_LINES: usize = 100_000;
/// Files past this size open without syntax highlighting, ghost text or LSP.
pub const HIGHLIGHT_CAP_BYTES: usize = 500_000;

/// How an open request should treat a file of this size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSizeClass {
    /// Ordinary file: load immediately.
    Small,
    /// Big enough to slow the editor: ask before loading.
    Large,
    /// Past the hard read limit: refuse.
    Huge,
}

pub fn classify_file(bytes: u64, lines: usize) -> FileSizeClass {
    if bytes > MAX_READ_BYTES {
        FileSizeClass::Huge
    } else if bytes > LARGE_FILE_BYTES || lines > LARGE_FILE_LINES {
        FileSizeClass::Large
    } else {
        FileSizeClass::Small
    }
}

pub fn needs_large_confirm(bytes: u64, lines: usize) -> bool {
    classify_file(bytes, lines) == FileSizeClass::Large
}

/// Confirmation text shown before a large file is opened.
pub fn large_file_prompt(bytes: u64) -> String {
    format!(
        "This file is large ({:.1} MB). Open anyway?",
        bytes as f64 / 1_048_576.0
    )
}

/// Large opened files skip editor language features (syntax colours, ghost
/// text and LSP document sync).
pub fn skip_highlighting(bytes: usize) -> bool {
    bytes > HIGHLIGHT_CAP_BYTES
}

pub const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".cache",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
    ".idea",
    "coverage",
    ".gradle",
    "Pods",
    ".dart_tool",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

pub fn is_ignored_dir(name: &str) -> bool {
    IGNORED_DIRS.iter().any(|d| d.eq_ignore_ascii_case(name))
}

/// One directory level, directories first then files, both name-sorted.
pub fn list_dir(dir: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    for item in read.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        let Ok(meta) = item.metadata() else { continue };
        let is_dir = meta.is_dir();
        if meta.file_type().is_symlink() && is_dir {
            continue;
        }
        out.push(Entry { name, path, is_dir });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

pub fn read_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_READ_BYTES {
        return Err(format!(
            "{} is too large to open ({:.1} MB)",
            path.display(),
            meta.len() as f64 / 1_048_576.0
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let head = &bytes[..bytes.len().min(8192)];
    if is_likely_binary(head) {
        return Err(format!("{} looks like a binary file", path.display()));
    }
    String::from_utf8(bytes).map_err(|_| format!("{} is not valid UTF-8", path.display()))
}

pub fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default()
    ));
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// Case-insensitive glob match where `*` matches any run of characters
/// (including path separators) and `?` matches one character.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn clean_pattern(pattern: &str) -> String {
    let mut p = pattern.trim().replace('\\', "/");
    while p.starts_with("./") {
        p = p[2..].to_string();
    }
    if let Some(rest) = p.strip_prefix('/') {
        p = rest.to_string();
    }
    if p.ends_with('/') {
        p.pop();
    }
    p
}

/// Whether a workspace-relative path is hidden by the exclude patterns.
/// Patterns without a slash match any single path component (`node_modules`,
/// `*.min.js`); patterns with a slash match the whole relative path
/// (`dist/*`), and a trailing `/*` also hides the folder itself.
pub fn is_excluded(rel_path: &str, is_dir: bool, patterns: &[String]) -> bool {
    let rel = rel_path.replace('\\', "/");
    let rel = rel.trim_start_matches("./").trim_end_matches('/');
    if rel.is_empty() {
        return false;
    }
    for raw in patterns {
        let pat = clean_pattern(raw);
        if pat.is_empty() {
            continue;
        }
        if pat.contains('/') {
            if glob_match(&pat, rel) {
                return true;
            }
            if is_dir {
                if let Some(prefix) = pat.strip_suffix('*') {
                    let dir_only = prefix.trim_end_matches('/');
                    if !dir_only.is_empty() && glob_match(dir_only, rel) {
                        return true;
                    }
                }
                if let Some(prefix) = pat.strip_suffix("/*") {
                    if glob_match(prefix, rel) {
                        return true;
                    }
                }
            }
        } else if rel.split('/').any(|part| glob_match(&pat, part)) {
            return true;
        }
    }
    false
}

/// Flatten a workspace into relative file paths for quick-open, skipping
/// anything matched by the exclude patterns.
pub fn index_files_with(root: &Path, max: usize, excludes: &[String]) -> Vec<String> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if files.len() >= max {
            break;
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in read.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            let Ok(meta) = item.metadata() else { continue };
            if meta.is_dir() {
                let rel = path
                    .strip_prefix(root)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if !is_ignored_dir(&name)
                    && !name.starts_with(".git")
                    && !is_excluded(&rel, true, excludes)
                {
                    stack.push(path);
                }
            } else if meta.is_file() {
                if let Ok(rel) = path.strip_prefix(root) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    if !is_excluded(&rel, false, excludes) {
                        files.push(rel);
                    }
                }
                if files.len() >= max {
                    break;
                }
            }
        }
    }
    files.sort_by_key(|a| a.to_lowercase());
    files
}

/// Flatten a workspace into relative file paths for quick-open.
pub fn index_files(root: &Path, max: usize) -> Vec<String> {
    index_files_with(root, max, &[])
}

/// Flatten several workspace roots into one quick-open list. Entries under the
/// first root stay relative; later roots contribute absolute paths, which
/// `Path::join` accepts as-is.
pub fn index_roots(roots: &[PathBuf], max: usize, excludes: &[String]) -> Vec<String> {
    let mut files = Vec::new();
    for (i, root) in roots.iter().enumerate() {
        if files.len() >= max {
            break;
        }
        let rels = index_files_with(root, max - files.len(), excludes);
        for rel in rels {
            if i == 0 {
                files.push(rel);
            } else {
                let abs = root.join(&rel);
                files.push(abs.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    files.sort_by_key(|a| a.to_lowercase());
    files
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub path: PathBuf,
    pub rel: String,
    pub line: usize,
    pub col: usize,
    pub len: usize,
    pub text: String,
}

/// Literal (non-regex) workspace search across text files.
pub fn search_files(
    root: &Path,
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    max_hits: usize,
) -> Vec<SearchHit> {
    search_files_in(
        std::slice::from_ref(&root.to_path_buf()),
        query,
        case_sensitive,
        whole_word,
        regex,
        max_hits,
        &[],
    )
}

/// Search one or more workspace roots, skipping files and folders matched by
/// the exclude patterns. Each hit's `rel` is relative to its own root, prefixed
/// with the root folder name when several roots are searched.
pub fn search_files_in(
    roots: &[PathBuf],
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    max_hits: usize,
    excludes: &[String],
) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    if query.is_empty() || roots.is_empty() {
        return hits;
    }
    let re = if regex {
        match regex_lite::RegexBuilder::new(query)
            .case_insensitive(!case_sensitive)
            .build()
        {
            Ok(re) => Some(re),
            Err(_) => return hits,
        }
    } else {
        None
    };
    let multi = roots.len() > 1;
    let index = index_roots(roots, MAX_INDEX_FILES, excludes);
    let first = &roots[0];
    for entry in index {
        if hits.len() >= max_hits {
            break;
        }
        let (path, rel) = if Path::new(&entry).is_absolute() {
            let abs = PathBuf::from(&entry);
            let rel = roots
                .iter()
                .find_map(|root| abs.strip_prefix(root).ok().map(|r| (root, r)))
                .map(|(root, r)| {
                    let base = r.to_string_lossy().replace('\\', "/");
                    if multi {
                        let label = root
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        format!("{label}/{base}")
                    } else {
                        base
                    }
                })
                .unwrap_or_else(|| entry.replace('\\', "/"));
            (abs, rel)
        } else if multi {
            let label = first
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            (first.join(&entry), format!("{label}/{entry}"))
        } else {
            (first.join(&entry), entry.clone())
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_SEARCH_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if is_likely_binary(&bytes[..bytes.len().min(8192)]) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        for (idx, raw) in text.lines().enumerate() {
            let found = if let Some(re) = &re {
                re.find_iter(raw)
                    .find(|m| is_word_boundary(raw, m.start(), m.end(), whole_word))
                    .map(|m| {
                        (
                            raw[..m.start()].chars().count(),
                            raw[m.start()..m.end()].chars().count(),
                        )
                    })
            } else {
                find_in_line_opt(raw, query, case_sensitive, whole_word)
                    .into_iter()
                    .next()
                    .map(|(start, end)| (start, end.saturating_sub(start)))
            };
            if let Some((col, len)) = found {
                hits.push(SearchHit {
                    path: path.clone(),
                    rel: rel.clone(),
                    line: idx + 1,
                    col,
                    len,
                    text: raw.trim_end().chars().take(400).collect(),
                });
                if hits.len() >= max_hits {
                    break;
                }
            }
        }
    }
    hits
}

/// All occurrences of a needle inside one line, as char index pairs.
pub fn find_in_line(line: &str, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    find_in_line_opt(line, needle, case_sensitive, false)
}

fn is_word_boundary(line: &str, start: usize, end: usize, whole_word: bool) -> bool {
    if !whole_word {
        return true;
    }
    let before_ok = start == 0
        || !line[..start]
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
    let after_ok = end >= line.len()
        || !line[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
    before_ok && after_ok
}

pub fn find_in_line_opt(
    line: &str,
    needle: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let hay = if case_sensitive {
        line.to_string()
    } else {
        line.to_lowercase()
    };
    let needle_cmp = if case_sensitive {
        needle.to_string()
    } else {
        needle.to_lowercase()
    };
    let mut start = 0usize;
    while let Some(byte) = hay[start..].find(&needle_cmp) {
        let abs = start + byte;
        let cstart = hay[..abs].chars().count();
        let cend = cstart + needle_cmp.chars().count();
        let boundary_ok = if whole_word {
            let before_ok = abs == 0
                || !line[..abs]
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
            let after = abs + needle_cmp.len();
            let after_ok = after >= hay.len()
                || !hay[after..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
            before_ok && after_ok
        } else {
            true
        };
        if boundary_ok {
            out.push((cstart, cend));
        }
        start = abs + needle_cmp.len().max(1);
        if start > hay.len() {
            break;
        }
    }
    out
}

/// Matching flags shared with the explorer search toggles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplaceOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// One changed line, old text and new text, for the confirmation preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceSample {
    pub line: usize,
    pub before: String,
    pub after: String,
}

/// What a replace would change in one file, without writing anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceFilePlan {
    pub path: PathBuf,
    pub rel: String,
    pub replacements: usize,
    pub samples: Vec<ReplaceSample>,
}

/// The full confirmation preview for a workspace replace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplacePreview {
    pub files: Vec<ReplaceFilePlan>,
    pub replacements: usize,
    pub errors: Vec<String>,
}

/// What a workspace replace actually changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplaceReport {
    pub files_changed: usize,
    pub replacements: usize,
    pub per_file: Vec<(String, usize)>,
    pub errors: Vec<String>,
}

const MAX_SAMPLES_PER_FILE: usize = 3;
const MAX_SAMPLE_CHARS: usize = 120;

fn build_replace_regex(query: &str, opts: ReplaceOptions) -> Result<regex_lite::Regex, String> {
    regex_lite::RegexBuilder::new(query)
        .case_insensitive(!opts.case_sensitive)
        .build()
        .map_err(|e| format!("Invalid pattern: {e}"))
}

fn replace_regex(
    text: &str,
    re: &regex_lite::Regex,
    replacement: &str,
    opts: ReplaceOptions,
) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut count = 0usize;
    let mut expanded = String::new();
    for caps in re.captures_iter(text) {
        let Some(m) = caps.get(0) else { continue };
        if opts.whole_word && !is_word_boundary(text, m.start(), m.end(), true) {
            continue;
        }
        out.push_str(&text[last..m.start()]);
        expanded.clear();
        caps.expand(replacement, &mut expanded);
        out.push_str(&expanded);
        last = m.end();
        count += 1;
    }
    if count == 0 {
        return (text.to_string(), 0);
    }
    out.push_str(&text[last..]);
    (out, count)
}

/// Byte ranges of every non-overlapping literal match of `needle`, using full
/// Unicode case folding when `case_sensitive` is off (matching the explorer's
/// plain-text search).
fn plain_ranges(text: &str, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if case_sensitive {
        let mut start = 0usize;
        while let Some(pos) = text[start..].find(needle) {
            let abs = start + pos;
            out.push((abs, abs + needle.len()));
            start = abs + needle.len();
        }
        return out;
    }
    if needle.is_ascii() && text.is_ascii() {
        let hay = text.to_ascii_lowercase();
        let low = needle.to_ascii_lowercase();
        let mut start = 0usize;
        while let Some(pos) = hay[start..].find(&low) {
            let abs = start + pos;
            out.push((abs, abs + low.len()));
            start = abs + low.len();
        }
        return out;
    }
    let needle_low: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_low.is_empty() {
        return out;
    }
    let mut low_chars: Vec<char> = Vec::new();
    let mut low_owner: Vec<Option<usize>> = Vec::new();
    let mut orig_byte: Vec<usize> = Vec::new();
    for (k, (byte, ch)) in text.char_indices().enumerate() {
        orig_byte.push(byte);
        let mut first = true;
        for lc in ch.to_lowercase() {
            low_chars.push(lc);
            low_owner.push(if first { Some(k) } else { None });
            first = false;
        }
    }
    let mut i = 0usize;
    while i + needle_low.len() <= low_chars.len() {
        let matched = low_chars[i..i + needle_low.len()]
            .iter()
            .zip(needle_low.iter())
            .all(|(a, b)| a == b);
        if matched {
            let end_idx = i + needle_low.len();
            if let Some(k_start) = low_owner[i] {
                if end_idx == low_chars.len() {
                    out.push((orig_byte[k_start], text.len()));
                    i = end_idx;
                    continue;
                } else if let Some(k_end) = low_owner[end_idx] {
                    out.push((orig_byte[k_start], orig_byte[k_end]));
                    i = end_idx;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn replace_plain(
    text: &str,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut count = 0usize;
    for (start, end) in plain_ranges(text, query, opts.case_sensitive) {
        if opts.whole_word && !is_word_boundary(text, start, end, true) {
            continue;
        }
        out.push_str(&text[last..start]);
        out.push_str(replacement);
        last = end;
        count += 1;
    }
    if count == 0 {
        return (text.to_string(), 0);
    }
    out.push_str(&text[last..]);
    (out, count)
}

/// Replace every match in one string, leaving untouched bytes (including
/// CRLF line endings and a UTF-8 BOM) exactly as they were. Plain mode treats
/// the query and replacement literally; regex mode expands `$1` style capture
/// references in the replacement.
pub fn replace_in_text(
    text: &str,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
) -> Result<(String, usize), String> {
    if query.is_empty() {
        return Ok((text.to_string(), 0));
    }
    if opts.regex {
        let re = build_replace_regex(query, opts)?;
        Ok(replace_regex(text, &re, replacement, opts))
    } else {
        Ok(replace_plain(text, query, replacement, opts))
    }
}

fn clip_sample(line: &str) -> String {
    let trimmed = line.trim_end();
    if trimmed.chars().count() <= MAX_SAMPLE_CHARS {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(MAX_SAMPLE_CHARS).collect();
        out.push('…');
        out
    }
}

fn diff_samples(before: &str, after: &str, max: usize) -> Vec<ReplaceSample> {
    let mut samples = Vec::new();
    let mut old = before.lines();
    let mut new = after.lines();
    let mut line = 1usize;
    loop {
        match (old.next(), new.next()) {
            (None, None) => break,
            (a, b) => {
                let a = a.unwrap_or("");
                let b = b.unwrap_or("");
                if a != b {
                    samples.push(ReplaceSample {
                        line,
                        before: clip_sample(a),
                        after: clip_sample(b),
                    });
                    if samples.len() >= max {
                        break;
                    }
                }
            }
        }
        line += 1;
    }
    samples
}

struct PlannedEdit {
    path: PathBuf,
    rel: String,
    old_text: String,
    new_text: String,
    count: usize,
}

fn plan_replacements_with(
    root: &Path,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
    excludes: &[String],
) -> (Vec<PlannedEdit>, Vec<String>) {
    let mut edits = Vec::new();
    let mut errors = Vec::new();
    if query.is_empty() {
        return (edits, errors);
    }
    let regex_matcher = if opts.regex {
        match build_replace_regex(query, opts) {
            Ok(re) => Some(re),
            Err(err) => {
                errors.push(err);
                return (edits, errors);
            }
        }
    } else {
        None
    };
    for rel in index_files_with(root, MAX_INDEX_FILES, excludes) {
        let path = root.join(&rel);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_SEARCH_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if is_likely_binary(&bytes[..bytes.len().min(8192)]) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let (new_text, count) = match &regex_matcher {
            Some(re) => replace_regex(&text, re, replacement, opts),
            None => replace_plain(&text, query, replacement, opts),
        };
        if count > 0 {
            edits.push(PlannedEdit {
                path,
                rel,
                old_text: text,
                new_text,
                count,
            });
        }
    }
    (edits, errors)
}

/// Scan the workspace and describe exactly what [`replace_in_files`] would
/// change, for showing a count and per-file old -> new samples first.
pub fn preview_replace(
    root: &Path,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
) -> ReplacePreview {
    preview_replace_with(root, query, replacement, opts, &[])
}

fn preview_replace_with(
    root: &Path,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
    excludes: &[String],
) -> ReplacePreview {
    let (edits, errors) = plan_replacements_with(root, query, replacement, opts, excludes);
    let mut files = Vec::with_capacity(edits.len());
    let mut replacements = 0usize;
    for edit in edits {
        replacements += edit.count;
        files.push(ReplaceFilePlan {
            samples: diff_samples(&edit.old_text, &edit.new_text, MAX_SAMPLES_PER_FILE),
            path: edit.path,
            rel: edit.rel,
            replacements: edit.count,
        });
    }
    ReplacePreview {
        files,
        replacements,
        errors,
    }
}

/// Confirmation preview across every workspace root, honouring excludes.
pub fn preview_replace_in(
    roots: &[PathBuf],
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
    excludes: &[String],
) -> ReplacePreview {
    let mut out = ReplacePreview::default();
    for root in roots {
        let preview = preview_replace_with(root, query, replacement, opts, excludes);
        out.files.extend(preview.files);
        out.replacements += preview.replacements;
        out.errors.extend(preview.errors);
    }
    out
}

/// Replace every match across the workspace's text files. Skips ignored
/// directories, binary files and files over [`MAX_SEARCH_BYTES`], and writes
/// each changed file back as UTF-8 with its original line endings.
pub fn replace_in_files(
    root: &Path,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
) -> ReplaceReport {
    replace_in_files_with(root, query, replacement, opts, &[])
}

fn replace_in_files_with(
    root: &Path,
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
    excludes: &[String],
) -> ReplaceReport {
    let (edits, mut errors) = plan_replacements_with(root, query, replacement, opts, excludes);
    let mut per_file = Vec::with_capacity(edits.len());
    let mut replacements = 0usize;
    for edit in edits {
        match write_text(&edit.path, &edit.new_text) {
            Ok(()) => {
                replacements += edit.count;
                per_file.push((edit.rel, edit.count));
            }
            Err(err) => errors.push(format!("{}: {err}", edit.rel)),
        }
    }
    ReplaceReport {
        files_changed: per_file.len(),
        replacements,
        per_file,
        errors,
    }
}

/// Replace every match across every workspace root, honouring excludes.
pub fn replace_in_files_in(
    roots: &[PathBuf],
    query: &str,
    replacement: &str,
    opts: ReplaceOptions,
    excludes: &[String],
) -> ReplaceReport {
    let mut out = ReplaceReport::default();
    for root in roots {
        let report = replace_in_files_with(root, query, replacement, opts, excludes);
        out.files_changed += report.files_changed;
        out.replacements += report.replacements;
        out.per_file.extend(report.per_file);
        out.errors.extend(report.errors);
    }
    out
}

/// Create an empty file or folder, refusing to overwrite.
pub fn create_entry(parent: &Path, name: &str, is_dir: bool) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\']) {
        return Err("Invalid name".into());
    }
    let path = parent.join(name);
    if path.exists() {
        return Err(format!("{} already exists", name));
    }
    if is_dir {
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    } else {
        std::fs::write(&path, b"").map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// Rename a file or folder, refusing to leave the workspace or overwrite.
pub fn rename_entry(root: &Path, path: &Path, new_name: &str) -> Result<PathBuf, String> {
    guard_inside(root, path)?;
    let name = new_name.trim();
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err("Invalid name".into());
    }
    let parent = path.parent().ok_or("Cannot rename the workspace root")?;
    let target = parent.join(name);
    if target.exists() {
        return Err(format!("{name} already exists"));
    }
    std::fs::rename(path, &target).map_err(|e| format!("Rename failed: {e}"))?;
    Ok(target)
}

/// Delete a file or folder inside the workspace (folders recursively).
pub fn delete_entry(root: &Path, path: &Path) -> Result<(), String> {
    guard_inside(root, path)?;
    if path.is_dir() {
        std::fs::remove_dir_all(path).map_err(|e| format!("Delete failed: {e}"))
    } else {
        std::fs::remove_file(path).map_err(|e| format!("Delete failed: {e}"))
    }
}

/// Move a file or folder inside the workspace to the local trash, where it can
/// be restored from the Trash view.
pub fn trash_entry(root: &Path, path: &Path) -> Result<crate::trash::TrashItem, String> {
    guard_inside(root, path)?;
    crate::trash::move_to_trash(path)
}

/// Where `from` lands when moved into `to_dir`, refusing moves outside the
/// workspace and moves of a folder into its own subtree.
pub fn move_target(root: &Path, from: &Path, to_dir: &Path) -> Result<PathBuf, String> {
    guard_inside(root, from)?;
    guard_inside(root, to_dir)?;
    if !to_dir.is_dir() {
        return Err("Move target is not a folder".into());
    }
    let root_canon = root.canonicalize().map_err(|e| e.to_string())?;
    let from_canon = from.canonicalize().map_err(|e| e.to_string())?;
    let dir_canon = to_dir.canonicalize().map_err(|e| e.to_string())?;
    if from_canon == root_canon {
        return Err("Cannot move the workspace root".into());
    }
    if from_canon.is_dir() && (dir_canon == from_canon || dir_canon.starts_with(&from_canon)) {
        return Err("Cannot move a folder into itself".into());
    }
    let name = from.file_name().ok_or("Cannot move the workspace root")?;
    Ok(to_dir.join(name))
}

fn remove_target(target: &Path) -> Result<(), String> {
    if target.is_dir() {
        std::fs::remove_dir_all(target).map_err(|e| format!("Replace failed: {e}"))
    } else {
        std::fs::remove_file(target).map_err(|e| format!("Replace failed: {e}"))
    }
}

/// Move a file or folder into a folder inside the workspace. Refuses to
/// overwrite anything at the destination.
pub fn move_entry(root: &Path, from: &Path, to_dir: &Path) -> Result<PathBuf, String> {
    let target = move_target(root, from, to_dir)?;
    if target == from {
        return Ok(target);
    }
    if target.exists() {
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        return Err(format!("{name} already exists"));
    }
    std::fs::rename(from, &target).map_err(|e| format!("Move failed: {e}"))?;
    Ok(target)
}

/// Move a file or folder into a folder, replacing anything with the same
/// name already there.
pub fn move_entry_replace(root: &Path, from: &Path, to_dir: &Path) -> Result<PathBuf, String> {
    let target = move_target(root, from, to_dir)?;
    if target == from {
        return Ok(target);
    }
    if target.exists() {
        guard_inside(root, &target)?;
        remove_target(&target)?;
    }
    std::fs::rename(from, &target).map_err(|e| format!("Move failed: {e}"))?;
    Ok(target)
}

/// Where an open tab's path lives after `from` is moved to `to`.
pub fn remap_path(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    if path == from {
        Some(to.to_path_buf())
    } else {
        path.strip_prefix(from).ok().map(|rest| to.join(rest))
    }
}

/// `note.txt` -> `note copy.txt`, then `note copy 2.txt`, skipping any name
/// `taken` reports as already used.
pub fn copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let ext = path.extension().map(|e| e.to_string_lossy().to_string());
    let build = |suffix: &str| {
        let base = if suffix.is_empty() {
            format!("{stem} copy")
        } else {
            format!("{stem} copy {suffix}")
        };
        match &ext {
            Some(ext) => format!("{base}.{ext}"),
            None => base,
        }
    };
    let first = build("");
    if !taken(&first) {
        return first;
    }
    for n in 2..10_000 {
        let candidate = build(&n.to_string());
        if !taken(&candidate) {
            return candidate;
        }
    }
    build("last")
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("Duplicate failed: {e}"))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("Duplicate failed: {e}"))?;
    for item in entries.flatten() {
        let src = item.path();
        let dst = to.join(item.file_name());
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("Duplicate failed: {e}"))?;
        }
    }
    Ok(())
}

/// Copy a file or folder beside itself with a `copy` suffix.
pub fn duplicate_entry(root: &Path, path: &Path) -> Result<PathBuf, String> {
    guard_inside(root, path)?;
    let parent = path.parent().ok_or("Cannot duplicate the workspace root")?;
    let name = path
        .file_name()
        .ok_or("Cannot duplicate the workspace root")?
        .to_string_lossy()
        .to_string();
    let target_name = copy_name(&name, |candidate| parent.join(candidate).exists());
    let target = parent.join(target_name);
    if path.is_dir() {
        copy_tree(path, &target)?;
    } else {
        std::fs::copy(path, &target).map_err(|e| format!("Duplicate failed: {e}"))?;
    }
    Ok(target)
}

fn guard_inside(root: &Path, path: &Path) -> Result<(), String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("Workspace unavailable: {e}"))?;
    let target = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if target == root || !target.starts_with(&root) {
        return Err("That item is outside the workspace".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub(crate) fn temp_workspace(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxicode-test-{tag}-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_and_reads_roundtrip() {
        let root = temp_workspace("rw");
        let file = root.join("a/b.txt");
        write_text(&file, "hello\nworld").unwrap();
        assert_eq!(read_text(&file).unwrap(), "hello\nworld");
        write_text(&file, "second").unwrap();
        assert_eq!(read_text(&file).unwrap(), "second");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn listing_puts_dirs_first() {
        let root = temp_workspace("list");
        std::fs::write(root.join("b.txt"), "").unwrap();
        std::fs::create_dir(root.join("zdir")).unwrap();
        std::fs::write(root.join("a.txt"), "").unwrap();
        let names: Vec<String> = list_dir(&root).into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["zdir", "a.txt", "b.txt"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn index_and_search_skip_ignored_dirs() {
        let root = temp_workspace("search");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "fn main() {\n    let needle = 1;\n}\n",
        )
        .unwrap();
        std::fs::write(root.join("node_modules/pkg/x.js"), "needle\n").unwrap();

        let index = index_files(&root, 100);
        assert!(index.contains(&"src/main.rs".to_string()));
        assert!(!index.iter().any(|p| p.contains("node_modules")));

        let hits = search_files(&root, "needle", false, false, false, 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 2);
        assert_eq!(hits[0].col, 8);
        assert!(hits[0].text.contains("needle"));

        let none = search_files(&root, "NEEDLE", true, false, false, 10);
        assert!(none.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn find_all_occurrences_in_line() {
        assert_eq!(
            find_in_line("foo bar foo", "foo", true),
            vec![(0, 3), (8, 11)]
        );
        assert_eq!(find_in_line("Foo foo", "foo", false), vec![(0, 3), (4, 7)]);
        assert_eq!(find_in_line("aaaa", "aa", true), vec![(0, 2), (2, 4)]);
        assert_eq!(
            find_in_line_opt("foo food foo_bar foo", "foo", true, true),
            vec![(0, 3), (17, 20)]
        );
    }

    #[test]
    fn create_entry_refuses_existing() {
        let root = temp_workspace("create");
        assert!(create_entry(&root, "new.txt", false).is_ok());
        assert!(create_entry(&root, "new.txt", false).is_err());
        assert!(create_entry(&root, "bad/name", false).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn regex_search_finds_patterns() {
        let root = temp_workspace("regex");
        let file = root.join("a.rs");
        std::fs::write(
            &file,
            "let foo = 1;
let bar = 2;
nothing here
",
        )
        .unwrap();
        let hits = search_files(&root, "let (foo|bar)", false, false, true, 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].line, 1);
        assert_eq!(hits[1].line, 2);
        assert!(search_files(&root, "let (", false, false, true, 10).is_empty());
        let word = search_files(&root, "foo", false, true, true, 10);
        assert_eq!(word.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replace_plain_case_and_whole_word() {
        let plain = ReplaceOptions::default();
        assert_eq!(
            replace_in_text("foo and foo", "foo", "bar", plain).unwrap(),
            ("bar and bar".to_string(), 2)
        );
        let case = ReplaceOptions {
            case_sensitive: true,
            ..plain
        };
        assert_eq!(
            replace_in_text("Foo foo FOO", "foo", "bar", case).unwrap(),
            ("Foo bar FOO".to_string(), 1)
        );
        let insensitive = ReplaceOptions {
            case_sensitive: false,
            ..plain
        };
        assert_eq!(
            replace_in_text("Foo foo FOO", "foo", "bar", insensitive).unwrap(),
            ("bar bar bar".to_string(), 3)
        );
        let whole = ReplaceOptions {
            whole_word: true,
            case_sensitive: true,
            ..plain
        };
        assert_eq!(
            replace_in_text("foo food foo_bar foo", "foo", "bar", whole).unwrap(),
            ("bar food foo_bar bar".to_string(), 2)
        );
        // Plain mode treats regex metacharacters literally.
        assert_eq!(
            replace_in_text("a.b axb a.b", "a.b", "x", plain).unwrap(),
            ("x axb x".to_string(), 2)
        );
        // A literal replacement string is not expanded in plain mode.
        assert_eq!(
            replace_in_text("foo", "foo", "$1", plain).unwrap(),
            ("$1".to_string(), 1)
        );
        assert_eq!(
            replace_in_text("nothing", "foo", "bar", plain).unwrap(),
            ("nothing".to_string(), 0)
        );
        assert_eq!(
            replace_in_text("abc", "", "x", plain).unwrap(),
            ("abc".to_string(), 0)
        );
    }

    #[test]
    fn replace_regex_with_capture_groups() {
        let opts = ReplaceOptions {
            regex: true,
            case_sensitive: true,
            ..Default::default()
        };
        let (out, count) = replace_in_text(
            "let foo = 1;\nlet bar = 2;\n",
            r"let (\w+) = (\d+);",
            "$2 = $1;",
            opts,
        )
        .unwrap();
        assert_eq!(count, 2);
        assert_eq!(out, "1 = foo;\n2 = bar;\n");
        // Invalid patterns surface an error instead of silently doing nothing.
        assert!(replace_in_text("x", "let (", "y", opts).is_err());
        let whole = ReplaceOptions {
            whole_word: true,
            ..opts
        };
        let (out, count) = replace_in_text("cat catalog cat", "cat", "dog", whole).unwrap();
        assert_eq!(count, 2);
        assert_eq!(out, "dog catalog dog");
    }

    #[test]
    fn replace_handles_unicode() {
        let opts = ReplaceOptions::default();
        assert_eq!(
            replace_in_text("café au lait, café", "café", "thé", opts).unwrap(),
            ("thé au lait, thé".to_string(), 2)
        );
        let whole = ReplaceOptions {
            whole_word: true,
            case_sensitive: true,
            ..opts
        };
        assert_eq!(
            replace_in_text("über überall über", "über", "unter", whole).unwrap(),
            ("unter überall unter".to_string(), 2)
        );
        let upper = ReplaceOptions {
            case_sensitive: false,
            ..opts
        };
        let (out, count) = replace_in_text("CAFÉ café", "café", "thé", upper).unwrap();
        assert_eq!(count, 2, "case-insensitive unicode match: {out}");
        assert_eq!(out, "thé thé");
    }

    #[test]
    fn replace_preserves_crlf_and_utf8_bom() {
        let root = temp_workspace("crlf");
        let file = root.join("win.txt");
        std::fs::write(&file, b"\xef\xbb\xbfalpha\r\nbeta alpha\r\ngamma\r\n").unwrap();
        let report = replace_in_files(
            &root,
            "alpha",
            "omega",
            ReplaceOptions {
                case_sensitive: true,
                ..Default::default()
            },
        );
        assert_eq!(report.files_changed, 1);
        assert_eq!(report.replacements, 2);
        assert!(report.errors.is_empty());
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(
            bytes,
            b"\xef\xbb\xbfomega\r\nbeta omega\r\ngamma\r\n".to_vec()
        );
        // A second run finds nothing left to do.
        let again = replace_in_files(&root, "alpha", "omega", ReplaceOptions::default());
        assert_eq!(again.files_changed, 0);
        assert_eq!(again.replacements, 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replace_skips_binary_and_huge_files() {
        let root = temp_workspace("skip");
        let binary = root.join("blob.bin");
        let mut bytes = vec![0u8, 1, 2, 3];
        bytes.extend_from_slice(b"alpha");
        std::fs::write(&binary, &bytes).unwrap();
        let huge = root.join("huge.txt");
        let mut big = String::new();
        while big.len() as u64 <= MAX_SEARCH_BYTES {
            big.push_str("alpha padding padding padding padding\n");
        }
        std::fs::write(&huge, &big).unwrap();
        let text = root.join("ok.txt");
        std::fs::write(&text, "alpha\n").unwrap();
        let report = replace_in_files(&root, "alpha", "beta", ReplaceOptions::default());
        assert_eq!(report.files_changed, 1);
        assert_eq!(report.replacements, 1);
        assert_eq!(report.per_file, vec![("ok.txt".to_string(), 1)]);
        assert_eq!(std::fs::read(&binary).unwrap(), bytes);
        assert_eq!(std::fs::read_to_string(&text).unwrap(), "beta\n");
        assert_eq!(std::fs::metadata(&huge).unwrap().len(), big.len() as u64);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preview_lists_files_counts_and_samples_before_apply() {
        let root = temp_workspace("preview");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "let alpha = 1;\nlet alpha = 2;\n").unwrap();
        std::fs::write(root.join("notes.txt"), "alpha alpha\nuntouched\n").unwrap();
        let preview = preview_replace(&root, "alpha", "beta", ReplaceOptions::default());
        assert_eq!(preview.files.len(), 2);
        assert_eq!(preview.replacements, 4);
        assert!(preview.errors.is_empty());
        let notes = preview
            .files
            .iter()
            .find(|f| f.rel == "notes.txt")
            .expect("notes.txt in preview");
        assert_eq!(notes.replacements, 2);
        assert_eq!(notes.samples.len(), 1);
        assert_eq!(notes.samples[0].before, "alpha alpha");
        assert_eq!(notes.samples[0].after, "beta beta");
        // Preview must not touch the files.
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "alpha alpha\nuntouched\n"
        );

        let report = replace_in_files(&root, "alpha", "beta", ReplaceOptions::default());
        assert_eq!(report.files_changed, 2);
        assert_eq!(report.replacements, 4);
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "beta beta\nuntouched\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "let beta = 1;\nlet beta = 2;\n"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn binary_files_are_rejected() {
        let root = temp_workspace("bin");
        let file = root.join("blob.bin");
        std::fs::write(&file, [0u8, 1, 2, 3]).unwrap();
        assert!(read_text(&file).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod fs_menu_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("oxicode-{tag}-{stamp}"));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn renames_and_deletes_inside_workspace() {
        let root = temp_root("menu");
        let file = create_entry(&root, "old.txt", false).unwrap();
        std::fs::write(&file, b"hello").unwrap();
        let renamed = rename_entry(&root, &file, "new.txt").unwrap();
        assert!(renamed.exists());
        assert_eq!(std::fs::read_to_string(&renamed).unwrap(), "hello");
        delete_entry(&root, &renamed).unwrap();
        assert!(!renamed.exists());

        let dir = create_entry(&root, "nested", true).unwrap();
        std::fs::write(dir.join("child.txt"), b"x").unwrap();
        delete_entry(&root, &dir).unwrap();
        assert!(!dir.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn refuses_rename_and_delete_outside_workspace() {
        let root = temp_root("guard");
        let outside = temp_root("outside");
        let file = create_entry(&outside, "secret.txt", false).unwrap();
        assert!(rename_entry(&root, &file, "stolen.txt").is_err());
        assert!(delete_entry(&root, &file).is_err());
        assert!(file.exists());
        assert!(rename_entry(&root, &root, "nope").is_err());
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn moves_files_and_folders_inside_workspace() {
        let root = temp_root("move");
        std::fs::create_dir_all(root.join("dest")).unwrap();
        std::fs::create_dir_all(root.join("src").join("nested")).unwrap();
        let file = root.join("src").join("a.txt");
        std::fs::write(&file, b"hello").unwrap();

        let moved = move_entry(&root, &file, &root.join("dest")).unwrap();
        assert_eq!(moved, root.join("dest").join("a.txt"));
        assert!(moved.exists());
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(&moved).unwrap(), "hello");

        let folder = root.join("src");
        let moved_dir = move_entry(&root, &folder, &root.join("dest")).unwrap();
        assert!(moved_dir.join("nested").is_dir());
        assert!(!folder.exists());

        // Moving a folder into itself is rejected.
        let err = move_entry(&root, &moved_dir, &moved_dir.join("nested")).unwrap_err();
        assert!(err.to_lowercase().contains("itself") || err.contains("inside"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn move_refuses_to_overwrite_and_replace_does() {
        let root = temp_root("move-collision");
        std::fs::create_dir_all(root.join("dest")).unwrap();
        let file = root.join("a.txt");
        std::fs::write(&file, b"new").unwrap();
        let existing = root.join("dest").join("a.txt");
        std::fs::write(&existing, b"old").unwrap();

        let err = move_entry(&root, &file, &root.join("dest")).unwrap_err();
        assert!(err.contains("already exists"));
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "old");

        let replaced = move_entry_replace(&root, &file, &root.join("dest")).unwrap();
        assert_eq!(replaced, existing);
        assert_eq!(std::fs::read_to_string(&replaced).unwrap(), "new");
        assert!(!file.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn move_target_rejects_moves_outside_the_workspace() {
        let root = temp_root("move-guard");
        let outside = temp_root("move-outside");
        let file = outside.join("x.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(move_entry(&root, &file, &root).is_err());
        assert!(move_entry(&root, &file, &outside).is_err());
        assert!(file.exists());
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn remaps_open_tabs_after_a_move() {
        let from = Path::new(r"C:\ws\src");
        let to = Path::new(r"C:\ws\lib");
        assert_eq!(
            remap_path(Path::new(r"C:\ws\src\main.rs"), from, to),
            Some(PathBuf::from(r"C:\ws\lib\main.rs"))
        );
        assert_eq!(
            remap_path(Path::new(r"C:\ws\src"), from, to),
            Some(PathBuf::from(r"C:\ws\lib"))
        );
        assert_eq!(remap_path(Path::new(r"C:\ws\srcx\a.rs"), from, to), None);
        assert_eq!(remap_path(Path::new(r"C:\ws\other.rs"), from, to), None);
    }

    #[test]
    fn duplicate_names_avoid_collisions() {
        let taken = |name: &str| matches!(name, "note copy.txt" | "note copy 2.txt");
        assert_eq!(copy_name("note.txt", taken), "note copy 3.txt");
        assert_eq!(copy_name("note.txt", |_| false), "note copy.txt");
        assert_eq!(copy_name("folder", |_| false), "folder copy");
        assert_eq!(copy_name("noext", |n| n == "noext copy"), "noext copy 2");
    }

    #[test]
    fn duplicates_a_file_beside_itself() {
        let root = temp_root("dup");
        let file = root.join("note.txt");
        std::fs::write(&file, b"one").unwrap();
        let copy = duplicate_entry(&root, &file).unwrap();
        assert_eq!(copy, root.join("note copy.txt"));
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "one");
        let second = duplicate_entry(&root, &file).unwrap();
        assert_eq!(second, root.join("note copy 2.txt"));
        assert_eq!(
            copy_name("note.txt", |n| root.join(n).exists()),
            "note copy 3.txt"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn duplicates_a_folder_recursively() {
        let root = temp_root("dup-dir");
        let dir = root.join("assets");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("a.txt"), b"deep").unwrap();
        let copy = duplicate_entry(&root, &dir).unwrap();
        assert_eq!(copy, root.join("assets copy"));
        assert_eq!(
            std::fs::read_to_string(copy.join("sub").join("a.txt")).unwrap(),
            "deep"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod large_file_tests {
    use super::*;

    #[test]
    fn classifies_small_large_and_huge_files() {
        assert_eq!(classify_file(1024, 10), FileSizeClass::Small);
        assert_eq!(
            classify_file(LARGE_FILE_BYTES, LARGE_FILE_LINES),
            FileSizeClass::Small
        );
        // Just past 1.5 MB asks for confirmation.
        assert_eq!(
            classify_file(LARGE_FILE_BYTES + 1, 10),
            FileSizeClass::Large
        );
        assert_eq!(classify_file(2_000_000, 100), FileSizeClass::Large);
        // A compact file with more than 100k short lines is large too.
        assert_eq!(
            classify_file(300_000, LARGE_FILE_LINES + 1),
            FileSizeClass::Large
        );
        // Past the hard 8 MB read limit is refused outright.
        assert_eq!(classify_file(MAX_READ_BYTES + 1, 10), FileSizeClass::Huge);
        assert_eq!(classify_file(9_000_000, 0), FileSizeClass::Huge);
    }

    #[test]
    fn confirmation_helpers_and_prompt_text() {
        assert!(!needs_large_confirm(500_000, 1_000));
        assert!(needs_large_confirm(1_600_000, 1_000));
        assert!(needs_large_confirm(10_000, 100_001));
        assert!(!needs_large_confirm(MAX_READ_BYTES + 1, 0));
        let prompt = large_file_prompt(3 * 1024 * 1024);
        assert_eq!(prompt, "This file is large (3.0 MB). Open anyway?");
    }

    #[test]
    fn highlight_cap_is_500_kb() {
        assert_eq!(HIGHLIGHT_CAP_BYTES, 500_000);
        assert!(!skip_highlighting(500_000));
        assert!(skip_highlighting(500_001));
        assert!(skip_highlighting(2_000_000));
        assert!(!skip_highlighting(0));
    }
}
