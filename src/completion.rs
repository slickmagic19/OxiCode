//! Inline AI ghost-text completion.
//!
//! The editor paints a short suggestion after the caret in faint grey; Tab
//! accepts it into the buffer, Esc or any other typing dismisses it. Requests
//! run on a worker thread that talks to the OxiCode Kilo kernel through the
//! same client and sign-in the agent panel uses, or through an injected
//! [`Completer`] in tests.

use crate::config::ModelChoice;
use crate::editor::Buffer;
use crate::lang::Lang;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Quiet time after the last edit before an automatic suggestion is asked for.
pub const DEBOUNCE: Duration = Duration::from_millis(650);
/// Lines of the file sent before the caret.
pub const PREFIX_LINES: usize = 100;
/// Lines of the file sent after the caret.
pub const SUFFIX_LINES: usize = 40;
/// Longest suggestion kept, in characters.
pub const MAX_CHARS: usize = 400;
/// Longest suggestion kept, in lines.
pub const MAX_LINES: usize = 6;
/// After a failed request, automatic suggestions stay quiet this long.
pub const ERROR_COOLDOWN: f64 = 20.0;

/// The languages a person can toggle from Settings. Every language is enabled
/// by default; plain text never asks for a suggestion.
pub const TOGGLE_LANGUAGES: [&str; 21] = [
    "Rust",
    "Python",
    "TypeScript",
    "JavaScript",
    "Go",
    "Java",
    "C",
    "C++",
    "C#",
    "Ruby",
    "PHP",
    "Kotlin",
    "Swift",
    "Shell",
    "HTML",
    "CSS",
    "JSON",
    "Markdown",
    "SQL",
    "YAML",
    "TOML",
];

/// Where the suggestion sits: the buffer revision and caret it was requested
/// for. A suggestion only shows and accepts while both still match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Caret {
    pub rev: u64,
    pub line: usize,
    pub col: usize,
}

impl Caret {
    pub fn of(buffer: &Buffer) -> Self {
        Self {
            rev: buffer.rev,
            line: buffer.cursor.line,
            col: buffer.cursor.col,
        }
    }
}

/// Faint suggestion painted after the caret. It lives beside the buffer, not
/// in it, until accepted.
#[derive(Clone, Debug, Default)]
pub struct GhostText {
    pub text: String,
    pub anchor: Caret,
}

impl GhostText {
    pub fn show(&mut self, text: impl Into<String>, anchor: Caret) {
        self.text = text.into();
        self.anchor = anchor;
    }

    pub fn clear(&mut self) {
        self.text.clear();
    }

    pub fn visible(&self) -> bool {
        !self.text.is_empty()
    }

    pub fn matches(&self, caret: Caret) -> bool {
        self.visible() && self.anchor == caret
    }

    /// Insert the suggestion at the caret. Returns false when it no longer
    /// lines up with the buffer (stale suggestion), leaving the buffer alone.
    pub fn accept(&mut self, buffer: &mut Buffer) -> bool {
        if self.anchor != Caret::of(buffer) {
            self.clear();
            return false;
        }
        let text = std::mem::take(&mut self.text);
        buffer.insert_text(&text);
        true
    }
}

/// The code context around the caret sent to the model.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CompletionContext {
    pub language: String,
    pub path: Option<String>,
    pub prefix: String,
    pub suffix: String,
}

/// Collect the caret's surroundings: up to [`PREFIX_LINES`] lines before the
/// caret and [`SUFFIX_LINES`] lines after it. The current line is split at the
/// caret column.
pub fn context_at(buffer: &Buffer) -> CompletionContext {
    let line = buffer
        .cursor
        .line
        .min(buffer.line_count().saturating_sub(1));
    let chars = buffer.line_chars(line);
    let col = buffer.cursor.col.min(chars.len());
    let before: String = chars[..col].iter().collect();
    let after: String = chars[col..].iter().collect();

    let first = (line + 1).saturating_sub(PREFIX_LINES);
    let mut prefix = String::new();
    for l in first..line {
        prefix.push_str(buffer.line(l));
        prefix.push('\n');
    }
    prefix.push_str(&before);

    let last = (line + SUFFIX_LINES).min(buffer.line_count().saturating_sub(1));
    let mut suffix = after;
    for l in line + 1..=last {
        suffix.push('\n');
        suffix.push_str(buffer.line(l));
    }

    CompletionContext {
        language: buffer.lang.label().to_string(),
        path: buffer
            .path
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string()),
        prefix,
        suffix,
    }
}

/// The instruction sent alongside the code. The model should answer with the
/// continuation only, so the reply can be inserted verbatim.
pub fn build_prompt(ctx: &CompletionContext) -> String {
    let file = ctx
        .path
        .as_deref()
        .map(|p| format!(" in {p}"))
        .unwrap_or_default();
    format!(
        "You are an inline code completion engine for a {} file{file}.\n\
         Continue the code exactly at the <CURSOR> marker.\n\
         Rules:\n\
         - Reply with ONLY the text to insert at the cursor. No explanation, no markdown fences, no <CURSOR> marker.\n\
         - Do not repeat any code before the cursor.\n\
         - Keep it short: at most 3 lines, ending at a natural stop.\n\
         - Match the surrounding indentation and style.\n\
         If nothing useful fits, reply with an empty string.\n\n\
         <code>\n{}\n<CURSOR>\n{}\n</code>",
        ctx.language, ctx.prefix, ctx.suffix
    )
}

/// Strip the wrappers a model tends to add around a completion and cap it to
/// a sensible length so a chatty reply never dumps a paragraph into the file.
pub fn clean_completion(raw: &str) -> String {
    let mut text = raw.replace("\r\n", "\n").replace('\r', "\n");
    if let Some(end) = text.find("</code>") {
        text.truncate(end);
    }
    let mut body: &str = &text;
    let head = body.trim_start();
    if let Some(after_fence) = head.strip_prefix("```") {
        // Drop the fence's language tag and its closing fence.
        body = after_fence
            .find('\n')
            .map(|nl| &after_fence[nl + 1..])
            .unwrap_or("");
        if let Some(end) = body.rfind("```") {
            body = &body[..end];
        }
    }
    let body = body.replace("<CURSOR>", "");
    let lines: Vec<&str> = body
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take(MAX_LINES)
        .collect();
    let out = lines.join("\n");
    let out = if out.chars().count() > MAX_CHARS {
        out.chars().take(MAX_CHARS).collect::<String>()
    } else {
        out
    };
    out.trim_end().to_string()
}

/// Whether a language may show ghost text right now.
pub fn language_enabled(global: bool, disabled: &[String], lang: Lang) -> bool {
    if !global || lang == Lang::Plain {
        return false;
    }
    let label = lang.label();
    !disabled.iter().any(|l| l.eq_ignore_ascii_case(label))
}

/// Flip a language in the disabled list.
pub fn set_language_enabled(disabled: &mut Vec<String>, label: &str, enabled: bool) {
    disabled.retain(|l| !l.eq_ignore_ascii_case(label));
    if !enabled {
        disabled.push(label.to_string());
    }
}

/// Where the running Kilo kernel listens, shared by the agent worker so the
/// completion worker reuses its sign-in instead of starting a second server.
fn kernel_slot() -> &'static Mutex<Option<String>> {
    static SLOT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

pub fn set_kilo_base(base: Option<String>) {
    if let Ok(mut slot) = kernel_slot().lock() {
        *slot = base;
    }
}

pub fn kilo_base() -> Option<String> {
    if let Ok(env) = std::env::var("OXICODE_KILO_URL") {
        if !env.trim().is_empty() {
            return Some(env.trim().trim_end_matches('/').to_string());
        }
    }
    kernel_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .filter(|b| !b.trim().is_empty())
}

/// The newest request id issued. A worker holding an older id knows its reply
/// is stale and drops it instead of drawing an obsolete suggestion.
#[derive(Clone)]
pub struct Cancel {
    latest: Arc<AtomicU64>,
}

impl Cancel {
    pub fn stale(&self, id: u64) -> bool {
        self.latest.load(Ordering::Relaxed) != id
    }
}

/// Request handed to the worker thread.
pub struct GhostRequest {
    pub id: u64,
    pub context: CompletionContext,
    pub model: Option<ModelChoice>,
}

/// What a completer returns: the raw continuation text.
pub trait Completer: Send + 'static {
    fn complete(
        &self,
        ctx: &CompletionContext,
        model: Option<&ModelChoice>,
        cancel: &Cancel,
        id: u64,
    ) -> Result<String, String>;
}

struct Reply {
    id: u64,
    result: Result<String, String>,
}

/// Talks to the OxiCode Kilo kernel (`/session`, `/session/:id/message`) using
/// the same client and sign-in as the agent panel.
pub struct KiloCompleter {
    directory: Option<String>,
}

impl KiloCompleter {
    pub fn new(directory: Option<String>) -> Self {
        Self { directory }
    }
}

impl Completer for KiloCompleter {
    fn complete(
        &self,
        ctx: &CompletionContext,
        model: Option<&ModelChoice>,
        cancel: &Cancel,
        id: u64,
    ) -> Result<String, String> {
        let base = kilo_base().ok_or_else(|| {
            "Ghost text needs the Kilo sign-in already used by the agent panel".to_string()
        })?;
        if cancel.stale(id) {
            return Err("cancelled".into());
        }
        let client =
            crate::agent::client::KiloClient::new(base, crate::agent::client::auth_from_env())
                .with_directory(self.directory.clone());
        let session = client.create_session(Some("OxiCode completion"))?;
        let result = (|| {
            let mut payload = serde_json::json!({
                "parts": [{ "type": "text", "text": build_prompt(ctx) }],
            });
            if let Some(model) = model {
                if !model.provider_id.is_empty() && !model.model_id.is_empty() {
                    payload["model"] = serde_json::json!({
                        "providerID": model.provider_id,
                        "modelID": model.model_id,
                    });
                }
            }
            // Scope the run to the project folder so the model sees the same
            // workspace the agent does.
            let reply = client.prompt_sync(&session.id, &payload)?;
            if cancel.stale(id) {
                return Err("cancelled".into());
            }
            let text = extract_reply_text(&reply);
            Ok(clean_completion(&text))
        })();
        let _ = client.delete_session(&session.id);
        result
    }
}

/// Pull the assistant's text out of a `/session/:id/message` reply.
pub fn extract_reply_text(reply: &serde_json::Value) -> String {
    let parts = reply
        .get("parts")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = String::new();
    for part in parts {
        let kind = part.get("type").and_then(|v| v.as_str()).unwrap_or("text");
        if kind != "text" {
            continue;
        }
        if part
            .get("synthetic")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
            out.push_str(text);
        }
    }
    if out.is_empty() {
        if let Some(text) = reply.get("text").and_then(|v| v.as_str()) {
            return text.to_string();
        }
    }
    out
}

/// Debounce and dismissal policy for automatic suggestions. Pure state, so it
/// is driven deterministically in tests with an explicit clock.
#[derive(Clone, Debug)]
pub struct TriggerGate {
    pub enabled: bool,
    pub disabled_languages: Vec<String>,
    pub debounce: f64,
    pub last_edit_at: f64,
    pub last_caret: Option<Caret>,
    /// Caret a suggestion was last dismissed at; automatic suggestions wait
    /// for the next edit.
    pub dismissed_at: Option<Caret>,
    /// Caret a suggestion is currently shown for.
    pub shown: Option<Caret>,
    /// Caret an in-flight request was made for.
    pub in_flight: Option<Caret>,
    pub cooldown_until: f64,
}

impl Default for TriggerGate {
    fn default() -> Self {
        Self {
            enabled: true,
            disabled_languages: Vec::new(),
            debounce: DEBOUNCE.as_secs_f64(),
            last_edit_at: f64::NEG_INFINITY,
            last_caret: None,
            dismissed_at: None,
            shown: None,
            in_flight: None,
            cooldown_until: f64::NEG_INFINITY,
        }
    }
}

impl TriggerGate {
    /// Notice where the caret is this frame. Any change counts as an edit and
    /// clears the current cycle.
    pub fn observe(&mut self, now: f64, caret: Caret) -> bool {
        if self.last_caret == Some(caret) {
            return false;
        }
        self.last_caret = Some(caret);
        self.last_edit_at = now;
        self.shown = None;
        self.in_flight = None;
        self.dismissed_at = None;
        true
    }

    pub fn allowed(&self, lang: Lang) -> bool {
        language_enabled(self.enabled, &self.disabled_languages, lang)
    }

    /// Automatic trigger: enabled, quiet long enough, nothing pending or
    /// showing at this caret, and not cooling down after an error.
    pub fn should_auto(&self, now: f64, caret: Caret, lang: Lang) -> bool {
        if !self.allowed(lang) {
            return false;
        }
        if self.last_caret != Some(caret) {
            return false;
        }
        if self.shown == Some(caret)
            || self.in_flight == Some(caret)
            || self.dismissed_at == Some(caret)
        {
            return false;
        }
        if now < self.cooldown_until {
            return false;
        }
        now - self.last_edit_at >= self.debounce
    }

    /// Manual trigger: respects on/off and the language toggle but ignores the
    /// debounce and any earlier dismissal.
    pub fn should_manual(&self, caret: Caret, lang: Lang) -> bool {
        self.allowed(lang) && self.in_flight != Some(caret)
    }

    pub fn begin(&mut self, caret: Caret) {
        self.in_flight = Some(caret);
    }

    pub fn succeed(&mut self, caret: Caret) {
        self.in_flight = None;
        self.shown = Some(caret);
    }

    pub fn fail(&mut self, now: f64) {
        self.in_flight = None;
        self.cooldown_until = now + ERROR_COOLDOWN;
    }

    pub fn dismiss(&mut self, caret: Caret) {
        self.shown = None;
        self.in_flight = None;
        self.dismissed_at = Some(caret);
    }
}

/// Owns the completion worker thread and the trigger gate. Cheap to poll on
/// every frame; never blocks the UI thread.
pub struct GhostController {
    tx: Sender<GhostRequest>,
    rx: Receiver<Reply>,
    cancel: Cancel,
    next_id: u64,
    pub gate: TriggerGate,
    pub last_error: Option<String>,
}

impl GhostController {
    /// Production controller backed by the Kilo kernel.
    pub fn new(directory: Option<String>) -> Self {
        Self::with_completer(Box::new(KiloCompleter::new(directory)))
    }

    /// Controller backed by an injected completer (used by tests).
    pub fn with_completer(completer: Box<dyn Completer>) -> Self {
        let (req_tx, req_rx) = channel::<GhostRequest>();
        let (rep_tx, rep_rx) = channel::<Reply>();
        let cancel = Cancel {
            latest: Arc::new(AtomicU64::new(0)),
        };
        let worker_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("oxicode-completion".into())
            .spawn(move || {
                for req in req_rx {
                    if worker_cancel.stale(req.id) {
                        continue;
                    }
                    let result = completer.complete(
                        &req.context,
                        req.model.as_ref(),
                        &worker_cancel,
                        req.id,
                    );
                    if worker_cancel.stale(req.id) {
                        continue;
                    }
                    let _ = rep_tx.send(Reply { id: req.id, result });
                }
            })
            .expect("spawn completion worker");
        Self {
            tx: req_tx,
            rx: rep_rx,
            cancel,
            next_id: 0,
            gate: TriggerGate::default(),
            last_error: None,
        }
    }

    pub fn sync(&mut self, enabled: bool, disabled_languages: Vec<String>) {
        self.gate.enabled = enabled;
        self.gate.disabled_languages = disabled_languages;
    }

    /// Ask for a suggestion if the policy allows it. `manual` skips the
    /// debounce and dismissal history (the Suggest Completion command).
    pub fn maybe_request(
        &mut self,
        now: f64,
        caret: Caret,
        lang: Lang,
        context: CompletionContext,
        model: Option<ModelChoice>,
        manual: bool,
    ) -> bool {
        let due = if manual {
            self.gate.should_manual(caret, lang)
        } else {
            self.gate.should_auto(now, caret, lang)
        };
        if !due {
            return false;
        }
        self.next_id += 1;
        let id = self.next_id;
        self.cancel.latest.store(id, Ordering::Relaxed);
        self.gate.begin(caret);
        if self.tx.send(GhostRequest { id, context, model }).is_err() {
            self.gate.fail(now);
            self.last_error = Some("completion worker stopped".into());
            return false;
        }
        true
    }

    /// Drain worker replies. Returns the first fresh suggestion as
    /// `(caret, text)`; stale or empty replies are dropped, errors are kept as
    /// a quiet cooldown with the message in `last_error`.
    pub fn poll(&mut self, now: f64) -> Option<(Caret, String)> {
        let mut fresh = None;
        while let Ok(reply) = self.rx.try_recv() {
            if self.cancel.stale(reply.id) {
                continue;
            }
            match reply.result {
                Ok(text) if !text.is_empty() => {
                    if let Some(caret) = self.gate.in_flight {
                        self.gate.succeed(caret);
                        self.last_error = None;
                        fresh = Some((caret, text));
                    }
                }
                Ok(_) => {
                    self.gate.in_flight = None;
                }
                Err(e) => {
                    self.gate.fail(now);
                    if e != "cancelled" {
                        self.last_error = Some(e);
                    }
                }
            }
        }
        fresh
    }

    /// Cancel whatever is in flight and mark the current caret as dismissed.
    pub fn dismiss(&mut self, caret: Caret) {
        self.cancel
            .latest
            .store(self.next_id + 1, Ordering::Relaxed);
        self.next_id += 1;
        self.gate.dismiss(caret);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Pos;

    fn buffer(path: &str, text: &str) -> Buffer {
        Buffer::from_text(Some(std::path::PathBuf::from(path)), text)
    }

    #[test]
    fn context_splits_the_line_at_the_caret() {
        let mut buf = buffer("src/main.rs", "fn main() {\n    let x = 1;\n}");
        buf.set_cursor(Pos::new(1, 10), false);
        let ctx = context_at(&buf);
        assert_eq!(ctx.language, "Rust");
        assert_eq!(ctx.path.as_deref(), Some("main.rs"));
        assert_eq!(ctx.prefix, "fn main() {\n    let x ");
        assert_eq!(ctx.suffix, "= 1;\n}");
    }

    #[test]
    fn context_caps_prefix_and_suffix_lines() {
        let mut lines: Vec<String> = (0..250).map(|i| format!("line{i}")).collect();
        lines[200] = "let value = ".to_string();
        let text = lines.join("\n");
        let mut buf = buffer("big.py", &text);
        buf.set_cursor(Pos::new(200, 5), false);
        let ctx = context_at(&buf);
        let prefix_lines = ctx.prefix.matches('\n').count();
        assert!(
            prefix_lines <= PREFIX_LINES,
            "prefix capped: {prefix_lines}"
        );
        let suffix_lines = ctx.suffix.matches('\n').count();
        assert!(
            suffix_lines <= SUFFIX_LINES,
            "suffix capped: {suffix_lines}"
        );
        assert!(ctx.prefix.ends_with("let v"));
        assert!(ctx.suffix.starts_with("alue = "));
    }

    #[test]
    fn prompt_names_language_file_and_markers() {
        let ctx = CompletionContext {
            language: "Rust".into(),
            path: Some("main.rs".into()),
            prefix: "fn add(a: i32, b: i32) -> i32 {\n    ".into(),
            suffix: "\n}".into(),
        };
        let prompt = build_prompt(&ctx);
        assert!(prompt.contains("Rust"));
        assert!(prompt.contains("main.rs"));
        assert!(prompt.contains("<CURSOR>"));
        assert!(prompt.contains("ONLY the text to insert"));
        assert!(prompt.contains("fn add(a: i32, b: i32)"));
        assert!(prompt.find("<CURSOR>").unwrap() < prompt.find("</code>").unwrap());
    }

    #[test]
    fn clean_completion_strips_fences_and_caps() {
        assert_eq!(clean_completion("```rust\n    a + b\n```"), "    a + b");
        assert_eq!(clean_completion("  \n  let y = 2;  \n"), "  let y = 2;");
        assert_eq!(clean_completion("<CURSOR>foo()"), "foo()");
        let long = (0..20)
            .map(|i| format!("line{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let capped = clean_completion(&long);
        assert!(capped.lines().count() <= MAX_LINES);
        let wide = "x".repeat(MAX_CHARS + 50);
        assert!(clean_completion(&wide).chars().count() <= MAX_CHARS);
        assert_eq!(clean_completion("   \n"), "");
    }

    #[test]
    fn extract_text_skips_non_text_and_synthetic_parts() {
        let reply = serde_json::json!({
            "parts": [
                { "type": "step-start" },
                { "type": "text", "text": "let a = 1;" },
                { "type": "text", "text": "synthetic", "synthetic": true },
                { "type": "tool", "text": "ignored" }
            ]
        });
        assert_eq!(extract_reply_text(&reply), "let a = 1;");
    }

    #[test]
    fn per_language_gating() {
        let mut disabled = Vec::new();
        assert!(language_enabled(true, &disabled, Lang::Rust));
        assert!(!language_enabled(false, &disabled, Lang::Rust));
        assert!(!language_enabled(true, &disabled, Lang::Plain));
        set_language_enabled(&mut disabled, "Rust", false);
        assert!(disabled.iter().any(|l| l == "Rust"));
        assert!(!language_enabled(true, &disabled, Lang::Rust));
        assert!(language_enabled(true, &disabled, Lang::Python));
        set_language_enabled(&mut disabled, "Rust", true);
        assert!(disabled.is_empty());
        assert!(language_enabled(true, &disabled, Lang::Rust));
    }

    #[test]
    fn ghost_text_accepts_only_at_its_anchor() {
        let mut buf = buffer("a.rs", "let x = ");
        buf.set_cursor(Pos::new(0, 8), false);
        let caret = Caret::of(&buf);
        let mut ghost = GhostText::default();
        ghost.show("42;", caret);
        assert!(ghost.visible());
        assert!(ghost.matches(caret));
        buf.insert_text("1");
        assert!(!ghost.matches(Caret::of(&buf)));
        assert!(!ghost.accept(&mut buf));
        assert_eq!(buf.text(), "let x = 1");
        assert!(ghost.text.is_empty());

        let caret = Caret::of(&buf);
        ghost.show(" + 2;", caret);
        assert!(ghost.accept(&mut buf));
        assert_eq!(buf.text(), "let x = 1 + 2;");
        assert!(!ghost.visible());
    }

    #[test]
    fn gate_waits_for_debounce_then_allows_one_request() {
        let mut gate = TriggerGate::default();
        let caret = Caret {
            rev: 1,
            line: 0,
            col: 4,
        };
        assert!(gate.observe(10.0, caret));
        assert!(!gate.should_auto(10.1, caret, Lang::Rust));
        assert!(gate.should_auto(10.0 + gate.debounce, caret, Lang::Rust));
        gate.begin(caret);
        assert!(!gate.should_auto(11.0, caret, Lang::Rust));
        gate.succeed(caret);
        assert!(!gate.should_auto(12.0, caret, Lang::Rust));
        assert_eq!(gate.shown, Some(caret));
    }

    #[test]
    fn gate_dismiss_blocks_until_the_next_edit() {
        let mut gate = TriggerGate::default();
        let caret = Caret {
            rev: 2,
            line: 1,
            col: 3,
        };
        gate.observe(0.0, caret);
        assert!(gate.should_auto(1.0, caret, Lang::Rust));
        gate.begin(caret);
        gate.succeed(caret);
        gate.dismiss(caret);
        assert!(!gate.should_auto(5.0, caret, Lang::Rust));
        assert!(gate.should_manual(caret, Lang::Rust));
        let moved = Caret { rev: 3, ..caret };
        assert!(gate.observe(6.0, moved));
        assert!(!gate.should_auto(6.1, moved, Lang::Rust));
        assert!(gate.should_auto(7.0, moved, Lang::Rust));
    }

    #[test]
    fn gate_honours_language_toggle_and_error_cooldown() {
        let mut gate = TriggerGate::default();
        let caret = Caret {
            rev: 1,
            line: 0,
            col: 0,
        };
        gate.disabled_languages = vec!["Rust".into()];
        gate.observe(0.0, caret);
        assert!(!gate.should_auto(1.0, caret, Lang::Rust));
        assert!(gate.should_auto(1.0, caret, Lang::Python));
        assert!(!gate.should_manual(caret, Lang::Rust));
        gate.disabled_languages.clear();
        gate.fail(1.0);
        assert!(!gate.should_auto(2.0, caret, Lang::Python));
        assert!(gate.should_auto(1.0 + ERROR_COOLDOWN + 0.1, caret, Lang::Python));
    }
}
