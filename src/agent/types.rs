use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Instant;

/// Where the in-app Kilo device sign-in is in its lifecycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SignInPhase {
    #[default]
    Idle,
    /// The login command was launched but has not printed the code yet.
    Starting,
    /// The code and verification URL were shown; polling for approval.
    Waiting,
    Succeeded,
    Cancelled,
    Failed,
    TimedOut,
}

/// In-app Kilo account sign-in (device flow).
#[derive(Clone, Debug, Default)]
pub struct SignInState {
    pub phase: SignInPhase,
    pub waiting: bool,
    pub url: Option<String>,
    pub code: Option<String>,
    pub error: Option<String>,
    /// Set when the browser could not be launched, so the card can show the
    /// URL and copy buttons prominently instead.
    pub browser_error: Option<String>,
    /// When the signed-in confirmation landed; the card shows it briefly and
    /// then dismisses itself.
    pub succeeded_at: Option<Instant>,
}

impl SignInState {
    /// Idle → Starting: the user asked to sign in and the command is launching.
    pub fn begin(&mut self) {
        self.phase = SignInPhase::Starting;
        self.waiting = true;
        self.url = None;
        self.code = None;
        self.error = None;
        self.browser_error = None;
        self.succeeded_at = None;
    }

    /// Starting/Waiting → Waiting once the verification URL or code arrives.
    /// Late events after a cancel or success are ignored.
    pub fn challenge(&mut self, url: Option<String>, code: Option<String>) {
        if !matches!(self.phase, SignInPhase::Starting | SignInPhase::Waiting) {
            return;
        }
        if url.is_some() {
            self.url = url;
        }
        if code.is_some() {
            self.code = code;
        }
        if self.url.is_some() || self.code.is_some() {
            self.phase = SignInPhase::Waiting;
        }
        self.waiting = true;
        self.error = None;
    }

    pub fn succeed(&mut self) {
        if matches!(
            self.phase,
            SignInPhase::Idle | SignInPhase::Cancelled | SignInPhase::Succeeded
        ) {
            return;
        }
        self.phase = SignInPhase::Succeeded;
        self.waiting = false;
        self.error = None;
        self.browser_error = None;
        self.succeeded_at = Some(Instant::now());
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        if matches!(self.phase, SignInPhase::Cancelled | SignInPhase::Succeeded) {
            return;
        }
        let message = message.into();
        if self.phase == SignInPhase::Failed && self.error.as_deref() == Some(message.as_str()) {
            return;
        }
        self.phase = SignInPhase::Failed;
        self.waiting = false;
        self.succeeded_at = None;
        self.error = Some(message);
    }

    pub fn timeout(&mut self, message: impl Into<String>) {
        if matches!(self.phase, SignInPhase::Cancelled | SignInPhase::Succeeded) {
            return;
        }
        self.phase = SignInPhase::TimedOut;
        self.waiting = false;
        self.succeeded_at = None;
        self.error = Some(message.into());
    }

    pub fn cancel(&mut self) {
        self.phase = SignInPhase::Cancelled;
        self.waiting = false;
        self.error = None;
        self.browser_error = None;
        self.succeeded_at = None;
    }

    /// Another status path (profile refresh, kernel ready, account poll)
    /// reported the account signed in: drop any stale failure state and close
    /// the card. A flow still starting or waiting flips to the success card.
    pub fn confirm_signed_in(&mut self) {
        if self.has_failed() {
            *self = SignInState::default();
        } else if self.is_waiting() {
            self.succeed();
        }
    }

    pub fn is_starting(&self) -> bool {
        self.phase == SignInPhase::Starting
    }

    pub fn is_succeeded(&self) -> bool {
        self.phase == SignInPhase::Succeeded
    }

    pub fn is_waiting(&self) -> bool {
        matches!(self.phase, SignInPhase::Starting | SignInPhase::Waiting)
    }

    pub fn is_open(&self) -> bool {
        matches!(
            self.phase,
            SignInPhase::Starting
                | SignInPhase::Waiting
                | SignInPhase::Failed
                | SignInPhase::TimedOut
        )
    }

    pub fn has_failed(&self) -> bool {
        matches!(self.phase, SignInPhase::Failed | SignInPhase::TimedOut)
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct SessionInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub time: SessionTime,
    #[serde(default)]
    pub tokens: Option<Value>,
    #[serde(default)]
    pub parent_id: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct SessionTime {
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct AgentInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub built_in: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct ModelInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub capabilities: Value,
    /// Reasoning variants, either a map keyed by name or a bare list.
    #[serde(default)]
    pub variants: Value,
}

/// Variant names in the order the picker shows them.
fn variant_order(name: &str) -> (u8, String) {
    let rank = match name {
        "none" | "off" => 0,
        "minimal" | "low" => 1,
        "medium" | "mid" => 2,
        "high" => 3,
        "max" => 4,
        "xhigh" | "extra" => 5,
        _ => 3,
    };
    (rank, name.to_lowercase())
}

fn variants_of(value: &Value) -> Vec<String> {
    let mut names: Vec<String> = match value {
        Value::Object(map) => map
            .iter()
            .filter(|(_, v)| v.get("disabled").and_then(Value::as_bool) != Some(true))
            .map(|(k, _)| k.clone())
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.get("id").and_then(Value::as_str).map(str::to_string))
            })
            .collect(),
        _ => Vec::new(),
    };
    names.sort_by_cached_key(|n| variant_order(n));
    names.dedup();
    names
}

/// The signed-in Kilo account, when there is one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub email: String,
}

impl Profile {
    /// What to show next to the composer: the display name, else the address.
    pub fn display(&self) -> &str {
        if !self.name.is_empty() {
            &self.name
        } else {
            &self.email
        }
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Provider {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub models: BTreeMap<String, ModelInfo>,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct ProvidersResponse {
    #[serde(default)]
    pub providers: Vec<Provider>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ModelRef {
    pub provider_id: String,
    pub model_id: String,
    pub label: String,
    pub provider_label: String,
    /// Reasoning variants the provider offers for this model (`low`, `high`,
    /// `max`, …). Empty when the model has a single behaviour.
    pub variants: Vec<String>,
    /// The model accepts image input.
    pub vision: bool,
}

impl ModelRef {
    pub fn choice(&self) -> crate::config::ModelChoice {
        crate::config::ModelChoice {
            provider_id: self.provider_id.clone(),
            model_id: self.model_id.clone(),
        }
    }

    /// Best-effort free-tier detection used by the "free agents only" filter.
    pub fn is_free(&self) -> bool {
        let hay =
            format!("{} {} {}", self.model_id, self.label, self.provider_label).to_lowercase();
        hay.contains("free") || hay.contains("auto")
    }

    pub fn matches(&self, id: &str) -> bool {
        self.model_id == id
            || self.label == id
            || format!("{}/{}", self.provider_id, self.model_id) == id
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct MessageInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub time: Option<Value>,
    #[serde(default)]
    pub error: Option<Value>,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub tokens: Option<Value>,
    #[serde(default)]
    pub cost: Option<f64>,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct ToolState {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub metadata: Value,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Part {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default, rename = "callID")]
    pub call_id: Option<String>,
    #[serde(default)]
    pub state: Option<ToolState>,
    #[serde(default)]
    pub synthetic: Option<bool>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub mime: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub files: Option<Vec<String>>,
    #[serde(default)]
    pub hash: Option<String>,
    #[serde(default)]
    pub error: Option<Value>,
}

impl Part {
    pub fn text(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }

    /// A readable error carried by this part, from its own `error` field or
    /// the failed tool state's.
    pub fn error_text(&self) -> Option<String> {
        self.error.as_ref().and_then(error_value_text).or_else(|| {
            self.state
                .as_ref()
                .and_then(|s| s.error.as_deref())
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(str::to_string)
        })
    }
}

/// Pull a readable message out of Kilo's `error` payloads, which are either a
/// plain string or `{ name, data: { message, … } }`.
pub fn error_value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Object(map) => {
            let data = map.get("data");
            let msg = data
                .and_then(|d| d.get("message").or_else(|| d.get("error")))
                .and_then(Value::as_str)
                .or_else(|| map.get("message").and_then(Value::as_str))
                .or_else(|| map.get("error").and_then(Value::as_str))
                .map(str::trim)
                .filter(|m| !m.is_empty());
            let name = map
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty());
            match (name, msg) {
                (Some(n), Some(m)) => Some(format!("{n}: {m}")),
                (None, Some(m)) => Some(m.to_string()),
                (Some(n), None) => Some(n.to_string()),
                (None, None) => None,
            }
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Message {
    #[serde(default)]
    pub info: MessageInfo,
    #[serde(default)]
    pub parts: Vec<Part>,
}

pub fn export_markdown(title: &str, messages: &[Message]) -> String {
    let mut body = format!(
        "# {title}

_Exported from OxiCode_
"
    );
    for msg in messages {
        let who = if msg.is_user() {
            "You"
        } else if msg.is_assistant() {
            "OxiCode"
        } else {
            continue;
        };
        let text = msg.plain_text();
        if text.trim().is_empty() {
            continue;
        }
        body.push_str(&format!(
            "
## {who}

{text}
"
        ));
    }
    body
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cost: f64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input + self.output
    }
}

fn token_count(value: Option<&Value>) -> u64 {
    let Some(value) = value else {
        return 0;
    };
    if let Some(n) = value.as_u64() {
        return n;
    }
    let field = |key: &str| value.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
    let direct = field("input") + field("output");
    if direct > 0 {
        return direct;
    }
    value
        .get("total")
        .and_then(|v| v.as_u64())
        .unwrap_or(field("prompt") + field("completion"))
}

impl Message {
    pub fn usage(&self) -> Usage {
        Usage {
            input: token_count(self.info.tokens.as_ref().and_then(|t| t.get("input"))),
            output: token_count(self.info.tokens.as_ref().and_then(|t| t.get("output"))),
            cost: self.info.cost.unwrap_or(0.0),
        }
    }

    pub fn is_user(&self) -> bool {
        self.info.role.eq_ignore_ascii_case("user")
    }

    pub fn is_assistant(&self) -> bool {
        self.info.role.eq_ignore_ascii_case("assistant")
    }

    pub fn plain_text(&self) -> String {
        self.parts
            .iter()
            .filter(|p| p.kind == "text")
            .map(|p| p.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A readable error carried by the message itself, if Kilo reported one.
    pub fn error_text(&self) -> Option<String> {
        self.info.error.as_ref().and_then(error_value_text)
    }
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Todo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub priority: String,
}

impl Todo {
    pub fn done(&self) -> bool {
        matches!(self.status.as_str(), "completed" | "cancelled")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RunStatus {
    #[default]
    Idle,
    Busy,
    Retry,
}

#[derive(Clone, Debug, Default)]
pub struct PendingPermission {
    pub session_id: String,
    pub permission_id: String,
    pub title: String,
    pub kind: String,
    pub target: String,
    pub detail: Option<String>,
}

#[derive(Clone, Debug)]
pub enum AgentStatus {
    Offline(String),
    Starting,
    Ready { version: String, cli: String },
}

#[derive(Clone, Debug)]
pub struct AgentEvent {
    pub kind: String,
    pub props: Value,
    pub directory: String,
}

/// Parse one upstream SSE data frame.
pub fn parse_event(data: &str) -> Option<AgentEvent> {
    let value: Value = serde_json::from_str(data).ok()?;
    let inner = value.get("payload").unwrap_or(&value);
    let kind = inner.get("type")?.as_str()?.to_string();
    let props = inner.get("properties").cloned().unwrap_or(Value::Null);
    if !props.is_object() {
        return None;
    }
    let directory = value
        .get("directory")
        .and_then(|d| d.as_str())
        .unwrap_or("")
        .to_string();
    Some(AgentEvent {
        kind,
        props,
        directory,
    })
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{head}…")
}

/// Map a permission event payload (either the 1.18 or the newer shape).
pub fn permission_from_props(props: &Value) -> Option<PendingPermission> {
    let obj = props.as_object()?;
    let id = obj.get("id")?.as_str()?.to_string();
    let session_id = obj.get("sessionID")?.as_str()?.to_string();
    let patterns: Vec<String> = obj
        .get("patterns")
        .and_then(|p| p.as_array())
        .or_else(|| obj.get("pattern").and_then(|p| p.as_array()))
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let kind = obj
        .get("permission")
        .and_then(|v| v.as_str())
        .or_else(|| obj.get("type").and_then(|v| v.as_str()))
        .unwrap_or("tool")
        .to_string();
    let metadata = obj.get("metadata");
    let what = obj
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| patterns.first().cloned())
        .or_else(|| {
            metadata
                .and_then(|m| m.get("command"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .or_else(|| {
            metadata
                .and_then(|m| m.get("path"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| kind.clone());
    let title = if what == kind || what.starts_with(&format!("{kind}: ")) {
        what.clone()
    } else {
        format!("{kind}: {}", shorten(&what, 90))
    };
    let always: Vec<String> = obj
        .get("always")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Some(PendingPermission {
        session_id,
        permission_id: id,
        title: shorten(&title, 300),
        kind,
        target: shorten(&what, 300),
        detail: if always.is_empty() {
            None
        } else {
            Some(shorten(
                &format!("“Always” remembers: {}", always.join(", ")),
                300,
            ))
        },
    })
}

pub fn parse_models(value: &Value) -> Vec<ModelRef> {
    let providers: Vec<Provider> =
        if let Some(arr) = value.get("providers").and_then(|p| p.as_array()) {
            arr.iter()
                .filter_map(|p| serde_json::from_value(p.clone()).ok())
                .collect()
        } else if let Some(arr) = value.get("all").and_then(|p| p.as_array()) {
            arr.iter()
                .filter_map(|p| serde_json::from_value(p.clone()).ok())
                .collect()
        } else {
            serde_json::from_value::<ProvidersResponse>(value.clone())
                .map(|r| r.providers)
                .unwrap_or_default()
        };
    let mut out = Vec::new();
    for p in providers {
        let provider_label = if p.name.is_empty() {
            p.id.clone()
        } else {
            p.name.clone()
        };
        for (id, model) in p.models {
            let name = if model.name.is_empty() {
                if model.id.is_empty() {
                    id.clone()
                } else {
                    model.id.clone()
                }
            } else {
                model.name
            };
            out.push(ModelRef {
                provider_id: p.id.clone(),
                model_id: if model.id.is_empty() { id } else { model.id },
                label: name,
                provider_label: provider_label.clone(),
                variants: variants_of(&model.variants),
                vision: model
                    .capabilities
                    .get("input")
                    .and_then(|i| i.get("image"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }
    out.sort_by_cached_key(|m| m.label.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_variants_parse_in_effort_order() {
        let value = serde_json::json!({
            "providers": [{
                "id": "p",
                "name": "P",
                "models": {
                    "m": {
                        "id": "m",
                        "name": "Model",
                        "variants": {
                            "high": {},
                            "none": {},
                            "max": {},
                            "low": { "disabled": true }
                        }
                    }
                }
            }]
        });
        let models = parse_models(&value);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].variants, vec!["none", "high", "max"]);
    }

    #[test]
    fn aggregates_usage_tokens() {
        let msg = Message {
            info: MessageInfo {
                id: "1".into(),
                role: "assistant".into(),
                tokens: Some(serde_json::json!({"input": 120, "output": 30})),
                cost: Some(0.0025),
                ..Default::default()
            },
            parts: vec![],
        };
        let usage = msg.usage();
        assert_eq!(usage.input, 120);
        assert_eq!(usage.output, 30);
        assert_eq!(usage.total(), 150);
        assert!((usage.cost - 0.0025).abs() < 1e-9);
    }

    #[test]
    fn exports_readable_markdown() {
        let msgs = vec![
            Message {
                info: MessageInfo {
                    id: "1".into(),
                    role: "user".into(),
                    ..Default::default()
                },
                parts: vec![Part {
                    kind: "text".into(),
                    text: Some("hello".into()),
                    ..Default::default()
                }],
            },
            Message {
                info: MessageInfo {
                    id: "2".into(),
                    role: "assistant".into(),
                    ..Default::default()
                },
                parts: vec![Part {
                    kind: "text".into(),
                    text: Some("world".into()),
                    ..Default::default()
                }],
            },
        ];
        let md = export_markdown("Demo", &msgs);
        assert!(md.starts_with("# Demo"));
        assert!(md.contains(
            "## You

hello"
        ));
        assert!(md.contains(
            "## OxiCode

world"
        ));
    }

    #[test]
    fn parses_wrapped_and_bare_events() {
        let wrapped = r#"{"directory":"/proj","payload":{"type":"session.idle","properties":{"sessionID":"s1"}}}"#;
        let ev = parse_event(wrapped).unwrap();
        assert_eq!(ev.kind, "session.idle");
        assert_eq!(ev.props["sessionID"], "s1");
        assert_eq!(ev.directory, "/proj");

        let bare = r#"{"type":"message.updated","properties":{}}"#;
        assert_eq!(parse_event(bare).unwrap().kind, "message.updated");
        assert!(parse_event("not json").is_none());
        assert!(parse_event(r#"{"type":"x","properties":[]}"#).is_none());
    }

    #[test]
    fn maps_permission_payloads() {
        let props = serde_json::json!({
            "id":"per_1","sessionID":"ses_1","permission":"bash",
            "patterns":["rm -rf /tmp/x"],"always":["rm *"],
            "metadata":{"command":"rm -rf /tmp/x"}
        });
        let p = permission_from_props(&props).unwrap();
        assert_eq!(p.permission_id, "per_1");
        assert_eq!(p.kind, "bash");
        assert!(p.title.contains("rm -rf /tmp/x"));
        assert!(p.detail.unwrap().contains("rm *"));
    }

    #[test]
    fn permissions_need_ids() {
        assert!(permission_from_props(&serde_json::json!({"type":"edit"})).is_none());
    }

    #[test]
    fn parses_model_catalog() {
        let value = serde_json::json!({
            "providers": [
                {"id":"kilo","name":"Kilo","models":{"kilo-auto/free":{"id":"kilo-auto/free","name":"Kilo Auto (Free)"}}},
                {"id":"openrouter","models":{"qwen/qwen3":{"id":"qwen/qwen3"}}}
            ]
        });
        let models = parse_models(&value);
        assert_eq!(models.len(), 2);
        assert!(models.iter().any(|m| m.label == "Kilo Auto (Free)"));
        assert!(models
            .iter()
            .any(|m| m.model_id == "qwen/qwen3" && m.label == "qwen/qwen3"));
    }

    #[test]
    fn message_roles_and_text() {
        let msg: Message = serde_json::from_str(
            r#"{"info":{"role":"assistant"},"parts":[{"type":"text","text":"hi"},{"type":"tool","tool":"bash"}]}"#,
        )
        .unwrap();
        assert!(msg.is_assistant());
        assert_eq!(msg.plain_text(), "hi");
    }

    #[test]
    fn sign_in_state_runs_through_its_phases() {
        let mut state = SignInState::default();
        assert_eq!(state.phase, SignInPhase::Idle);
        assert!(!state.is_open());

        state.begin();
        assert_eq!(state.phase, SignInPhase::Starting);
        assert!(state.is_waiting());

        state.challenge(
            Some("https://uts.kiloapps.io/device".into()),
            Some("DVTT-RMMK".into()),
        );
        assert_eq!(state.phase, SignInPhase::Waiting);
        assert!(state.is_open());
        assert_eq!(state.url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(state.code.as_deref(), Some("DVTT-RMMK"));

        state.succeed();
        assert_eq!(state.phase, SignInPhase::Succeeded);
        assert!(!state.waiting);
        assert!(!state.is_open());
    }

    #[test]
    fn sign_in_failure_cancel_and_timeout_are_distinct() {
        let mut failed = SignInState::default();
        failed.begin();
        failed.challenge(None, Some("ABCD-EFGH".into()));
        failed.fail("device code expired");
        assert_eq!(failed.phase, SignInPhase::Failed);
        assert_eq!(failed.error.as_deref(), Some("device code expired"));
        assert!(failed.has_failed());
        assert!(!failed.waiting);

        let mut timed_out = SignInState::default();
        timed_out.begin();
        timed_out.timeout("Sign-in timed out");
        assert_eq!(timed_out.phase, SignInPhase::TimedOut);
        assert!(timed_out.has_failed());
        assert_eq!(timed_out.error.as_deref(), Some("Sign-in timed out"));

        let mut cancelled = SignInState::default();
        cancelled.begin();
        cancelled.challenge(Some("https://example.com".into()), Some("CODE".into()));
        cancelled.cancel();
        assert_eq!(cancelled.phase, SignInPhase::Cancelled);
        assert!(!cancelled.is_open());
        assert!(cancelled.error.is_none());
    }

    #[test]
    fn late_sign_in_events_cannot_reopen_a_closed_flow() {
        let mut state = SignInState::default();
        state.begin();
        state.cancel();
        state.challenge(Some("https://example.com".into()), Some("LATE".into()));
        assert_eq!(state.phase, SignInPhase::Cancelled);
        assert!(state.code.is_none());

        let mut done = SignInState::default();
        done.begin();
        done.succeed();
        done.fail("too late");
        assert_eq!(done.phase, SignInPhase::Succeeded);
    }

    #[test]
    fn success_sets_the_dismiss_time_and_stays_closed() {
        let mut state = SignInState::default();
        state.begin();
        state.challenge(None, Some("ABCD-EFGH".into()));
        state.succeed();
        assert!(state.is_succeeded());
        assert!(!state.is_open());
        assert!(state.succeeded_at.is_some());
        state.fail("Sign-in failed: too late");
        assert!(state.is_succeeded());
        assert!(state.error.is_none());

        let mut cancelled = SignInState::default();
        cancelled.begin();
        cancelled.cancel();
        cancelled.succeed();
        assert_eq!(cancelled.phase, SignInPhase::Cancelled);
        assert!(cancelled.succeeded_at.is_none());
        assert!(!cancelled.is_succeeded());
    }

    #[test]
    fn duplicate_failures_keep_the_same_message() {
        let mut state = SignInState::default();
        state.begin();
        state.fail("Sign-in failed: device code expired");
        assert_eq!(
            state.error.as_deref(),
            Some("Sign-in failed: device code expired")
        );
        state.fail("Sign-in failed: device code expired");
        assert_eq!(
            state.error.as_deref(),
            Some("Sign-in failed: device code expired")
        );
        state.fail("Sign-in failed: refused");
        assert_eq!(state.error.as_deref(), Some("Sign-in failed: refused"));
    }

    #[test]
    fn failure_is_dropped_when_success_lands_for_the_same_attempt() {
        let mut state = SignInState::default();
        state.begin();
        state.challenge(
            Some("https://uts.kiloapps.io/device".into()),
            Some("ABCD-EFGH".into()),
        );
        state.fail("Sign-in failed: --auto auto-approve permissions that are not explicitly denied (dangerous!)");
        assert!(state.has_failed());
        state.succeed();
        assert!(state.is_succeeded());
        assert!(state.error.is_none());
        assert!(state.succeeded_at.is_some());
        state.fail("Sign-in failed: late duplicate");
        assert!(state.is_succeeded(), "late failure cannot override success");
        assert!(state.error.is_none());
    }

    #[test]
    fn signed_in_status_from_another_path_clears_stale_failure() {
        let mut failed = SignInState::default();
        failed.begin();
        failed.fail("Sign-in failed: --auto auto-approve permissions that are not explicitly denied (dangerous!)");
        assert!(failed.has_failed());
        failed.confirm_signed_in();
        assert_eq!(failed.phase, SignInPhase::Idle);
        assert!(failed.error.is_none());
        assert!(!failed.is_open());

        let mut waiting = SignInState::default();
        waiting.begin();
        waiting.challenge(Some("https://uts.kiloapps.io/device".into()), None);
        waiting.confirm_signed_in();
        assert!(waiting.is_succeeded());
        assert!(waiting.error.is_none());
    }
}
