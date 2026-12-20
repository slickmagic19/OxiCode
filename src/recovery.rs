//! Crash recovery for unsaved edits. Dirty buffers are snapshotted every few
//! seconds; a clean exit clears the snapshot so normal launches stay quiet.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    workspace: String,
    files: Vec<FileSnapshot>,
}

#[derive(Serialize, Deserialize)]
struct FileSnapshot {
    path: String,
    text: String,
}

pub fn dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("OXICODE_RECOVERY_DIR") {
        return PathBuf::from(custom);
    }
    crate::config::Settings::dir().join("recovery")
}

fn snapshot_path() -> PathBuf {
    dir().join("session.json")
}

pub fn save(workspace: &Path, files: &[(PathBuf, String)]) {
    let mut total = 0usize;
    let mut out = Vec::new();
    for (path, text) in files {
        if text.len() > MAX_FILE_BYTES {
            continue;
        }
        total += text.len();
        if total > MAX_TOTAL_BYTES {
            break;
        }
        out.push(FileSnapshot {
            path: path.to_string_lossy().to_string(),
            text: text.clone(),
        });
    }
    if out.is_empty() {
        clear();
        return;
    }
    let snapshot = Snapshot {
        workspace: workspace.to_string_lossy().to_string(),
        files: out,
    };
    let Ok(json) = serde_json::to_string(&snapshot) else {
        return;
    };
    let dir = dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let tmp = dir.join("session.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, snapshot_path());
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(snapshot_path());
    let _ = std::fs::remove_file(dir().join("session.tmp"));
}

/// Snapshots to restore for `workspace`, if any. The snapshot is consumed so a
/// second launch never resurrects the same edits.
pub fn take_pending(workspace: Option<&Path>) -> Vec<(PathBuf, String)> {
    let Some(workspace) = workspace else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(snapshot_path()) else {
        return Vec::new();
    };
    clear();
    let Ok(snapshot) = serde_json::from_str::<Snapshot>(&text) else {
        return Vec::new();
    };
    if !same_path(Path::new(&snapshot.workspace), workspace) {
        return Vec::new();
    }
    snapshot
        .files
        .into_iter()
        .map(|f| (PathBuf::from(f.path), f.text))
        .filter(|(p, _)| p.is_file())
        .collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxicode-recovery-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("OXICODE_RECOVERY_DIR", dir.join("recovery"));
        dir
    }

    #[test]
    fn round_trip_consume_and_clear() {
        let root = temp("round");
        let file = root.join("a.rs");
        std::fs::write(&file, "old").unwrap();
        save(&root, &[(file.clone(), "new text".into())]);
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        assert!(take_pending(Some(&other)).is_empty());
        save(&root, &[(file.clone(), "new text".into())]);
        let pending = take_pending(Some(&root));
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].1, "new text");
        assert!(take_pending(Some(&root)).is_empty());

        save(&root, &[(file, "y".into())]);
        assert!(snapshot_path().exists());
        clear();
        assert!(!snapshot_path().exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
