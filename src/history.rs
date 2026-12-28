//! Per-file local history: every editor save records the previous contents of
//! the file under `LOCALAPPDATA/OxiCode/history/<hash-of-path>/<timestamp>.snap`
//! so earlier versions can be previewed and restored.
//!
//! Each file keeps the last [`MAX_VERSIONS`] snapshots; files larger than
//! [`MAX_SNAPSHOT_BYTES`] are skipped. Identical contents are never stored
//! twice in a row.
//!
//! The `_in` variants take the history root explicitly so tests can use a
//! temp directory without touching the person's real history.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_VERSIONS: usize = 20;
pub const MAX_SNAPSHOT_BYTES: u64 = 1024 * 1024;
const INDEX_NAME: &str = "index.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Version {
    /// Snapshot file name inside the per-file history folder.
    pub file: String,
    /// Unix seconds when the snapshot was recorded (just before the save).
    pub saved_at: u64,
    /// Snapshot size in bytes.
    pub size: usize,
}

#[derive(Serialize, Deserialize, Default)]
struct HistoryIndex {
    path: String,
    /// Ordered oldest to newest.
    versions: Vec<Version>,
}

/// `LOCALAPPDATA/OxiCode/history`, or `OXICODE_HISTORY_DIR` when set.
pub fn dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("OXICODE_HISTORY_DIR") {
        return PathBuf::from(custom);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OxiCode").join("history")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn path_key(path: &Path) -> String {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = abs.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// Stable hex folder name for a file path (FNV-1a over the normalized path).
pub fn path_hash(path: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path_key(path).as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn dir_for(path: &Path) -> PathBuf {
    dir_for_in(&dir(), path)
}

pub fn dir_for_in(history_root: &Path, path: &Path) -> PathBuf {
    history_root.join(path_hash(path))
}

fn load_index(file_dir: &Path, path: &Path) -> HistoryIndex {
    if let Ok(text) = std::fs::read_to_string(file_dir.join(INDEX_NAME)) {
        if let Ok(index) = serde_json::from_str::<HistoryIndex>(&text) {
            return index;
        }
    }
    HistoryIndex {
        path: absolute_string(path),
        versions: Vec::new(),
    }
}

fn absolute_string(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

fn save_index(file_dir: &Path, index: &HistoryIndex) -> Result<(), String> {
    let json = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    let tmp = file_dir.join("index.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, file_dir.join(INDEX_NAME))
        .map_err(|e| format!("{}: {e}", file_dir.join(INDEX_NAME).display()))
}

/// Record the current on-disk contents before `path` is overwritten with
/// `new_text`. Skips when the file is new, oversized, unchanged, or identical
/// to the newest snapshot.
pub fn snapshot_before_save(path: &Path, new_text: &str) -> Option<Version> {
    snapshot_before_save_in(&dir(), path, new_text)
}

pub fn snapshot_before_save_in(
    history_root: &Path,
    path: &Path,
    new_text: &str,
) -> Option<Version> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {
        return None;
    }
    let previous = String::from_utf8(bytes).ok()?;
    if previous == new_text {
        return None;
    }
    let file_dir = dir_for_in(history_root, path);
    std::fs::create_dir_all(&file_dir).ok()?;
    let mut index = load_index(&file_dir, path);
    if let Some(last) = index.versions.last() {
        if std::fs::read_to_string(file_dir.join(&last.file))
            .ok()
            .as_deref()
            == Some(previous.as_str())
        {
            return None;
        }
    }
    let stamp = now();
    let mut file = format!("{stamp}.snap");
    let mut n = 2;
    while file_dir.join(&file).exists() {
        file = format!("{stamp}-{n}.snap");
        n += 1;
    }
    let tmp = file_dir.join("snapshot.tmp");
    std::fs::write(&tmp, &previous).ok()?;
    if std::fs::rename(&tmp, file_dir.join(&file)).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    let version = Version {
        file,
        saved_at: stamp,
        size: previous.len(),
    };
    index.versions.push(version.clone());
    while index.versions.len() > MAX_VERSIONS {
        let old = index.versions.remove(0);
        let _ = std::fs::remove_file(file_dir.join(&old.file));
    }
    save_index(&file_dir, &index).ok()?;
    Some(version)
}

/// Recorded versions for `path`, newest first.
pub fn list(path: &Path) -> Vec<Version> {
    list_in(&dir(), path)
}

pub fn list_in(history_root: &Path, path: &Path) -> Vec<Version> {
    let file_dir = dir_for_in(history_root, path);
    let index = load_index(&file_dir, path);
    let mut versions: Vec<Version> = index
        .versions
        .into_iter()
        .filter(|v| file_dir.join(&v.file).is_file())
        .collect();
    versions.reverse();
    versions
}

fn safe_snapshot_name(file: &str) -> bool {
    !file.is_empty()
        && !file.contains(['/', '\\'])
        && !file.contains("..")
        && file.ends_with(".snap")
}

/// Text of one recorded version.
pub fn read(path: &Path, file: &str) -> Option<String> {
    read_in(&dir(), path, file)
}

pub fn read_in(history_root: &Path, path: &Path, file: &str) -> Option<String> {
    if !safe_snapshot_name(file) {
        return None;
    }
    std::fs::read_to_string(dir_for_in(history_root, path).join(file)).ok()
}

/// Write a recorded version back to `path`, returning its contents so open
/// buffers can be reloaded.
pub fn restore(path: &Path, file: &str) -> Result<String, String> {
    restore_in(&dir(), path, file)
}

pub fn restore_in(history_root: &Path, path: &Path, file: &str) -> Result<String, String> {
    let content = read_in(history_root, path, file)
        .ok_or_else(|| "That version is no longer available".to_string())?;
    crate::fs_ops::write_text(path, &content)?;
    Ok(content)
}

/// Readable UTC timestamp, e.g. `2026-12-28 14:30:05`.
pub fn format_time(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        secs / 3_600,
        (secs % 3_600) / 60,
        secs % 60
    )
}

/// Compact byte size for version rows, e.g. `512 B`, `1.4 KB`.
pub fn human_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxicode-history-{tag}-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn snapshot_dedupes_and_skips_unchanged_or_new_files() {
        let root = temp_dir("dedupe");
        let history_root = root.join("history");
        let file = root.join("src/main.rs");
        assert!(snapshot_before_save_in(&history_root, &file, "new").is_none());

        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "v1").unwrap();
        assert!(snapshot_before_save_in(&history_root, &file, "v1").is_none());

        let first = snapshot_before_save_in(&history_root, &file, "v2").unwrap();
        assert_eq!(first.size, 2);
        assert!(first.file.ends_with(".snap"));
        // Saving the same old contents again is a duplicate and is skipped.
        assert!(snapshot_before_save_in(&history_root, &file, "v3").is_none());

        std::fs::write(&file, "v2").unwrap();
        let second = snapshot_before_save_in(&history_root, &file, "v3").unwrap();
        assert_ne!(first.file, second.file);
        let versions = list_in(&history_root, &file);
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].file, second.file);
        assert_eq!(versions[1].file, first.file);
        assert_eq!(
            read_in(&history_root, &file, &second.file).as_deref(),
            Some("v2")
        );
        assert_eq!(
            read_in(&history_root, &file, &first.file).as_deref(),
            Some("v1")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_caps_at_twenty_versions_and_skips_large_files() {
        let root = temp_dir("cap");
        let history_root = root.join("history");
        let file = root.join("big.txt");
        std::fs::write(&file, "seed").unwrap();
        for n in 0..25 {
            std::fs::write(&file, format!("content {n}")).unwrap();
            assert!(snapshot_before_save_in(&history_root, &file, "next").is_some());
        }
        let versions = list_in(&history_root, &file);
        assert_eq!(versions.len(), MAX_VERSIONS);
        assert_eq!(
            read_in(&history_root, &file, &versions[0].file).as_deref(),
            Some("content 24")
        );
        assert_eq!(
            read_in(&history_root, &file, &versions[19].file).as_deref(),
            Some("content 5")
        );
        let dir = dir_for_in(&history_root, &file);
        let snaps = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".snap"))
            .count();
        assert_eq!(snaps, MAX_VERSIONS);

        let large = root.join("large.txt");
        std::fs::write(&large, vec![b'a'; MAX_SNAPSHOT_BYTES as usize + 1]).unwrap();
        assert!(snapshot_before_save_in(&history_root, &large, "small").is_none());
        assert!(list_in(&history_root, &large).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_writes_content_and_recreates_dirs() {
        let root = temp_dir("restore");
        let history_root = root.join("history");
        let file = root.join("nested/file.txt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "old contents").unwrap();
        let version = snapshot_before_save_in(&history_root, &file, "new contents").unwrap();
        std::fs::write(&file, "new contents").unwrap();

        let content = restore_in(&history_root, &file, &version.file).unwrap();
        assert_eq!(content, "old contents");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old contents");

        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        restore_in(&history_root, &file, &version.file).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old contents");
        assert!(restore_in(&history_root, &file, "../escape.snap").is_err());
        assert!(restore_in(&history_root, &file, "missing.snap").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshots_are_scoped_per_path_and_hash_is_stable() {
        let root = temp_dir("scope");
        let history_root = root.join("history");
        let a = root.join("a.txt");
        let b = root.join("b.txt");
        std::fs::write(&a, "a old").unwrap();
        std::fs::write(&b, "b old").unwrap();
        snapshot_before_save_in(&history_root, &a, "a new").unwrap();
        snapshot_before_save_in(&history_root, &b, "b new").unwrap();
        assert_ne!(path_hash(&a), path_hash(&b));
        assert_eq!(path_hash(&a), path_hash(&a));
        assert_eq!(list_in(&history_root, &a).len(), 1);
        assert_eq!(list_in(&history_root, &b).len(), 1);
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
        let _ = std::fs::remove_dir_all(&root);
    }
}
