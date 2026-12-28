//! Pending-edit overlay.
//!
//! The agent edits the workspace through its own tool runner, which writes
//! straight to disk. To let the person review every change before it lands,
//! the overlay snaps the pre-edit content back onto disk as soon as an edit
//! completes, keeping the agent's result in memory. Apply writes it back;
//! Reject throws it away. Pre-turn checkpoints keep working because the
//! restored file is exactly what the turn started with.

use crate::agent::types::Message;
use crate::checkpoints::{Checkpoints, PreTurn};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const FILE_TOOLS: [&str; 8] = [
    "edit",
    "write",
    "patch",
    "multiedit",
    "apply_patch",
    "applypatch",
    "str_replace",
    "create",
];

#[derive(Clone, Debug)]
pub struct PendingEdit {
    pub id: u64,
    pub session: Option<String>,
    pub path: PathBuf,
    pub rel: String,
    pub before: PreTurn,
    pub after: Vec<u8>,
    pub added: usize,
    pub removed: usize,
}

impl PendingEdit {
    pub fn is_created(&self) -> bool {
        matches!(self.before, PreTurn::Absent)
    }

    pub fn name(&self) -> &str {
        self.rel.rsplit(['/', '\\']).next().unwrap_or(&self.rel)
    }
}

#[derive(Default)]
pub struct PendingEdits {
    edits: Vec<PendingEdit>,
    seen: HashSet<String>,
    next_id: u64,
}

fn key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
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

fn field<'a>(input: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .filter(|s| !s.trim().is_empty())
}

fn diff_stat(before: &[u8], after: &[u8]) -> (usize, usize) {
    let before_text = String::from_utf8_lossy(before);
    let after_text = String::from_utf8_lossy(after);
    let a: Vec<&str> = before_text.lines().collect();
    let b: Vec<&str> = after_text.lines().collect();
    let added = b.iter().filter(|line| !a.contains(line)).count();
    let removed = a.iter().filter(|line| !b.contains(line)).count();
    (added, removed)
}

fn read_bytes(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

impl PendingEdits {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn edits(&self) -> &[PendingEdit] {
        &self.edits
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn len(&self) -> usize {
        self.edits.len()
    }

    pub fn for_session(&self, session: Option<&str>) -> Vec<&PendingEdit> {
        self.edits
            .iter()
            .filter(|e| match (e.session.as_deref(), session) {
                (Some(a), Some(b)) => a == b,
                (Some(_), None) => false,
                _ => true,
            })
            .collect()
    }

    /// Put the pre-edit content back on disk for `path` and hold `after` in
    /// the pending overlay. Re-staging the same path updates its pending
    /// result and keeps the original baseline.
    pub fn stage(
        &mut self,
        session: Option<&str>,
        path: PathBuf,
        rel: String,
        before: PreTurn,
        after: Vec<u8>,
    ) -> Option<u64> {
        if let PreTurn::Content(bytes) = &before {
            if bytes == &after {
                return None;
            }
        }
        Self::restore(&path, &before);
        let k = key(&path);
        if let Some(existing) = self.edits.iter_mut().find(|e| key(&e.path) == k) {
            let (added, removed) = diff_stat(Self::before_bytes(&existing.before), &after);
            existing.after = after;
            existing.added = added;
            existing.removed = removed;
            if session.is_some() {
                existing.session = session.map(str::to_string);
            }
            return Some(existing.id);
        }
        let (added, removed) = diff_stat(Self::before_bytes(&before), &after);
        let id = self.next_id;
        self.next_id += 1;
        self.edits.push(PendingEdit {
            id,
            session: session.map(str::to_string),
            path,
            rel,
            before,
            after,
            added,
            removed,
        });
        Some(id)
    }

    fn before_bytes(before: &PreTurn) -> &[u8] {
        match before {
            PreTurn::Content(bytes) => bytes,
            PreTurn::Absent => &[],
        }
    }

    fn restore(path: &Path, before: &PreTurn) {
        match before {
            PreTurn::Content(bytes) => {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(path, bytes);
            }
            PreTurn::Absent => {
                if path.exists() {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }

    /// Watch the transcript for completed file-editing tool parts and stage
    /// every change that is not on disk-original yet.
    pub fn observe(
        &mut self,
        session: Option<&str>,
        messages: &[Message],
        root: Option<&Path>,
        checkpoints: &Checkpoints,
    ) -> usize {
        let mut captured = 0;
        for (mi, msg) in messages.iter().enumerate() {
            for (pi, part) in msg.parts.iter().enumerate() {
                let Some(tool) = part.tool.as_deref() else {
                    continue;
                };
                if !FILE_TOOLS.contains(&tool.to_lowercase().as_str()) {
                    continue;
                }
                let Some(state) = part.state.as_ref() else {
                    continue;
                };
                let status = state.status.to_lowercase();
                if status.contains("run")
                    || status.contains("pending")
                    || status.contains("start")
                    || status.contains("error")
                    || status.contains("fail")
                {
                    continue;
                }
                let Some(raw_path) = field(&state.input, &["filePath", "path", "file", "filename"])
                else {
                    continue;
                };
                let call = part.call_id.as_deref().unwrap_or("");
                let fingerprint = format!(
                    "{}|{}|{}|{}|{}|{}",
                    session.unwrap_or(""),
                    mi,
                    pi,
                    call,
                    raw_path,
                    tool
                );
                if self.seen.contains(&fingerprint) {
                    continue;
                }
                self.seen.insert(fingerprint);
                let abs = resolve(root, raw_path);
                let Some(after) = read_bytes(&abs) else {
                    continue;
                };
                let k = key(&abs);
                let before = if let Some(existing) = self.edits.iter().find(|e| key(&e.path) == k) {
                    existing.before.clone()
                } else if let Some(pre) = checkpoints.pre_for(session, &abs) {
                    pre
                } else {
                    let old = field(&state.input, &["oldString", "old_string", "old"]);
                    let new = field(&state.input, &["newString", "new_string", "new"]);
                    match (old, new) {
                        (Some(old), Some(new)) => {
                            let text = String::from_utf8_lossy(&after);
                            if let Some(pos) = text.find(new) {
                                let mut prev = String::new();
                                prev.push_str(&text[..pos]);
                                prev.push_str(old);
                                prev.push_str(&text[pos + new.len()..]);
                                PreTurn::Content(prev.into_bytes())
                            } else if status.contains("complete") {
                                PreTurn::Content(after.clone())
                            } else {
                                continue;
                            }
                        }
                        (None, None)
                            if tool.eq_ignore_ascii_case("write")
                                || tool.eq_ignore_ascii_case("create") =>
                        {
                            PreTurn::Absent
                        }
                        _ => PreTurn::Content(after.clone()),
                    }
                };
                let rel = display_rel(root, &abs, raw_path);
                if self.stage(session, abs, rel, before, after).is_some() {
                    captured += 1;
                }
            }
        }
        captured
    }

    fn take(&mut self, id: u64) -> Option<PendingEdit> {
        let pos = self.edits.iter().position(|e| e.id == id)?;
        Some(self.edits.remove(pos))
    }

    /// Write the agent's content to disk and drop the pending edit.
    pub fn apply(&mut self, id: u64) -> Result<PendingEdit, String> {
        let edit = self
            .take(id)
            .ok_or_else(|| "That pending edit is no longer waiting".to_string())?;
        if let Some(parent) = edit.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&edit.path, &edit.after)
            .map_err(|e| format!("Could not write {}: {e}", edit.rel))?;
        Ok(edit)
    }

    /// Drop the pending edit; the pre-edit file is already back on disk.
    pub fn reject(&mut self, id: u64) -> Result<PendingEdit, String> {
        let edit = self
            .take(id)
            .ok_or_else(|| "That pending edit is no longer waiting".to_string())?;
        Self::restore(&edit.path, &edit.before);
        Ok(edit)
    }

    pub fn apply_all(&mut self, session: Option<&str>) -> (Vec<PendingEdit>, Vec<String>) {
        let ids: Vec<u64> = self
            .for_session(session)
            .into_iter()
            .map(|e| e.id)
            .collect();
        let mut done = Vec::new();
        let mut errors = Vec::new();
        for id in ids {
            match self.apply(id) {
                Ok(edit) => done.push(edit),
                Err(err) => errors.push(err),
            }
        }
        (done, errors)
    }

    pub fn reject_all(&mut self, session: Option<&str>) -> Vec<PendingEdit> {
        let ids: Vec<u64> = self
            .for_session(session)
            .into_iter()
            .map(|e| e.id)
            .collect();
        let mut done = Vec::new();
        for id in ids {
            if let Ok(edit) = self.reject(id) {
                done.push(edit);
            }
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmpdir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oxicode-pending-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn edit_message(path: &Path, old: &str, new: &str) -> Message {
        serde_json::from_value(json!({
            "info": {"role": "assistant"},
            "parts": [{
                "type": "tool",
                "tool": "edit",
                "callID": "call_1",
                "state": {
                    "status": "completed",
                    "input": {
                        "filePath": path.to_string_lossy(),
                        "oldString": old,
                        "newString": new
                    }
                }
            }]
        }))
        .unwrap()
    }

    #[test]
    fn stage_restores_original_and_apply_writes_result() {
        let dir = tmpdir("apply");
        let file = dir.join("main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let mut pending = PendingEdits::new();
        let before = PreTurn::Content(b"fn main() {}\n".to_vec());
        let after = b"fn main() { println!(\"hi\"); }\n".to_vec();
        let id = pending
            .stage(
                Some("s1"),
                file.clone(),
                "main.rs".into(),
                before,
                after.clone(),
            )
            .expect("staged");
        assert_eq!(pending.len(), 1);
        assert_eq!(
            std::fs::read(&file).unwrap(),
            b"fn main() {}\n",
            "the worker must not leave edits on disk before Apply"
        );
        let edit = pending.apply(id).expect("apply");
        assert_eq!(edit.rel, "main.rs");
        assert_eq!(std::fs::read(&file).unwrap(), after);
        assert!(pending.is_empty());
    }

    #[test]
    fn reject_keeps_the_original_and_drops_created_files() {
        let dir = tmpdir("reject");
        let file = dir.join("lib.rs");
        std::fs::write(&file, "old\n").unwrap();
        let mut pending = PendingEdits::new();
        let id = pending
            .stage(
                Some("s1"),
                file.clone(),
                "lib.rs".into(),
                PreTurn::Content(b"old\n".to_vec()),
                b"new\n".to_vec(),
            )
            .unwrap();
        pending.reject(id).expect("reject");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old\n");
        assert!(pending.is_empty());

        let created = dir.join("created.rs");
        std::fs::write(&created, "fresh\n").unwrap();
        let id = pending
            .stage(
                Some("s1"),
                created.clone(),
                "created.rs".into(),
                PreTurn::Absent,
                b"fresh\n".to_vec(),
            )
            .unwrap();
        assert!(!created.exists(), "created file is held in the overlay");
        pending.apply(id).unwrap();
        assert_eq!(std::fs::read_to_string(&created).unwrap(), "fresh\n");
    }

    #[test]
    fn observe_stages_agent_edits_and_keeps_checkpoint_pristine() {
        let dir = tmpdir("observe");
        let file = dir.join("app.rs");
        std::fs::write(&file, "let x = 1;\n").unwrap();
        let mut checkpoints = Checkpoints::new();
        checkpoints.begin_turn(
            Some("s1".to_string()),
            "edit app",
            Some(&dir),
            &["app.rs".to_string()],
            &[],
            0,
        );
        // The agent has already written the file directly.
        std::fs::write(&file, "let x = 2;\n").unwrap();
        let messages = vec![edit_message(&file, "let x = 1;", "let x = 2;")];
        let mut pending = PendingEdits::new();
        let captured = pending.observe(Some("s1"), &messages, Some(&dir), &checkpoints);
        assert_eq!(captured, 1);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "let x = 1;\n",
            "observe restores the pre-edit file while the edit waits"
        );
        let edit = pending.edits()[0].clone();
        assert_eq!(edit.rel, "app.rs");
        assert_eq!(edit.added, 1);
        assert_eq!(edit.removed, 1);
        // Observing again must not re-stage the same tool part.
        assert_eq!(
            pending.observe(Some("s1"), &messages, Some(&dir), &checkpoints),
            0
        );
        // Revert-turn checkpoint still holds the pre-turn content.
        assert!(matches!(
            checkpoints.pre_for(Some("s1"), &file),
            Some(PreTurn::Content(bytes)) if bytes == b"let x = 1;\n"
        ));
        pending.apply(edit.id).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "let x = 2;\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_all_and_reject_all_cover_only_their_session() {
        let dir = tmpdir("bulk");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let c = dir.join("c.txt");
        std::fs::write(&a, "a0").unwrap();
        std::fs::write(&b, "b0").unwrap();
        std::fs::write(&c, "c0").unwrap();
        let mut pending = PendingEdits::new();
        pending.stage(
            Some("s1"),
            a.clone(),
            "a.txt".into(),
            PreTurn::Content(b"a0".to_vec()),
            b"a1".to_vec(),
        );
        pending.stage(
            Some("s1"),
            b.clone(),
            "b.txt".into(),
            PreTurn::Content(b"b0".to_vec()),
            b"b1".to_vec(),
        );
        pending.stage(
            Some("s2"),
            c.clone(),
            "c.txt".into(),
            PreTurn::Content(b"c0".to_vec()),
            b"c1".to_vec(),
        );
        let (applied, errors) = pending.apply_all(Some("s1"));
        assert!(errors.is_empty());
        assert_eq!(applied.len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a1");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b1");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "c0");
        let rejected = pending.reject_all(Some("s2"));
        assert_eq!(rejected.len(), 1);
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "c0");
        assert!(pending.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn identical_content_is_not_staged() {
        let dir = tmpdir("noop");
        let file = dir.join("same.txt");
        std::fs::write(&file, "same").unwrap();
        let mut pending = PendingEdits::new();
        assert!(pending
            .stage(
                None,
                file.clone(),
                "same.txt".into(),
                PreTurn::Content(b"same".to_vec()),
                b"same".to_vec(),
            )
            .is_none());
        assert!(pending.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
