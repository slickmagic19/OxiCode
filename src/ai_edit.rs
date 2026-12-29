//! Inline AI edits ("Edit with AI…") and AI-assisted diagnostic fixes.
//!
//! One-shot requests run on a worker thread through the same Kilo kernel
//! sign-in the agent panel and ghost-text completion use, so the UI never
//! blocks. Tests inject a stub [`Runner`] instead of the network.

use crate::agent::client::KiloClient;
use crate::agent::endpoint::{extract_reply_text, kilo_base};
use crate::config::ModelChoice;
use crate::editor::{Buffer, Pos};
use crate::ui::diff_view::{diff_rows, RowKind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Lines of the file sent before and after the selection as context.
pub const CONTEXT_LINES: usize = 12;

/// Where the edit came from: a person's instruction or a diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Edit,
    Fix,
}

/// The slice of the buffer an edit replaces, plus the context the model sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub start: Pos,
    pub end: Pos,
    /// Revision of the buffer when the request was made. Accepting an edit
    /// against a newer revision would overwrite whatever changed.
    pub rev: u64,
    pub original: String,
    pub before: String,
    pub after: String,
    pub path: Option<String>,
    pub language: String,
    /// The diagnostic being fixed, for [`Kind::Fix`].
    pub diagnostic: Option<String>,
}

/// One row of the unified diff preview against the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTag {
    Context,
    Remove,
    Add,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnifiedRow {
    pub tag: RowTag,
    pub old_no: Option<usize>,
    pub new_no: Option<usize>,
    pub text: String,
}

/// Preview of a model reply against the selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub replacement: String,
    pub rows: Vec<UnifiedRow>,
    pub additions: usize,
    pub removals: usize,
}

impl Preview {
    pub fn build(original: &str, replacement: &str) -> Self {
        let rows = unified_rows(original, replacement);
        let additions = rows.iter().filter(|r| r.tag == RowTag::Add).count();
        let removals = rows.iter().filter(|r| r.tag == RowTag::Remove).count();
        Self {
            replacement: replacement.to_string(),
            rows,
            additions,
            removals,
        }
    }

    /// `@@ -start,count +start,count @@` header for the selection starting on
    /// 1-based `line`.
    pub fn hunk_header(&self, line: usize) -> String {
        let old = self.rows.iter().filter(|r| r.old_no.is_some()).count();
        let new = self.rows.iter().filter(|r| r.new_no.is_some()).count();
        format!("@@ -{line},{old} +{line},{new} @@")
    }
}

/// The inline edit state machine: idle → prompting → requesting → preview,
/// with explicit reject / regenerate / error exits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    /// The small instruction box is open above the selection.
    Prompting,
    /// A request is in flight on the worker thread.
    Requesting,
    /// A reply is waiting for Accept / Reject / Regenerate.
    Preview(Preview),
    /// The request failed; the message is shown inline.
    Error(String),
}

/// One-shot request handed to the worker thread.
struct Job {
    id: u64,
    target: Target,
    instruction: String,
    model: Option<ModelChoice>,
}

struct Done {
    id: u64,
    result: Result<String, String>,
}

/// Invalidates older requests: a worker holding a stale id drops its reply.
#[derive(Clone)]
pub struct Cancel {
    latest: Arc<AtomicU64>,
}

impl Cancel {
    pub fn stale(&self, id: u64) -> bool {
        self.latest.load(Ordering::Relaxed) != id
    }
}

/// What turns a request into replacement code. Production talks to the Kilo
/// kernel; tests inject a stub.
pub trait Runner: Send + 'static {
    fn run(
        &self,
        target: &Target,
        instruction: &str,
        model: Option<&ModelChoice>,
        cancel: &Cancel,
        id: u64,
    ) -> Result<String, String>;
}

/// Talks to the OxiCode Kilo kernel (`/session`, `/session/:id/message`) using
/// the same client and sign-in as the agent panel.
pub struct KiloRunner {
    directory: Option<String>,
}

impl KiloRunner {
    pub fn new(directory: Option<String>) -> Self {
        Self { directory }
    }
}

pub const NO_SIGN_IN: &str =
    "Inline AI edit uses the same Kilo sign-in as the agent panel. Sign in from the agent panel and try again.";

impl Runner for KiloRunner {
    fn run(
        &self,
        target: &Target,
        instruction: &str,
        model: Option<&ModelChoice>,
        cancel: &Cancel,
        id: u64,
    ) -> Result<String, String> {
        let base = kilo_base().ok_or_else(|| NO_SIGN_IN.to_string())?;
        if cancel.stale(id) {
            return Err("cancelled".into());
        }
        let client = KiloClient::new(base, crate::agent::client::auth_from_env())
            .with_directory(self.directory.clone());
        let title = match target.kind {
            Kind::Edit => "OxiCode inline edit",
            Kind::Fix => "OxiCode fix diagnostic",
        };
        let session = client.create_session(Some(title))?;
        let result = (|| {
            let mut payload = serde_json::json!({
                "parts": [{ "type": "text", "text": build_prompt(target, instruction) }],
            });
            if let Some(model) = model {
                if !model.provider_id.is_empty() && !model.model_id.is_empty() {
                    payload["model"] = serde_json::json!({
                        "providerID": model.provider_id,
                        "modelID": model.model_id,
                    });
                }
            }
            let reply = client.prompt_sync(&session.id, &payload)?;
            if cancel.stale(id) {
                return Err("cancelled".into());
            }
            let text = extract_reply_text(&reply);
            let cleaned = clean_replacement(&text);
            if cleaned.trim().is_empty() {
                return Err("The model returned an empty replacement".into());
            }
            Ok(cleaned)
        })();
        let _ = client.delete_session(&session.id);
        result
    }
}

/// The text between two positions, the way `Buffer::selected_text` reads a
/// selection.
pub fn text_in_range(buffer: &Buffer, start: Pos, end: Pos) -> String {
    let (lo, hi) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let lines = buffer.line_count();
    if lines == 0 {
        return String::new();
    }
    let lo = Pos::new(lo.line.min(lines - 1), lo.col);
    let hi = Pos::new(hi.line.min(lines - 1), hi.col);
    if lo.line == hi.line {
        let chars = buffer.line_chars(lo.line);
        let s = lo.col.min(chars.len());
        let e = hi.col.min(chars.len()).max(s);
        return chars[s..e].iter().collect();
    }
    let mut out = String::new();
    let first = buffer.line_chars(lo.line);
    out.extend(&first[lo.col.min(first.len())..]);
    out.push('\n');
    for l in lo.line + 1..hi.line {
        out.push_str(buffer.line(l));
        out.push('\n');
    }
    let last = buffer.line_chars(hi.line);
    out.extend(&last[..hi.col.min(last.len())]);
    out
}

/// The slice an "Edit with AI…" request targets: the selection when there is
/// one, otherwise the whole current line, or the word under the caret on an
/// otherwise blank line.
pub fn edit_range(buffer: &Buffer) -> Option<(Pos, Pos)> {
    if let Some(sel) = buffer.selection() {
        if buffer.selected_text().trim().is_empty() {
            return None;
        }
        return Some(sel);
    }
    let lines = buffer.line_count();
    if lines == 0 {
        return None;
    }
    let line = buffer.cursor.line.min(lines - 1);
    let chars = buffer.line_chars(line);
    if !chars.iter().all(|c| c.is_whitespace()) {
        return Some((Pos::new(line, 0), Pos::new(line, chars.len())));
    }
    // Blank line: fall back to the word around the caret.
    let col = buffer.cursor.col.min(chars.len());
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut lo = col.min(chars.len());
    let mut hi = lo;
    while lo > 0 && is_word(chars[lo - 1]) {
        lo -= 1;
    }
    while hi < chars.len() && is_word(chars[hi]) {
        hi += 1;
    }
    if lo < hi {
        Some((Pos::new(line, lo), Pos::new(line, hi)))
    } else {
        None
    }
}

/// The whole 0-based `line`, clamped to the buffer.
pub fn line_range(buffer: &Buffer, line: usize) -> (Pos, Pos) {
    let lines = buffer.line_count();
    if lines == 0 {
        return (Pos::new(0, 0), Pos::new(0, 0));
    }
    let line = line.min(lines - 1);
    let len = buffer.len_of_line(line);
    (Pos::new(line, 0), Pos::new(line, len))
}

/// Build the target for a range, with surrounding lines as context.
pub fn make_target(
    buffer: &Buffer,
    range: (Pos, Pos),
    kind: Kind,
    diagnostic: Option<String>,
) -> Target {
    let (start, end) = range;
    let original = text_in_range(buffer, start, end);
    let first_before = start.line.saturating_sub(CONTEXT_LINES);
    let mut before = String::new();
    for l in first_before..start.line {
        if l > first_before {
            before.push('\n');
        }
        before.push_str(buffer.line(l));
    }
    let last_line = buffer.line_count().saturating_sub(1);
    let last_after = (end.line + CONTEXT_LINES).min(last_line);
    let mut after = String::new();
    for l in end.line + 1..=last_after {
        if l > end.line + 1 {
            after.push('\n');
        }
        after.push_str(buffer.line(l));
    }
    let path = buffer.path.as_deref().map(|p| p.display().to_string());
    Target {
        kind,
        start,
        end,
        rev: buffer.rev,
        original,
        before,
        after,
        path,
        language: buffer.lang.label().to_string(),
        diagnostic,
    }
}

fn file_label(target: &Target) -> String {
    match target.path.as_deref().and_then(|p| {
        std::path::Path::new(p)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
    }) {
        Some(name) => format!(" in {name}"),
        None => String::new(),
    }
}

/// Prompt for "Edit with AI…".
pub fn build_edit_prompt(target: &Target, instruction: &str) -> String {
    format!(
        "You are an AI code editor inside OxiCode.\n\
         Rewrite ONLY the selected code in the {language} file{file} according to the instruction.\n\
         Rules:\n\
         - Reply with ONLY the replacement code for the selection.\n\
         - No explanation, no markdown fences, no surrounding code.\n\
         - Keep the surrounding indentation and style.\n\n\
         instruction: {instruction}\n\n\
         <before>\n{before}\n</before>\n\
         <selection>\n{selected}\n</selection>\n\
         <after>\n{after}\n</after>",
        language = target.language,
        file = file_label(target),
        instruction = instruction.trim(),
        before = target.before,
        selected = target.original,
        after = target.after,
    )
}

/// Prompt for "Fix this diagnostic".
pub fn build_fix_prompt(target: &Target) -> String {
    let diagnostic = target.diagnostic.as_deref().unwrap_or("problem");
    format!(
        "You are an AI code editor inside OxiCode.\n\
         The {language} file{file} has this diagnostic on line {line}:\n\
         {diagnostic}\n\
         Rewrite ONLY the selected line so the diagnostic is fixed with the smallest change.\n\
         Rules:\n\
         - Reply with ONLY the replacement code for the selection.\n\
         - No explanation, no markdown fences, no surrounding code.\n\
         - Keep the surrounding indentation and style.\n\n\
         <before>\n{before}\n</before>\n\
         <selection>\n{selected}\n</selection>\n\
         <after>\n{after}\n</after>",
        language = target.language,
        file = file_label(target),
        line = target.start.line + 1,
        diagnostic = diagnostic,
        before = target.before,
        selected = target.original,
        after = target.after,
    )
}

pub fn build_prompt(target: &Target, instruction: &str) -> String {
    match target.kind {
        Kind::Edit => build_edit_prompt(target, instruction),
        Kind::Fix => build_fix_prompt(target),
    }
}

/// Strip a wrapping markdown fence and blank edge lines from a model reply,
/// keeping the code's own indentation intact.
pub fn clean_replacement(raw: &str) -> String {
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = text.lines().collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if lines.len() >= 2 && lines[0].trim_start().starts_with("```") {
        lines.remove(0);
        if lines
            .last()
            .is_some_and(|l| l.trim_start().starts_with("```"))
        {
            lines.pop();
        }
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
    }
    lines.join("\n")
}

/// Unified-diff rows between the selection and the replacement.
pub fn unified_rows(original: &str, replacement: &str) -> Vec<UnifiedRow> {
    let mut rows = Vec::new();
    for row in diff_rows(original, replacement) {
        match row.kind {
            RowKind::Equal => {
                if let (Some((no, text)), Some((new_no, _))) = (row.left, row.right) {
                    rows.push(UnifiedRow {
                        tag: RowTag::Context,
                        old_no: Some(no),
                        new_no: Some(new_no),
                        text,
                    });
                }
            }
            RowKind::Delete => {
                if let Some((no, text)) = row.left {
                    rows.push(UnifiedRow {
                        tag: RowTag::Remove,
                        old_no: Some(no),
                        new_no: None,
                        text,
                    });
                }
            }
            RowKind::Insert => {
                if let Some((no, text)) = row.right {
                    rows.push(UnifiedRow {
                        tag: RowTag::Add,
                        old_no: None,
                        new_no: Some(no),
                        text,
                    });
                }
            }
            RowKind::Replace => {
                if let Some((no, text)) = row.left {
                    rows.push(UnifiedRow {
                        tag: RowTag::Remove,
                        old_no: Some(no),
                        new_no: None,
                        text,
                    });
                }
                if let Some((no, text)) = row.right {
                    rows.push(UnifiedRow {
                        tag: RowTag::Add,
                        old_no: None,
                        new_no: Some(no),
                        text,
                    });
                }
            }
        }
    }
    rows
}

/// Owns the edit worker and the popup state. Polled once per frame; never
/// blocks the UI thread.
pub struct AiEdit {
    tx: Sender<Job>,
    rx: Receiver<Done>,
    cancel: Cancel,
    next_id: u64,
    pub stage: Stage,
    pub target: Option<Target>,
    pub anchor: Option<egui::Rect>,
    pub instruction: String,
    pub focus_prompt: bool,
    pub model: Option<ModelChoice>,
}

impl AiEdit {
    /// Production controller backed by the Kilo kernel.
    pub fn new(directory: Option<String>) -> Self {
        Self::with_runner(Box::new(KiloRunner::new(directory)))
    }

    /// Controller backed by an injected runner (used by tests).
    pub fn with_runner(runner: Box<dyn Runner>) -> Self {
        let (job_tx, job_rx) = channel::<Job>();
        let (done_tx, done_rx) = channel::<Done>();
        let cancel = Cancel {
            latest: Arc::new(AtomicU64::new(0)),
        };
        let worker_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("oxicode-ai-edit".into())
            .spawn(move || {
                for job in job_rx {
                    if worker_cancel.stale(job.id) {
                        continue;
                    }
                    let result = runner.run(
                        &job.target,
                        &job.instruction,
                        job.model.as_ref(),
                        &worker_cancel,
                        job.id,
                    );
                    if worker_cancel.stale(job.id) {
                        continue;
                    }
                    let _ = done_tx.send(Done { id: job.id, result });
                }
            })
            .expect("spawn ai edit worker");
        Self {
            tx: job_tx,
            rx: done_rx,
            cancel,
            next_id: 0,
            stage: Stage::Idle,
            target: None,
            anchor: None,
            instruction: String::new(),
            focus_prompt: false,
            model: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Open the instruction box for the selection (or the line at the caret).
    pub fn begin_edit(&mut self, buffer: &Buffer, anchor: Option<egui::Rect>) -> bool {
        let Some(range) = edit_range(buffer) else {
            return false;
        };
        self.target = Some(make_target(buffer, range, Kind::Edit, None));
        self.anchor = anchor;
        self.instruction.clear();
        self.focus_prompt = true;
        self.stage = Stage::Prompting;
        true
    }

    /// Start an AI fix for a 0-based line with the diagnostic message.
    pub fn begin_fix(
        &mut self,
        buffer: &Buffer,
        line: usize,
        diagnostic: &str,
        anchor: Option<egui::Rect>,
    ) -> bool {
        let range = line_range(buffer, line);
        let target = make_target(buffer, range, Kind::Fix, Some(diagnostic.to_string()));
        if target.original.trim().is_empty() {
            return false;
        }
        self.anchor = anchor;
        self.target = Some(target);
        self.instruction.clear();
        self.focus_prompt = false;
        self.send()
    }

    /// Send the typed instruction for the current target.
    pub fn submit(&mut self) -> bool {
        if self.stage != Stage::Prompting || self.instruction.trim().is_empty() {
            return false;
        }
        self.focus_prompt = false;
        self.send()
    }

    /// Ask again with the same target and instruction.
    pub fn regenerate(&mut self) -> bool {
        if self.target.is_none() {
            return false;
        }
        self.send()
    }

    fn send(&mut self) -> bool {
        let Some(target) = self.target.clone() else {
            return false;
        };
        self.next_id += 1;
        let id = self.next_id;
        self.cancel.latest.store(id, Ordering::Relaxed);
        self.stage = Stage::Requesting;
        let job = Job {
            id,
            target,
            instruction: self.instruction.clone(),
            model: self.model.clone(),
        };
        if self.tx.send(job).is_err() {
            self.stage = Stage::Error("The inline edit worker stopped".into());
            return false;
        }
        true
    }

    /// Drain worker replies. Returns true when the stage changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(done) = self.rx.try_recv() {
            if self.cancel.stale(done.id) || self.stage != Stage::Requesting {
                continue;
            }
            match done.result {
                Ok(replacement) => {
                    let Some(target) = self.target.as_ref() else {
                        continue;
                    };
                    let preview = Preview::build(&target.original, &replacement);
                    self.stage = Stage::Preview(preview);
                    changed = true;
                }
                Err(message) => {
                    if message == "cancelled" {
                        continue;
                    }
                    self.stage = Stage::Error(message);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Replace the target range with the previewed code as one undoable edit.
    pub fn accept(&mut self, buffer: &mut Buffer) -> bool {
        let Stage::Preview(preview) = &self.stage else {
            return false;
        };
        let Some(target) = self.target.clone() else {
            return false;
        };
        if buffer.rev != target.rev {
            self.stage = Stage::Error(
                "The file changed while the AI was working. Regenerate to retry.".into(),
            );
            return false;
        }
        let replacement = preview.replacement.clone();
        buffer.set_cursor(target.start, false);
        buffer.set_cursor(target.end, true);
        buffer.insert_text(&replacement);
        self.stage = Stage::Idle;
        self.target = None;
        true
    }

    pub fn reject(&mut self) {
        self.cancel_in_flight();
        self.stage = Stage::Idle;
        self.target = None;
        self.anchor = None;
    }

    /// Close the popup from any stage.
    pub fn dismiss(&mut self) {
        self.reject();
    }

    fn cancel_in_flight(&mut self) {
        self.next_id += 1;
        self.cancel.latest.store(self.next_id, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(path: &str, text: &str) -> Buffer {
        Buffer::from_text(Some(std::path::PathBuf::from(path)), text)
    }

    #[test]
    fn text_in_range_reads_single_and_multi_line_slices() {
        let buf = buffer("src/main.rs", "fn main() {\n    let x = 1;\n    x + 1\n}");
        assert_eq!(
            text_in_range(&buf, Pos::new(1, 4), Pos::new(1, 15)),
            "let x = 1;"
        );
        assert_eq!(
            text_in_range(&buf, Pos::new(0, 11), Pos::new(2, 5)),
            "\n    let x = 1;\n    x"
        );
    }

    #[test]
    fn edit_range_prefers_selection_then_line() {
        let mut buf = buffer("src/main.rs", "fn main() {\n    let x = 1;\n}");
        buf.set_cursor(Pos::new(1, 4), false);
        let (start, end) = edit_range(&buf).unwrap();
        assert_eq!((start, end), (Pos::new(1, 0), Pos::new(1, 14)));
        buf.set_cursor(Pos::new(0, 3), false);
        buf.set_cursor(Pos::new(0, 7), true);
        let (start, end) = edit_range(&buf).unwrap();
        assert_eq!((start, end), (Pos::new(0, 3), Pos::new(0, 7)));
    }

    #[test]
    fn edit_range_falls_back_to_word_on_blank_line() {
        let mut buf = buffer("a.py", "x = 1\n   \ny = 2");
        buf.set_cursor(Pos::new(1, 2), false);
        assert!(edit_range(&buf).is_none());
        let mut buf = buffer("a.txt", "  hello_world  \n");
        buf.set_cursor(Pos::new(0, 6), false);
        let (start, end) = edit_range(&buf).unwrap();
        assert_eq!(
            (start, end),
            (Pos::new(0, 0), Pos::new(0, 15)),
            "a line with content targets the whole line"
        );
        assert_eq!(text_in_range(&buf, start, end), "  hello_world  ");
    }

    #[test]
    fn make_target_keeps_context_and_language() {
        let lines: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
        let mut buf = buffer("src/lib.rs", &lines.join("\n"));
        buf.set_cursor(Pos::new(20, 0), false);
        let target = make_target(&buf, (Pos::new(20, 0), Pos::new(20, 7)), Kind::Edit, None);
        assert_eq!(target.original, "line 20");
        assert_eq!(target.language, "Rust");
        assert_eq!(target.path.as_deref(), Some("src/lib.rs"));
        assert_eq!(target.before.lines().count(), CONTEXT_LINES);
        assert_eq!(target.after.lines().count(), CONTEXT_LINES);
        assert!(target.before.ends_with("line 19"));
        assert!(target.after.starts_with("line 21"));
    }

    #[test]
    fn edit_prompt_carries_instruction_file_language_and_code() {
        let buf = buffer("src/main.rs", "fn main() {\n    let x = 1;\n}");
        let target = make_target(&buf, (Pos::new(1, 4), Pos::new(1, 14)), Kind::Edit, None);
        let prompt = build_edit_prompt(&target, "make this async");
        assert!(prompt.contains("make this async"));
        assert!(prompt.contains("Rust"));
        assert!(prompt.contains("main.rs"));
        assert!(prompt.contains("let x = 1;"));
        assert!(prompt.contains("<selection>"));
        assert!(prompt.contains("ONLY the replacement code"));
        assert!(prompt.find("<before>").unwrap() < prompt.find("<selection>").unwrap());
        assert!(prompt.find("<selection>").unwrap() < prompt.find("<after>").unwrap());
    }

    #[test]
    fn fix_prompt_carries_the_diagnostic_and_line() {
        let buf = buffer("src/main.rs", "fn main() {\n    let x = 1;\n}");
        let target = make_target(
            &buf,
            line_range(&buf, 1),
            Kind::Fix,
            Some("error: cannot find value `x`".into()),
        );
        let prompt = build_fix_prompt(&target);
        assert!(prompt.contains("cannot find value `x`"));
        assert!(prompt.contains("line 2"));
        assert!(prompt.contains("let x = 1;"));
        assert!(prompt.contains("Rust"));
        assert_eq!(build_prompt(&target, ""), prompt);
    }

    #[test]
    fn clean_replacement_strips_fences_and_keeps_indentation() {
        let fenced = "```rust\n    let x = await 1;\n```";
        assert_eq!(clean_replacement(fenced), "    let x = await 1;");
        assert_eq!(
            clean_replacement("\n\n    let a = 1;\n    let b = 2;\n\n"),
            "    let a = 1;\n    let b = 2;"
        );
        assert_eq!(clean_replacement("```\nfoo()\n```\n"), "foo()");
        assert_eq!(clean_replacement("plain()"), "plain()");
    }

    #[test]
    fn unified_rows_marks_replacements() {
        let rows = unified_rows("let x = 1;\nlet y = 2;", "let x = 1;\nlet y = 3;");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].tag, RowTag::Context);
        assert_eq!(rows[1].tag, RowTag::Remove);
        assert_eq!(rows[1].text, "let y = 2;");
        assert_eq!(rows[2].tag, RowTag::Add);
        assert_eq!(rows[2].text, "let y = 3;");
        let preview = Preview::build("let x = 1;", "let x = 1;\nlet y = 2;");
        assert_eq!(preview.additions, 1);
        assert_eq!(preview.removals, 0);
        assert_eq!(preview.hunk_header(12), "@@ -12,1 +12,2 @@");
    }
}
