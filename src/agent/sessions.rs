//! Local agent session store: conversation metadata, cached transcripts for
//! the session sidebar and search, and per-conversation token/cost history.
//!
//! Persisted as JSON beside the user's settings (`agent_sessions.json`). The
//! reader tolerates the older shapes the app has written over time: the flat
//! `{ id: title }` map, the settings-style `{ session_titles, pinned_sessions,
//! session_by_folder }` object, and a bare array of server `SessionInfo`
//! records, as well as the current versioned `{ version, sessions }` object.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::agent::types::{Message, SessionInfo, Usage};

/// Current on-disk format version.
pub const STORE_VERSION: u32 = 2;

/// Recorded token usage and cost for one conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionUsage {
    #[serde(default, alias = "prompt_tokens", alias = "input_tokens")]
    pub input: u64,
    #[serde(default, alias = "completion_tokens", alias = "output_tokens")]
    pub output: u64,
    #[serde(default)]
    pub cost: f64,
    /// True when `cost` was computed from model pricing rather than reported
    /// by the provider.
    #[serde(default)]
    pub estimated: bool,
}

impl SessionUsage {
    pub fn total(&self) -> u64 {
        self.input + self.output
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0 && self.cost <= 0.0
    }

    pub fn add(&mut self, other: &SessionUsage) {
        self.input += other.input;
        self.output += other.output;
        self.cost += other.cost;
        self.estimated |= other.estimated;
    }

    /// Fold in a turn's usage, estimating the cost from model pricing when the
    /// provider did not report one.
    pub fn accumulate(&mut self, input: u64, output: u64, cost: f64, model: Option<&str>) {
        self.input += input;
        self.output += output;
        if cost > 0.0 {
            self.cost += cost;
        } else {
            let est = estimate_cost(model.unwrap_or(""), input, output);
            if est > 0.0 {
                self.cost += est;
                self.estimated = true;
            }
        }
    }

    /// Compact human summary, e.g. `12.3k in / 1.2k out · ~$0.01`.
    pub fn label(&self) -> String {
        let mut out = format!(
            "{} in / {} out",
            fmt_tokens(self.input),
            fmt_tokens(self.output)
        );
        if self.cost > 0.0 {
            out.push_str(" · ");
            if self.estimated {
                out.push('~');
            }
            out.push_str(&fmt_cost(self.cost));
        }
        out
    }
}

/// One cached message: enough to show a transcript and search its content.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StoredMessage {
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cost: f64,
}

impl StoredMessage {
    pub fn from_message(msg: &Message) -> Self {
        let u = msg.usage();
        let role = if msg.is_user() {
            "user"
        } else if msg.is_assistant() {
            "assistant"
        } else {
            msg.info.role.as_str()
        };
        Self {
            role: role.to_string(),
            text: msg.plain_text(),
            input: u.input,
            output: u.output,
            cost: u.cost,
        }
    }

    /// Rebuild a transcript message the renderer can lay out.
    pub fn to_message(&self) -> Message {
        let role = if self.role.is_empty() {
            "assistant"
        } else {
            self.role.as_str()
        };
        serde_json::from_value(serde_json::json!({
            "info": {
                "role": role,
                "tokens": {"input": self.input, "output": self.output},
                "cost": self.cost,
            },
            "parts": [{"type": "text", "text": self.text}],
        }))
        .unwrap_or_default()
    }
}

/// One saved conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub first_prompt: String,
    #[serde(default)]
    pub message_count: usize,
    #[serde(default)]
    pub usage: SessionUsage,
    #[serde(default)]
    pub messages: Vec<StoredMessage>,
    #[serde(default)]
    pub pinned: bool,
    /// Model chosen for this conversation; `None` follows the global default,
    /// an empty choice means Auto (server default).
    #[serde(default)]
    pub model: Option<crate::config::ModelChoice>,
}

impl SessionRecord {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Default::default()
        }
    }

    /// What the sidebar shows as the conversation's name.
    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if !title.is_empty() && !title.eq_ignore_ascii_case("new session") {
            return title.to_string();
        }
        let prompt = self
            .first_prompt
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        if prompt.is_empty() {
            "New chat".to_string()
        } else {
            truncate_chars(prompt, 48)
        }
    }

    /// The compact usage summary for a row/tooltip.
    pub fn usage_label(&self) -> String {
        if self.usage.is_empty() {
            String::new()
        } else {
            self.usage.label()
        }
    }

    fn haystack_matches(&self, term: &str) -> bool {
        if self.title.to_lowercase().contains(term)
            || self.first_prompt.to_lowercase().contains(term)
        {
            return true;
        }
        self.messages
            .iter()
            .any(|m| m.text.to_lowercase().contains(term))
    }

    fn matches(&self, terms: &[String]) -> bool {
        terms.iter().all(|t| self.haystack_matches(t))
    }
}

/// Every conversation the app has seen, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStore {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub sessions: Vec<SessionRecord>,
    /// Conversations whose session tab the person closed. Closing never
    /// deletes: the record stays in history and only the tab goes away.
    #[serde(default)]
    pub closed_tabs: Vec<String>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self {
            version: STORE_VERSION,
            sessions: Vec::new(),
            closed_tabs: Vec::new(),
        }
    }

    /// Whether this conversation's tab was closed (it stays in history).
    pub fn is_closed(&self, id: &str) -> bool {
        self.closed_tabs.iter().any(|c| c == id)
    }

    /// Close a conversation's tab without touching its saved record.
    /// Returns true when the closed state changed.
    pub fn close_tab(&mut self, id: &str) -> bool {
        if id.is_empty() || self.is_closed(id) {
            return false;
        }
        self.closed_tabs.push(id.to_string());
        true
    }

    /// Reopen a closed conversation's tab; a no-op when it is already open.
    /// Returns true when the closed state changed.
    pub fn open_tab(&mut self, id: &str) -> bool {
        let before = self.closed_tabs.len();
        self.closed_tabs.retain(|c| c != id);
        self.closed_tabs.len() != before
    }

    pub fn find(&self, id: &str) -> Option<&SessionRecord> {
        self.sessions.iter().find(|s| s.id == id)
    }

    fn ensure(&mut self, id: &str) -> &mut SessionRecord {
        if let Some(pos) = self.sessions.iter().position(|s| s.id == id) {
            &mut self.sessions[pos]
        } else {
            self.sessions.push(SessionRecord::new(id));
            self.sessions.last_mut().unwrap()
        }
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut SessionRecord> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// Make sure a freshly created conversation has a record.
    pub fn ensure_record(&mut self, id: &str, now_ms: u64) {
        if id.is_empty() {
            return;
        }
        let rec = self.ensure(id);
        if rec.created_at == 0 {
            rec.created_at = now_ms;
        }
        rec.updated_at = rec.updated_at.max(now_ms);
    }

    /// Fold the old settings-held session metadata (`session_titles` and the
    /// pinned list) into the store so existing users keep their names.
    pub fn merge_titles(
        &mut self,
        titles: &std::collections::HashMap<String, String>,
        pinned: &[String],
    ) {
        for (id, title) in titles {
            if id.is_empty() {
                continue;
            }
            let rec = self.ensure(id);
            if rec.title.trim().is_empty() && !title.trim().is_empty() {
                rec.title = title.trim().to_string();
            }
        }
        for id in pinned {
            if id.is_empty() {
                continue;
            }
            self.ensure(id).pinned = true;
        }
        self.sort();
    }

    /// Merge the server's session list into the store, keeping local titles,
    /// usage and cached transcripts.
    pub fn upsert_server(&mut self, sessions: &[SessionInfo], folder: &str, now_ms: u64) {
        for info in sessions {
            if info.id.is_empty() {
                continue;
            }
            let title = clean_title(&info.title);
            let created = if info.time.created > 0 {
                info.time.created
            } else {
                now_ms
            };
            let updated = info.time.updated.max(created);
            let server_usage = info
                .tokens
                .as_ref()
                .map(usage_from_tokens)
                .unwrap_or_default();
            let rec = self.ensure(&info.id);
            if rec.title.is_empty() && !title.is_empty() {
                rec.title = title;
            }
            rec.created_at = if rec.created_at == 0 {
                created
            } else {
                rec.created_at.min(created).min(now_ms)
            };
            rec.updated_at = rec.updated_at.max(updated);
            if rec.folder.is_empty() {
                rec.folder = folder.to_string();
            }
            if rec.usage.is_empty() && !server_usage.is_empty() {
                rec.usage = server_usage;
            }
        }
        self.sort();
    }

    /// Cache a session's transcript, refreshing its message count, first
    /// prompt, title fallback and token/cost totals from message usage.
    pub fn sync_messages(
        &mut self,
        id: &str,
        messages: &[Message],
        model: Option<&str>,
        now_ms: u64,
    ) {
        if id.is_empty() {
            return;
        }
        let stored: Vec<StoredMessage> = messages.iter().map(StoredMessage::from_message).collect();
        let count = stored.len();
        let first_prompt = stored
            .iter()
            .find(|m| m.role == "user" && !m.text.trim().is_empty())
            .map(|m| truncate_chars(m.text.trim(), 160))
            .unwrap_or_default();
        let mut tokens_in = 0u64;
        let mut tokens_out = 0u64;
        let mut cost = 0.0f64;
        for m in &stored {
            tokens_in += m.input;
            tokens_out += m.output;
            cost += m.cost;
        }
        let rec = self.ensure(id);
        rec.message_count = count;
        rec.messages = stored;
        if !first_prompt.is_empty() {
            rec.first_prompt = first_prompt;
        }
        if rec.title.is_empty() || rec.title.eq_ignore_ascii_case("new session") {
            if let Some(prompt) = rec
                .first_prompt
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
            {
                rec.title = truncate_chars(prompt, 48);
            }
        }
        if tokens_in + tokens_out > 0 {
            rec.usage.input = tokens_in;
            rec.usage.output = tokens_out;
            if cost > 0.0 {
                rec.usage.cost = cost;
                rec.usage.estimated = false;
            } else {
                let est = estimate_cost(model.unwrap_or(""), tokens_in, tokens_out);
                if est > 0.0 && rec.usage.cost <= 0.0 {
                    rec.usage.cost = est;
                    rec.usage.estimated = true;
                }
            }
        }
        if count > 0 {
            rec.updated_at = rec.updated_at.max(now_ms);
        }
        self.sort();
    }

    /// Add one turn's token usage to a conversation (used when messages do not
    /// carry provider usage).
    pub fn accumulate_usage(
        &mut self,
        id: &str,
        input: u64,
        output: u64,
        cost: f64,
        model: Option<&str>,
    ) {
        if id.is_empty() || (input == 0 && output == 0 && cost <= 0.0) {
            return;
        }
        let rec = self.ensure(id);
        rec.usage.accumulate(input, output, cost, model);
    }

    pub fn record_from_usage(&mut self, id: &str, usage: Usage, model: Option<&str>) {
        self.accumulate_usage(id, usage.input, usage.output, usage.cost, model);
    }

    pub fn rename(&mut self, id: &str, title: &str) -> bool {
        let Some(rec) = self.find_mut(id) else {
            return false;
        };
        let title = title.trim();
        rec.title = if title.is_empty() {
            String::new()
        } else {
            title.to_string()
        };
        true
    }

    pub fn remove(&mut self, id: &str) -> Option<SessionRecord> {
        self.closed_tabs.retain(|c| c != id);
        let pos = self.sessions.iter().position(|s| s.id == id)?;
        Some(self.sessions.remove(pos))
    }

    /// Put a deleted record back (undo), replacing any placeholder with the
    /// same id.
    pub fn restore(&mut self, record: SessionRecord) {
        if let Some(pos) = self.sessions.iter().position(|s| s.id == record.id) {
            self.sessions[pos] = record;
        } else {
            self.sessions.push(record);
        }
        self.sort();
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) {
        if let Some(rec) = self.find_mut(id) {
            rec.pinned = pinned;
        }
    }

    /// Remember the model a conversation runs on.
    pub fn set_model(&mut self, id: &str, model: Option<crate::config::ModelChoice>) {
        self.ensure_record(id, 0);
        if let Some(rec) = self.find_mut(id) {
            rec.model = model;
        }
    }

    /// Conversations matching the search text, pinned first and newest next.
    /// Every whitespace-separated term must hit the title, first prompt, or
    /// any cached message body.
    pub fn filtered(&self, query: &str) -> Vec<&SessionRecord> {
        let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
        let mut out: Vec<&SessionRecord> =
            self.sessions.iter().filter(|s| s.matches(&terms)).collect();
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    fn sort(&mut self) {
        self.sessions.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    /// Cached transcript messages for a conversation, ready for rendering.
    pub fn messages_for(&self, id: &str) -> Vec<Message> {
        self.find(id)
            .map(|rec| rec.messages.iter().map(StoredMessage::to_message).collect())
            .unwrap_or_default()
    }

    pub fn usage_for(&self, id: &str) -> SessionUsage {
        self.find(id).map(|r| r.usage.clone()).unwrap_or_default()
    }

    /// Serialize the current (versioned) format.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Parse any format the store has ever written. Unreadable input yields an
    /// empty store instead of an error so a corrupt file never blocks startup.
    pub fn parse(text: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return Self::new();
        };
        let mut store = match value {
            Value::Array(items) => Self::from_items(&items),
            Value::Object(map) => {
                if let Some(items) = map.get("sessions").and_then(Value::as_array) {
                    let version = map
                        .get("version")
                        .and_then(Value::as_u64)
                        .unwrap_or(STORE_VERSION as u64) as u32;
                    let mut s = Self::from_items(items);
                    s.version = version;
                    s.closed_tabs = map
                        .get("closed_tabs")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    s
                } else if let Some(titles) = map.get("session_titles").and_then(Value::as_object) {
                    Self::from_legacy_settings(&map, titles)
                } else {
                    let mut s = Self::new();
                    for (id, title) in &map {
                        if id == "version" {
                            continue;
                        }
                        if let Some(title) = title.as_str() {
                            let mut rec = SessionRecord::new(id.clone());
                            rec.title = title.to_string();
                            s.sessions.push(rec);
                        }
                    }
                    s
                }
            }
            _ => Self::new(),
        };
        store.version = STORE_VERSION;
        store.sort();
        store
    }

    fn from_items(items: &[Value]) -> Self {
        let mut store = Self::new();
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let rec = if obj.contains_key("time") || obj.contains_key("parent_id") {
                let id = obj.get("id").and_then(Value::as_str).unwrap_or("");
                if id.is_empty() {
                    continue;
                }
                let mut rec = SessionRecord::new(id);
                rec.title = clean_title(obj.get("title").and_then(Value::as_str).unwrap_or(""));
                let time = obj.get("time");
                rec.created_at = time
                    .and_then(|t| t.get("created"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                rec.updated_at = time
                    .and_then(|t| t.get("updated"))
                    .and_then(Value::as_u64)
                    .unwrap_or(rec.created_at);
                if let Some(tokens) = obj.get("tokens") {
                    rec.usage = usage_from_tokens(tokens);
                }
                rec
            } else {
                match serde_json::from_value::<SessionRecord>(item.clone()) {
                    Ok(rec) if !rec.id.is_empty() => rec,
                    _ => continue,
                }
            };
            if let Some(pos) = store.sessions.iter().position(|s| s.id == rec.id) {
                store.sessions[pos] = rec;
            } else {
                store.sessions.push(rec);
            }
        }
        store
    }

    fn from_legacy_settings(
        map: &serde_json::Map<String, Value>,
        titles: &serde_json::Map<String, Value>,
    ) -> Self {
        let mut store = Self::new();
        let pinned: Vec<String> = map
            .get("pinned_sessions")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut folders: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        if let Some(by_folder) = map.get("session_by_folder").and_then(Value::as_object) {
            for (folder, id) in by_folder {
                if let Some(id) = id.as_str() {
                    folders
                        .entry(id.to_string())
                        .or_insert_with(|| folder.clone());
                }
            }
        }
        for (id, title) in titles {
            if id.is_empty() {
                continue;
            }
            let mut rec = SessionRecord::new(id.clone());
            rec.title = title.as_str().unwrap_or("").to_string();
            rec.pinned = pinned.iter().any(|p| p == id);
            rec.folder = folders.get(id).cloned().unwrap_or_default();
            store.sessions.push(rec);
        }
        for id in &pinned {
            if store.find(id).is_none() {
                let mut rec = SessionRecord::new(id.clone());
                rec.pinned = true;
                store.sessions.push(rec);
            }
        }
        store
    }

    /// File the store lives in, beside `settings.json`.
    pub fn path() -> PathBuf {
        crate::config::Settings::dir().join("agent_sessions.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .map(|text| Self::parse(&text))
            .unwrap_or_else(Self::new)
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = self.to_json();
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    pub fn save(&self) {
        let _ = self.save_to(&Self::path());
    }
}

fn usage_from_tokens(value: &Value) -> SessionUsage {
    let num = |keys: &[&str]| -> u64 {
        for key in keys {
            if let Some(n) = value.get(*key).and_then(Value::as_u64) {
                return n;
            }
        }
        0
    };
    let input = num(&["input", "prompt", "prompt_tokens", "input_tokens"]);
    let output = num(&["output", "completion", "completion_tokens", "output_tokens"]);
    let cost = value
        .get("cost")
        .and_then(Value::as_f64)
        .or_else(|| value.get("total_cost").and_then(Value::as_f64))
        .unwrap_or(0.0);
    SessionUsage {
        input,
        output,
        cost: if cost > 0.0 { cost } else { 0.0 },
        estimated: false,
    }
}

/// Per-million-token prices in USD, matched by model-name substring. Longer
/// (more specific) keys come first so `gpt-4o-mini` never matches `gpt-4o`.
pub const MODEL_PRICING: &[(&str, f64, f64)] = &[
    ("gpt-4o-mini", 0.15, 0.60),
    ("gpt-4.1-mini", 0.40, 1.60),
    ("gpt-4.1", 2.00, 8.00),
    ("gpt-4o", 2.50, 10.00),
    ("o4-mini", 1.10, 4.40),
    ("o3-mini", 1.10, 4.40),
    ("o3", 2.00, 8.00),
    ("claude-opus", 15.00, 75.00),
    ("claude-sonnet", 3.00, 15.00),
    ("claude-haiku", 0.80, 4.00),
    ("gemini-2.5-pro", 1.25, 10.00),
    ("gemini-2.5-flash", 0.30, 2.50),
    ("deepseek-reasoner", 0.55, 2.19),
    ("deepseek", 0.27, 1.10),
    ("grok", 3.00, 15.00),
    ("kimi", 0.60, 2.50),
    ("qwen", 0.40, 1.20),
];

/// `(input, output)` USD per million tokens for a model id/label.
pub fn pricing_for(model: &str) -> Option<(f64, f64)> {
    let lower = model.to_lowercase();
    if lower.is_empty() {
        return None;
    }
    MODEL_PRICING
        .iter()
        .find(|(key, _, _)| lower.contains(key))
        .map(|(_, input, output)| (*input, *output))
}

/// Estimated USD cost for a turn; `0.0` when the model has no pricing entry.
pub fn estimate_cost(model: &str, input: u64, output: u64) -> f64 {
    let Some((in_price, out_price)) = pricing_for(model) else {
        return 0.0;
    };
    input as f64 / 1_000_000.0 * in_price + output as f64 / 1_000_000.0 * out_price
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head.trim_end())
}

/// Strip Kilo's `· 2026-12-20T05:07:20` title suffix and reject the generic
/// "New session" placeholder.
pub fn clean_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let head = match trimmed.split_once('·') {
        Some((h, _)) => h.trim(),
        None => trimmed,
    };
    if head.is_empty() || head.eq_ignore_ascii_case("new session") {
        String::new()
    } else {
        head.to_string()
    }
}

/// Compact token count: `812`, `12.3k`, `1.2M`.
pub fn fmt_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// `$0.0123` for small amounts, `$1.20` once it exceeds a dollar.
pub fn fmt_cost(cost: f64) -> String {
    if cost >= 1.0 {
        format!("${:.2}", cost)
    } else if cost >= 0.0001 {
        format!("${:.4}", cost)
    } else {
        "$0.00".to_string()
    }
}

/// Friendly UTC stamp for a unix-millisecond timestamp: `Dec 28, 14:05`.
pub fn timestamp_label(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let _ = year;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mon = MONTHS[(month.clamp(1, 12) - 1) as usize];
    format!(
        "{} {}, {:02}:{:02}",
        mon,
        day,
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Howard Hinnant's civil-from-days algorithm.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

/// One row for the session sidebar: the store's record merged with any live
/// server sessions and local title overrides, filtered by `query`.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionListItem {
    pub id: String,
    pub title: String,
    pub updated_at: u64,
    pub message_count: usize,
    pub usage: SessionUsage,
    pub pinned: bool,
    pub snippet: String,
}

pub fn session_items(
    store: &SessionStore,
    server: &[SessionInfo],
    titles: &std::collections::HashMap<String, String>,
    query: &str,
) -> Vec<SessionListItem> {
    let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
    let mut items: Vec<SessionListItem> = Vec::new();
    for rec in &store.sessions {
        if !rec.matches(&terms) {
            continue;
        }
        let title = titles
            .get(&rec.id)
            .filter(|t| !t.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| rec.display_title());
        items.push(SessionListItem {
            id: rec.id.clone(),
            title,
            updated_at: rec.updated_at,
            message_count: rec.message_count,
            usage: rec.usage.clone(),
            pinned: rec.pinned,
            snippet: rec.first_prompt.clone(),
        });
    }
    for info in server {
        if info.id.is_empty() || store.find(&info.id).is_some() {
            continue;
        }
        let title = titles
            .get(&info.id)
            .filter(|t| !t.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| {
                let cleaned = clean_title(&info.title);
                if cleaned.is_empty() {
                    "New chat".to_string()
                } else {
                    cleaned
                }
            });
        let item = SessionListItem {
            id: info.id.clone(),
            title,
            updated_at: info.time.updated,
            message_count: 0,
            usage: SessionUsage::default(),
            pinned: false,
            snippet: String::new(),
        };
        let hay = format!("{} {}", item.title, item.snippet).to_lowercase();
        if terms.iter().all(|t| hay.contains(t)) {
            items.push(item);
        }
    }
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::Message;

    fn message(role: &str, text: &str, input: u64, output: u64, cost: f64) -> Message {
        serde_json::from_value(serde_json::json!({
            "info": {
                "role": role,
                "tokens": {"input": input, "output": output},
                "cost": cost,
            },
            "parts": [{"type": "text", "text": text}],
        }))
        .unwrap()
    }

    fn sample_server() -> Vec<SessionInfo> {
        serde_json::from_value(serde_json::json!([
            {"id": "ses_a", "title": "Fix parser bug · 2026-12-28T07:00:00", "time": {"created": 1000, "updated": 2000}},
            {"id": "ses_b", "title": "New session · 2026-12-28T06:00:00", "time": {"created": 900, "updated": 1500}},
            {"id": "ses_c", "title": "Write tests", "time": {"created": 800, "updated": 1200}},
        ]))
        .unwrap()
    }

    fn seeded_store() -> SessionStore {
        let mut store = SessionStore::new();
        store.upsert_server(&sample_server(), "C:/work/app", 5000);
        store.sync_messages(
            "ses_a",
            &[
                message("user", "Why does the parser choke on tabs?", 100, 0, 0.0),
                message(
                    "assistant",
                    "The tokenizer treats tabs as spaces.",
                    200,
                    50,
                    0.001,
                ),
            ],
            Some("claude-sonnet-4"),
            6000,
        );
        store.sync_messages(
            "ses_b",
            &[message("user", "Draft the release notes", 80, 0, 0.0)],
            Some("gpt-4o-mini"),
            7000,
        );
        store.sync_messages(
            "ses_c",
            &[message(
                "user",
                "Add integration tests for the sidebar",
                60,
                20,
                0.0,
            )],
            Some("deepseek-chat"),
            6500,
        );
        store
    }

    #[test]
    fn search_filters_by_title_and_message_content() {
        let store = seeded_store();
        let server = sample_server();
        let titles = std::collections::HashMap::new();
        let all = session_items(&store, &server, &titles, "");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].id, "ses_b", "newest updated session first");

        let by_title = session_items(&store, &server, &titles, "write tests");
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].id, "ses_c");

        let by_content = session_items(&store, &server, &titles, "tokenizer");
        assert_eq!(by_content.len(), 1);
        assert_eq!(by_content[0].id, "ses_a");

        let multi = session_items(&store, &server, &titles, "sidebar integration");
        assert_eq!(multi.len(), 1);
        assert_eq!(multi[0].id, "ses_c");

        let none = session_items(&store, &server, &titles, "nonexistent zzz");
        assert!(none.is_empty());

        let store_filtered = store.filtered("release notes");
        assert_eq!(store_filtered.len(), 1);
        assert_eq!(store_filtered[0].id, "ses_b");
    }

    #[test]
    fn cost_accumulates_per_session_with_estimation_fallback() {
        let mut store = seeded_store();
        let a = store.usage_for("ses_a");
        assert_eq!(a.input, 300);
        assert_eq!(a.output, 50);
        assert!((a.cost - 0.001).abs() < 1e-9);
        assert!(!a.estimated);

        // ses_c has no provider cost; the pricing table estimates it.
        let c = store.usage_for("ses_c");
        assert_eq!(c.input, 60);
        assert_eq!(c.output, 20);
        let expected = 60.0 / 1e6 * 0.27 + 20.0 / 1e6 * 1.10;
        assert!((c.cost - expected).abs() < 1e-12, "cost {}", c.cost);
        assert!(c.estimated);

        // A turn without message usage accumulates on top of the session.
        store.accumulate_usage("ses_a", 1000, 500, 0.0, Some("claude-sonnet-4"));
        let a2 = store.usage_for("ses_a");
        assert_eq!(a2.input, 1300);
        assert_eq!(a2.output, 550);
        let delta = 1000.0 / 1e6 * 3.0 + 500.0 / 1e6 * 15.0;
        assert!((a2.cost - (0.001 + delta)).abs() < 1e-9);
        assert!(a2.estimated);

        // Other sessions are untouched.
        assert_eq!(store.usage_for("ses_b").input, 80);
        assert!(store.usage_for("ses_b").label().contains("80 in / 0 out"));
    }

    #[test]
    fn estimate_cost_matches_pricing_constants() {
        let cost = estimate_cost("anthropic/claude-sonnet-4", 1_000_000, 1_000_000);
        assert!((cost - (3.0 + 15.0)).abs() < 1e-9);
        let mini = estimate_cost("gpt-4o-mini", 1_000_000, 0);
        assert!((mini - 0.15).abs() < 1e-9, "mini should beat gpt-4o");
        assert_eq!(estimate_cost("unknown-local-model", 1000, 1000), 0.0);
        assert_eq!(fmt_tokens(812), "812");
        assert_eq!(fmt_tokens(12_345), "12.3k");
        assert_eq!(fmt_cost(0.00123), "$0.0012");
    }

    #[test]
    fn rename_delete_restore_round_trip() {
        let mut store = seeded_store();
        assert!(store.rename("ses_a", "Parser investigation"));
        assert_eq!(
            store.filtered("Parser investigation")[0].title,
            "Parser investigation"
        );
        let removed = store.remove("ses_a").expect("removed");
        assert!(store.find("ses_a").is_none());
        store.restore(removed);
        assert_eq!(store.find("ses_a").unwrap().title, "Parser investigation");
        assert_eq!(store.find("ses_a").unwrap().usage.input, 300);
        assert!(store.rename("nope", "x") == false);
    }

    #[test]
    fn persistence_round_trips_new_format() {
        let store = seeded_store();
        let json = store.to_json();
        let back = SessionStore::parse(&json);
        assert_eq!(back.version, STORE_VERSION);
        assert_eq!(back, store);
        // Transcript survives so a split pane can render the cached chat.
        let msgs = back.messages_for("ses_a");
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].plain_text().contains("parser choke"));
        assert_eq!(back.usage_for("ses_a").output, 50);

        let dir = std::env::temp_dir().join("oxicode-agent-sessions-roundtrip");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("agent_sessions.json");
        store.save_to(&path).expect("save");
        let loaded = SessionStore::load_from(&path);
        assert_eq!(loaded, store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persistence_tolerates_old_formats() {
        // Old settings-style shape: titles map + pinned list + folder map.
        let legacy_settings = r#"{
            "session_titles": {"ses_old": "Legacy chat", "ses_two": "Second"},
            "pinned_sessions": ["ses_old", "ses_pinned_only"],
            "session_by_folder": {"C:/proj": "ses_two"}
        }"#;
        let store = SessionStore::parse(legacy_settings);
        assert_eq!(store.version, STORE_VERSION);
        assert_eq!(store.find("ses_old").unwrap().title, "Legacy chat");
        assert!(store.find("ses_old").unwrap().pinned);
        assert_eq!(store.find("ses_two").unwrap().folder, "C:/proj");
        assert!(store.find("ses_pinned_only").unwrap().pinned);
        assert_eq!(store.filtered("")[0].id, "ses_old");

        // Bare id -> title map.
        let flat = SessionStore::parse(r#"{"a": "Alpha", "b": "Beta"}"#);
        assert_eq!(flat.sessions.len(), 2);
        assert_eq!(flat.find("b").unwrap().title, "Beta");

        // Old array of server SessionInfo records.
        let legacy_array = SessionStore::parse(
            r#"[{"id":"s1","title":"Old A · 2026-12-01T10:00:00","time":{"created":10,"updated":20},"tokens":{"input":42,"output":7}}]"#,
        );
        let rec = legacy_array.find("s1").unwrap();
        assert_eq!(rec.title, "Old A");
        assert_eq!(rec.updated_at, 20);
        assert_eq!(rec.usage.input, 42);
        assert_eq!(rec.usage.output, 7);

        // Garbage and empty input stay safe.
        assert!(SessionStore::parse("not json").sessions.is_empty());
        assert!(SessionStore::parse("{}").sessions.is_empty());
        assert!(
            SessionStore::load_from(std::path::Path::new("nope/missing.json"))
                .sessions
                .is_empty()
        );
    }

    #[test]
    fn old_and_new_messages_convert_and_stamp_formats() {
        let msg = message("user", "hello", 5, 0, 0.0);
        let stored = StoredMessage::from_message(&msg);
        assert_eq!(stored.role, "user");
        assert_eq!(stored.text, "hello");
        let back = stored.to_message();
        assert!(back.is_user());
        assert_eq!(back.plain_text(), "hello");
        assert_eq!(back.usage().input, 5);

        assert_eq!(timestamp_label(0), "");
        // 2026-12-28T07:05:00Z
        assert_eq!(timestamp_label(1_798_441_500_000), "Dec 28, 07:05");
    }
}
