//! Per-turn agent checkpoints.
//!
//! Before a prompt is sent, the files the run could touch (open buffers plus
//! the workspace index) are read into a turn baseline. As the run reports the
//! files it edits, each file's pre-turn content is pinned into the turn's
//! checkpoint. Reverting a turn writes those contents back, deletes files the
//! agent created, and reloads any open editor buffers.

use crate::agent::types::Message;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Turns kept in memory for Revert.
pub const MAX_TURNS: usize = 10;
/// Largest single file captured into a baseline.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Total bytes one turn's baseline may hold.
pub const MAX_TOTAL_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreTurn {
    /// The file existed with this content before the turn.
    Content(Vec<u8>),
    /// The file did not exist before the turn; reverting removes it.
    Absent,
}

#[derive(Clone, Debug)]
pub struct ChangedFile {
    pub path: PathBuf,
    /// Path as shown to the person (workspace-relative when possible).
    pub rel: String,
    pub before: PreTurn,
}

#[derive(Clone, Debug)]
pub struct TurnCheckpoint {
    pub id: u64,
    pub session: Option<String>,
    /// First characters of the prompt that opened the turn, used to match the
    /// checkpoint back to its user card in the transcript.
    pub prompt_head: String,
    /// Message count when the prompt was sent: the run's own messages start here.
    pub anchor: usize,
    pre: HashMap<String, Vec<u8>>,
    existed: HashSet<String>,
    pub files: Vec<ChangedFile>,
}

/// What the transcript needs to offer "Revert this turn".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnCheckpointView {
    pub id: u64,
    pub prompt_head: String,
    /// Display paths of the files the turn changed.
    pub files: Vec<String>,
}

pub struct RevertOutcome {
    /// Display names of the files restored or removed.
    pub files: Vec<String>,
    /// Absolute paths that changed on disk, for reloading open buffers.
    pub paths: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Checkpoints {
    turns: Vec<TurnCheckpoint>,
    next_id: u64,
}

/// Lookup key for a path: Windows paths compare case-insensitively and may
/// mix separators between the index and the agent's tool input.
fn key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn capture(
    path: &Path,
    pre: &mut HashMap<String, Vec<u8>>,
    existed: &mut HashSet<String>,
    total: &mut usize,
) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if !meta.is_file() {
        return;
    }
    // Remember the file existed even when it is too large to snapshot, so a
    // revert never mistakes it for a file the agent created.
    let k = key(path);
    existed.insert(k.clone());
    if meta.len() > MAX_FILE_BYTES || pre.contains_key(&k) {
        return;
    }
    let len = meta.len() as usize;
    if total.saturating_add(len) > MAX_TOTAL_BYTES {
        return;
    }
    if let Ok(bytes) = std::fs::read(path) {
        *total += bytes.len();
        pre.insert(k, bytes);
    }
}

fn resolve(root: Option<&Path>, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else if let Some(root) = root {
        root.join(p)
    } else {
        p
    }
}

fn display_rel(root: Option<&Path>, abs: &Path, raw: &str) -> String {
    if let Some(root) = root {
        if let Ok(rel) = abs.strip_prefix(root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    raw.replace('\\', "/")
}

/// The prompt key stored on a checkpoint and matched in the transcript.
pub fn prompt_head(text: &str) -> String {
    text.trim().chars().take(80).collect()
}

impl Checkpoints {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn turns(&self) -> &[TurnCheckpoint] {
        &self.turns
    }

    pub fn len(&self) -> usize {
        self.turns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// Snapshot the files a run could touch before a prompt is sent.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_turn(
        &mut self,
        session: Option<String>,
        prompt: &str,
        root: Option<&Path>,
        index: &[String],
        open_paths: &[PathBuf],
        anchor: usize,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut pre = HashMap::new();
        let mut existed = HashSet::new();
        let mut total = 0usize;
        for path in open_paths {
            capture(path, &mut pre, &mut existed, &mut total);
        }
        if let Some(root) = root {
            for rel in index {
                capture(&root.join(rel), &mut pre, &mut existed, &mut total);
            }
        }
        self.turns.push(TurnCheckpoint {
            id,
            session,
            prompt_head: prompt_head(prompt),
            anchor,
            pre,
            existed,
            files: Vec::new(),
        });
        while self.turns.len() > MAX_TURNS {
            self.turns.remove(0);
        }
        id
    }

    /// Fold the files edited by the current turn's messages into its
    /// checkpoint. Returns how many new files were recorded.
    pub fn observe(
        &mut self,
        session: Option<&str>,
        messages: &[Message],
        root: Option<&Path>,
    ) -> usize {
        let Some(turn) = self.turns.last_mut() else {
            return 0;
        };
        if let (Some(turn_session), Some(session)) = (turn.session.as_deref(), session) {
            if turn_session != session {
                return 0;
            }
        }
        let start = turn.anchor.min(messages.len());
        let changes = crate::ui::agent_panel::derive_changes(&messages[start..]);
        let mut added = 0;
        for change in changes {
            let abs = resolve(root, &change.path);
            let k = key(&abs);
            if turn.files.iter().any(|f| key(&f.path) == k) {
                continue;
            }
            let before = if let Some(bytes) = turn.pre.get(&k) {
                PreTurn::Content(bytes.clone())
            } else if turn.existed.contains(&k) {
                // The file was there but too large (or over budget) to snapshot.
                continue;
            } else {
                PreTurn::Absent
            };
            let rel = display_rel(root, &abs, &change.path);
            turn.files.push(ChangedFile {
                path: abs,
                rel,
                before,
            });
            added += 1;
        }
        added
    }

    /// What `path` held when the newest matching turn began: `None` when no
    /// checkpoint covers it (or it was too large to snapshot).
    pub fn pre_for(&self, session: Option<&str>, path: &Path) -> Option<PreTurn> {
        let k = key(path);
        for turn in self.turns.iter().rev() {
            if let (Some(a), Some(b)) = (turn.session.as_deref(), session) {
                if a != b {
                    continue;
                }
            }
            if let Some(bytes) = turn.pre.get(&k) {
                return Some(PreTurn::Content(bytes.clone()));
            }
            if turn.existed.contains(&k) {
                return None;
            }
            return Some(PreTurn::Absent);
        }
        None
    }

    /// Checkpoints that have files to restore, for the active session.
    pub fn view_for(&self, session: Option<&str>) -> Vec<TurnCheckpointView> {
        self.turns
            .iter()
            .filter(|t| !t.files.is_empty())
            .filter(|t| match (t.session.as_deref(), session) {
                (Some(a), Some(b)) => a == b,
                (None, _) => true,
                (Some(_), None) => false,
            })
            .map(|t| TurnCheckpointView {
                id: t.id,
                prompt_head: t.prompt_head.clone(),
                files: t.files.iter().map(|f| f.rel.clone()).collect(),
            })
            .collect()
    }

    /// Restore the files a turn changed to their pre-turn state and drop the
    /// checkpoint. Returns the files restored and the paths to reload.
    pub fn revert(&mut self, id: u64) -> Result<RevertOutcome, String> {
        let Some(pos) = self.turns.iter().position(|t| t.id == id) else {
            return Err("That turn is no longer checkpointed".into());
        };
        let turn = self.turns[pos].clone();
        let mut files = Vec::new();
        let mut paths = Vec::new();
        for f in &turn.files {
            match &f.before {
                PreTurn::Content(bytes) => {
                    if let Some(parent) = f.path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    std::fs::write(&f.path, bytes)
                        .map_err(|e| format!("Could not restore {}: {e}", f.rel))?;
                }
                PreTurn::Absent => {
                    if f.path.exists() {
                        std::fs::remove_file(&f.path)
                            .map_err(|e| format!("Could not remove {}: {e}", f.rel))?;
                    }
                }
            }
            files.push(f.rel.clone());
            paths.push(f.path.clone());
        }
        self.turns.remove(pos);
        Ok(RevertOutcome { files, paths })
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// Reload open editor buffers from disk for the paths a revert touched.
pub fn reload_buffers(open: &mut [crate::ui::editor_view::OpenFile], paths: &[PathBuf]) {
    for file in open.iter_mut() {
        let Some(path) = file.buffer.path.clone() else {
            continue;
        };
        if !paths.iter().any(|p| same_path(p, &path)) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        file.buffer = crate::editor::Buffer::from_text(Some(path), &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::Message;
    use serde_json::json;

    fn tmpdir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxicode-ckpt-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn edit_message(path: &Path) -> Message {
        let msg: Message = serde_json::from_value(json!({
            "info": { "role": "assistant" },
            "parts": [{
                "type": "tool",
                "tool": "edit",
                "state": {
                    "status": "completed",
                    "input": {
                        "filePath": path.to_string_lossy(),
                        "oldString": "before",
                        "newString": "after"
                    }
                }
            }]
        }))
        .unwrap();
        msg
    }

    fn user_message(text: &str) -> Message {
        serde_json::from_value(json!({
            "info": { "role": "user" },
            "parts": [{ "type": "text", "text": text }]
        }))
        .unwrap()
    }

    #[test]
    fn capture_and_revert_round_trip() {
        let dir = tmpdir("roundtrip");
        let a = dir.join("a.rs");
        let b = dir.join("b.rs");
        let created = dir.join("new.rs");
        std::fs::write(&a, "before a").unwrap();
        std::fs::write(&b, "before b").unwrap();
        let mut ck = Checkpoints::new();
        let id = ck.begin_turn(
            Some("s1".into()),
            "change a and create new",
            Some(&dir),
            &["a.rs".into(), "b.rs".into()],
            &[a.clone()],
            0,
        );
        std::fs::write(&a, "after a").unwrap();
        std::fs::write(&created, "fresh").unwrap();
        let messages = vec![
            user_message("change a and create new"),
            edit_message(&a),
            edit_message(&created),
        ];
        assert_eq!(ck.observe(Some("s1"), &messages, Some(&dir)), 2);
        let view = ck.view_for(Some("s1"));
        assert_eq!(view.len(), 1);
        assert_eq!(view[0].files.len(), 2);
        let out = ck.revert(id).unwrap();
        assert_eq!(out.files.len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "before a");
        assert!(!created.exists(), "files the agent created are removed");
        assert!(ck.view_for(Some("s1")).is_empty());
        assert!(ck.revert(id).is_err(), "a reverted turn is gone");
    }

    #[test]
    fn oversized_files_are_skipped_and_left_alone() {
        let dir = tmpdir("oversize");
        let big = dir.join("big.bin");
        std::fs::write(&big, vec![b'x'; (MAX_FILE_BYTES + 10) as usize]).unwrap();
        let mut ck = Checkpoints::new();
        let id = ck.begin_turn(None, "touch big", Some(&dir), &["big.bin".into()], &[], 0);
        let messages = vec![edit_message(&big)];
        ck.observe(None, &messages, Some(&dir));
        let out = ck.revert(id).unwrap();
        assert!(
            out.files.is_empty(),
            "over-sized files are not checkpointed"
        );
        assert_eq!(
            std::fs::metadata(&big).unwrap().len(),
            MAX_FILE_BYTES + 10,
            "an uncheckpointed file is never rewritten"
        );
    }

    #[test]
    fn keeps_only_the_newest_turns() {
        let dir = tmpdir("bounded");
        let mut ck = Checkpoints::new();
        for i in 0..(MAX_TURNS + 5) {
            ck.begin_turn(None, &format!("turn {i}"), Some(&dir), &[], &[], i);
        }
        assert_eq!(ck.len(), MAX_TURNS);
        assert_eq!(ck.turns().first().unwrap().anchor, 5);
    }

    #[test]
    fn revert_reloads_open_buffers() {
        let dir = tmpdir("reload");
        let a = dir.join("a.rs");
        std::fs::write(&a, "before").unwrap();
        let mut open = vec![crate::ui::editor_view::OpenFile::new(
            crate::editor::Buffer::from_text(Some(a.clone()), "after"),
        )];
        crate::checkpoints::reload_buffers(&mut open, &[a.clone()]);
        assert_eq!(open[0].buffer.text(), "before");
    }
}
