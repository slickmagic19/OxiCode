use std::path::{Path, PathBuf};

use crate::util::is_likely_binary;

pub const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_SEARCH_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_INDEX_FILES: usize = 25_000;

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

/// Flatten a workspace into relative file paths for quick-open.
pub fn index_files(root: &Path, max: usize) -> Vec<String> {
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
                if !is_ignored_dir(&name) && !name.starts_with(".git") {
                    stack.push(path);
                }
            } else if meta.is_file() {
                if let Ok(rel) = path.strip_prefix(root) {
                    files.push(rel.to_string_lossy().replace('\\', "/"));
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
    let mut hits = Vec::new();
    if query.is_empty() {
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
    let index = index_files(root, MAX_INDEX_FILES);
    for rel in index {
        if hits.len() >= max_hits {
            break;
        }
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
}
