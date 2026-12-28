//! Undo-delete: deleted files and folders are moved under
//! `LOCALAPPDATA/OxiCode/trash/<timestamp>-<name>` and tracked by a small JSON
//! index so the Trash view can restore them or remove them for good.
//!
//! The `_in` variants take the trash folder explicitly so tests can use a
//! temp directory without touching the person's real trash.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const INDEX_NAME: &str = "index.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrashItem {
    /// Folder name inside the trash root: `<timestamp>-<name>` (with a suffix
    /// when two items share a name in the same second).
    pub id: String,
    /// File or folder name the item had before it was trashed.
    pub name: String,
    /// Absolute path the item is restored to.
    pub original: PathBuf,
    /// Unix seconds when the item was trashed.
    pub deleted_at: u64,
    pub is_dir: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct TrashIndex {
    items: Vec<TrashItem>,
}

/// `LOCALAPPDATA/OxiCode/trash`, or `OXICODE_TRASH_DIR` when set.
pub fn dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("OXICODE_TRASH_DIR") {
        return PathBuf::from(custom);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OxiCode").join("trash")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Where the trashed payload sits inside the trash root.
pub fn payload_path_in(trash_dir: &Path, item: &TrashItem) -> PathBuf {
    trash_dir.join(&item.id).join(&item.name)
}

fn load_index(trash_dir: &Path) -> TrashIndex {
    std::fs::read_to_string(trash_dir.join(INDEX_NAME))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_index(trash_dir: &Path, index: &TrashIndex) -> Result<(), String> {
    std::fs::create_dir_all(trash_dir).map_err(|e| format!("{}: {e}", trash_dir.display()))?;
    let json = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
    let tmp = trash_dir.join("index.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, trash_dir.join(INDEX_NAME))
        .map_err(|e| format!("{}: {e}", trash_dir.join(INDEX_NAME).display()))
}

fn unique_id(trash_dir: &Path, stamp: u64, name: &str) -> String {
    let base = format!("{stamp}-{name}");
    if !trash_dir.join(&base).exists() {
        return base;
    }
    for n in 2..10_000 {
        let candidate = format!("{base}-{n}");
        if !trash_dir.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{base}-{}", now())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries.flatten() {
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Rename when possible, falling back to copy + delete across volumes.
fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        copy_tree(from, to)?;
        std::fs::remove_dir_all(from).map_err(|e| format!("{}: {e}", from.display()))
    } else {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(from, to).map_err(|e| format!("{}: {e}", from.display()))?;
        std::fs::remove_file(from).map_err(|e| format!("{}: {e}", from.display()))
    }
}

/// Move a file or folder into the default local trash.
pub fn move_to_trash(path: &Path) -> Result<TrashItem, String> {
    move_to_trash_in(&dir(), path)
}

/// Move a file or folder into `trash_dir`, indexing its original path and the
/// time it was deleted.
pub fn move_to_trash_in(trash_dir: &Path, path: &Path) -> Result<TrashItem, String> {
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "Cannot trash the workspace root".to_string())?;
    let is_dir = path.is_dir();
    let original = absolute(path);
    let deleted_at = now();
    let id = unique_id(trash_dir, deleted_at, &name);
    let item_dir = trash_dir.join(&id);
    let payload = item_dir.join(&name);
    std::fs::create_dir_all(&item_dir).map_err(|e| format!("{}: {e}", item_dir.display()))?;
    if let Err(e) = move_path(path, &payload) {
        let _ = std::fs::remove_dir_all(&item_dir);
        return Err(format!("Move to Trash failed: {e}"));
    }
    let item = TrashItem {
        id,
        name,
        original,
        deleted_at,
        is_dir,
    };
    let mut index = load_index(trash_dir);
    index.items.push(item.clone());
    if let Err(e) = save_index(trash_dir, &index) {
        let _ = move_path(&payload, path);
        let _ = std::fs::remove_dir_all(&item_dir);
        return Err(e);
    }
    Ok(item)
}

/// Trash entries, newest first, skipping any whose payload is gone.
pub fn list() -> Vec<TrashItem> {
    list_in(&dir())
}

pub fn list_in(trash_dir: &Path) -> Vec<TrashItem> {
    let index = load_index(trash_dir);
    let mut items: Vec<TrashItem> = index
        .items
        .into_iter()
        .filter(|item| payload_path_in(trash_dir, item).exists())
        .collect();
    items.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    items
}

/// A free path beside `target` for a restore that would collide:
/// `note.txt` -> `note (restored).txt` -> `note (restored 2).txt`.
pub fn restore_candidate(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let parent = target.parent().unwrap_or_else(|| Path::new(""));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let as_path = Path::new(&name);
    let (stem, ext) = match as_path.extension() {
        Some(ext) if !target.is_dir() => (
            as_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| name.clone()),
            format!(".{}", ext.to_string_lossy()),
        ),
        _ => (name.clone(), String::new()),
    };
    for n in 0..10_000u32 {
        let suffix = if n == 0 {
            " (restored)".to_string()
        } else {
            format!(" (restored {})", n + 1)
        };
        let candidate = parent.join(format!("{stem}{suffix}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem} (restored 10000){ext}"))
}

/// Move a trashed item back to its original path, recreating parent folders
/// and picking a free name when something already sits there.
pub fn restore(id: &str) -> Result<PathBuf, String> {
    restore_in(&dir(), id)
}

pub fn restore_in(trash_dir: &Path, id: &str) -> Result<PathBuf, String> {
    let mut index = load_index(trash_dir);
    let pos = index
        .items
        .iter()
        .position(|item| item.id == id)
        .ok_or_else(|| "That item is no longer in the Trash".to_string())?;
    let item = index.items[pos].clone();
    let payload = payload_path_in(trash_dir, &item);
    if !payload.exists() {
        index.items.remove(pos);
        let _ = save_index(trash_dir, &index);
        return Err(format!("{} is missing from the Trash", item.name));
    }
    if let Some(parent) = item.original.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let target = restore_candidate(&item.original);
    move_path(&payload, &target).map_err(|e| format!("Restore failed: {e}"))?;
    let _ = std::fs::remove_dir_all(trash_dir.join(&item.id));
    index.items.remove(pos);
    save_index(trash_dir, &index)?;
    Ok(target)
}

/// Permanently delete one trashed item. There is no way back.
pub fn delete_permanently(id: &str) -> Result<(), String> {
    delete_permanently_in(&dir(), id)
}

pub fn delete_permanently_in(trash_dir: &Path, id: &str) -> Result<(), String> {
    let mut index = load_index(trash_dir);
    let pos = index
        .items
        .iter()
        .position(|item| item.id == id)
        .ok_or_else(|| "That item is no longer in the Trash".to_string())?;
    let item_dir = trash_dir.join(&index.items[pos].id);
    if item_dir.exists() {
        std::fs::remove_dir_all(&item_dir).map_err(|e| format!("Delete failed: {e}"))?;
    }
    index.items.remove(pos);
    save_index(trash_dir, &index)
}

/// Readable timestamp, e.g. `2026-12-28 14:30:05`.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxicode-trash-{tag}-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn trash_restore_round_trip_and_index() {
        let root = temp_dir("round");
        let trash_dir = root.join("trash");
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        let file = workspace.join("src/notes.txt");
        std::fs::write(&file, "hello world").unwrap();

        let item = move_to_trash_in(&trash_dir, &file).unwrap();
        assert!(!file.exists());
        assert!(trash_dir.join(&item.id).join("notes.txt").exists());
        assert_eq!(item.original, absolute(&file));
        assert_eq!(item.name, "notes.txt");
        assert!(!item.is_dir);
        assert!(item.deleted_at > 0);

        let index: TrashIndex =
            serde_json::from_str(&std::fs::read_to_string(trash_dir.join("index.json")).unwrap())
                .unwrap();
        assert_eq!(index.items.len(), 1);
        assert_eq!(index.items[0], item);

        let listed = list_in(&trash_dir);
        assert_eq!(listed, vec![item.clone()]);

        let restored = restore_in(&trash_dir, &item.id).unwrap();
        assert_eq!(restored, file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello world");
        assert!(list_in(&trash_dir).is_empty());
        assert!(!trash_dir.join(&item.id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trash_restore_collision_and_folders() {
        let root = temp_dir("collision");
        let trash_dir = root.join("trash");
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("deep/nested")).unwrap();
        let folder = workspace.join("deep/nested");
        std::fs::write(folder.join("a.txt"), "a").unwrap();
        std::fs::write(folder.join("b.txt"), "b").unwrap();

        let item = move_to_trash_in(&trash_dir, &folder).unwrap();
        assert!(item.is_dir);
        assert!(!folder.exists());

        // A new folder now sits at the original path, so restore must dodge it.
        std::fs::create_dir_all(workspace.join("deep/nested")).unwrap();
        std::fs::write(workspace.join("deep/nested/new.txt"), "new").unwrap();

        let restored = restore_in(&trash_dir, &item.id).unwrap();
        assert_eq!(restored, workspace.join("deep/nested (restored)"));
        assert_eq!(
            std::fs::read_to_string(restored.join("a.txt")).unwrap(),
            "a"
        );
        assert_eq!(
            std::fs::read_to_string(restored.join("b.txt")).unwrap(),
            "b"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join("deep/nested/new.txt")).unwrap(),
            "new"
        );
        assert!(list_in(&trash_dir).is_empty());

        // Restoring a file collision gets a numbered suffix as well.
        let file = workspace.join("note.txt");
        std::fs::write(&file, "v1").unwrap();
        let item = move_to_trash_in(&trash_dir, &file).unwrap();
        std::fs::write(&file, "v2").unwrap();
        let item2 = move_to_trash_in(&trash_dir, &file).unwrap();
        assert_ne!(item.id, item2.id);
        std::fs::write(&file, "v3").unwrap();
        let restored = restore_in(&trash_dir, &item2.id).unwrap();
        assert_eq!(restored, workspace.join("note (restored).txt"));
        assert_eq!(std::fs::read_to_string(&restored).unwrap(), "v2");
        let restored = restore_in(&trash_dir, &item.id).unwrap();
        assert_eq!(restored, workspace.join("note (restored 2).txt"));
        assert_eq!(std::fs::read_to_string(&restored).unwrap(), "v1");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trash_restore_recreates_parent_dirs_and_deletes_permanently() {
        let root = temp_dir("perm");
        let trash_dir = root.join("trash");
        let workspace = root.join("ws");
        std::fs::create_dir_all(workspace.join("gone")).unwrap();
        let file = workspace.join("gone/file.rs");
        std::fs::write(&file, "fn main() {}").unwrap();

        let item = move_to_trash_in(&trash_dir, &file).unwrap();
        std::fs::remove_dir_all(workspace.join("gone")).unwrap();
        let restored = restore_in(&trash_dir, &item.id).unwrap();
        assert_eq!(restored, file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fn main() {}");

        let item = move_to_trash_in(&trash_dir, &file).unwrap();
        delete_permanently_in(&trash_dir, &item.id).unwrap();
        assert!(!trash_dir.join(&item.id).exists());
        assert!(!file.exists());
        assert!(list_in(&trash_dir).is_empty());
        assert!(delete_permanently_in(&trash_dir, &item.id).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn format_time_renders_utc_components() {
        assert_eq!(format_time(0), "1970-01-01 00:00:00");
        assert_eq!(format_time(1_704_067_200), "2024-01-01 00:00:00");
    }
}
