//! Local model provider: talks to an Ollama server over HTTP
//! (`/api/tags`, `/api/chat`, `/api/generate`). Pure request/response, no
//! streaming, so it works with any Ollama build and is easy to stub in tests.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;

use crate::config::ModelChoice;

pub const PROVIDER_ID: &str = "ollama";
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:11434";

const CHAT_TIMEOUT: Duration = Duration::from_secs(120);
const GENERATE_TIMEOUT: Duration = Duration::from_secs(20);
const TAGS_TIMEOUT: Duration = Duration::from_secs(4);

/// Which backend a model selection should be routed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Kilo,
    Ollama,
}

/// Decide whether a model selection targets the local Ollama provider.
/// Kilo stays the default for every other selection (and for `None`).
pub fn route_for(model: Option<&ModelChoice>) -> Route {
    match model {
        Some(m) if m.is_ollama() => Route::Ollama,
        _ => Route::Kilo,
    }
}

/// A `ModelChoice` pointing at one local Ollama model.
pub fn choice_for(model: &str) -> ModelChoice {
    ModelChoice {
        provider_id: PROVIDER_ID.to_string(),
        model_id: model.trim().to_string(),
    }
}

/// One entry of `GET /api/tags`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub modified_at: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Body returned by `GET /api/tags`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagsResponse {
    #[serde(default)]
    pub models: Vec<TagEntry>,
}

impl TagsResponse {
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .models
            .iter()
            .map(|m| {
                let name = m.name.trim();
                if name.is_empty() {
                    m.model.as_deref().unwrap_or("").trim().to_string()
                } else {
                    name.to_string()
                }
            })
            .filter(|n| !n.is_empty())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

/// One chat turn sent to `POST /api/chat`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
}

/// Body of `POST /api/chat`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub stream: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<ChatOptions>,
}

/// Reply of a non-streaming `POST /api/chat`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatResponse {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub message: ChatMessage,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub done_reason: Option<String>,
    #[serde(default)]
    pub total_duration: Option<u64>,
    #[serde(default)]
    pub prompt_eval_count: Option<u64>,
    #[serde(default)]
    pub eval_count: Option<u64>,
}

/// Body of `POST /api/generate`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GenerateRequest {
    pub model: String,
    pub prompt: String,
    pub stream: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<GenerateOptions>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GenerateOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num_predict: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<Vec<String>>,
}

/// Reply of a non-streaming `POST /api/generate`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerateResponse {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub response: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub done_reason: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ErrorBody {
    #[serde(default)]
    error: String,
}

/// An HTTP client for one Ollama server base URL.
#[derive(Clone)]
pub struct OllamaClient {
    base: String,
}

impl OllamaClient {
    pub fn new(base: impl AsRef<str>) -> Self {
        Self {
            base: normalize_base(base.as_ref()),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        timeout: Duration,
    ) -> Result<String, String> {
        let url = format!("{}{}", self.base, path);
        let agent_config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .user_agent("OxiCode")
            .build();
        let agent = ureq::Agent::new_with_config(agent_config);
        let mut resp = match method {
            "GET" => agent.get(&url).call(),
            "POST" => agent
                .post(&url)
                .header("content-type", "application/json")
                .send(body.unwrap_or("{}")),
            other => return Err(format!("unsupported method {other}")),
        }
        .map_err(|e| {
            format!(
                "Could not reach Ollama at {}. Make sure Ollama is running ({e}).",
                self.base
            )
        })?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Ollama {path}: reading the reply failed: {e}"))?;
        if !(200..300).contains(&status) {
            return Err(http_error(&text, status));
        }
        Ok(text)
    }

    /// `GET /api/tags` → the installed model names.
    pub fn tags(&self) -> Result<Vec<String>, String> {
        let text = self.call("GET", "/api/tags", None, TAGS_TIMEOUT)?;
        let parsed: TagsResponse =
            serde_json::from_str(&text).map_err(|e| format!("Ollama /api/tags: bad JSON: {e}"))?;
        Ok(parsed.names())
    }

    /// `POST /api/chat` with `stream: false` → the assistant's reply text.
    pub fn chat(&self, model: &str, messages: &[ChatMessage]) -> Result<String, String> {
        let model = model.trim();
        if model.is_empty() {
            return Err("No Ollama model selected. Pick one in Settings → Models.".into());
        }
        let request = ChatRequest {
            model: model.to_string(),
            messages: messages.to_vec(),
            stream: false,
            options: None,
        };
        let body = serde_json::to_string(&request)
            .map_err(|e| format!("Could not encode the Ollama request: {e}"))?;
        let text = self
            .call("POST", "/api/chat", Some(&body), CHAT_TIMEOUT)
            .map_err(|e| model_error(e, model))?;
        let reply: ChatResponse =
            serde_json::from_str(&text).map_err(|e| format!("Ollama /api/chat: bad JSON: {e}"))?;
        Ok(reply.message.content)
    }

    /// `POST /api/generate` with `stream: false` → the raw completion text.
    pub fn generate(&self, model: &str, prompt: &str) -> Result<String, String> {
        let model = model.trim();
        if model.is_empty() {
            return Err("No Ollama model selected. Pick one in Settings → Models.".into());
        }
        let request = GenerateRequest {
            model: model.to_string(),
            prompt: prompt.to_string(),
            stream: false,
            options: Some(GenerateOptions {
                num_predict: Some(128),
                temperature: Some(0.2),
                stop: Some(vec!["\n\n".into()]),
            }),
        };
        let body = serde_json::to_string(&request)
            .map_err(|e| format!("Could not encode the Ollama request: {e}"))?;
        let text = self
            .call("POST", "/api/generate", Some(&body), GENERATE_TIMEOUT)
            .map_err(|e| model_error(e, model))?;
        let reply: GenerateResponse = serde_json::from_str(&text)
            .map_err(|e| format!("Ollama /api/generate: bad JSON: {e}"))?;
        Ok(reply.response)
    }
}

pub fn normalize_base(base: &str) -> String {
    let trimmed = base.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        DEFAULT_BASE_URL.to_string()
    } else {
        trimmed.to_string()
    }
}

fn http_error(body: &str, status: u16) -> String {
    let detail = serde_json::from_str::<ErrorBody>(body)
        .map(|e| e.error)
        .unwrap_or_default();
    let detail = detail.trim();
    if detail.is_empty() {
        format!("Ollama returned HTTP {status}")
    } else {
        format!("Ollama returned HTTP {status}: {detail}")
    }
}

/// Make a missing-model failure actionable while keeping other errors intact.
fn model_error(err: String, model: &str) -> String {
    let lower = err.to_lowercase();
    if lower.contains("not found") || lower.contains("does not exist") || lower.contains("404") {
        format!(
            "Ollama model \"{model}\" is not installed ({err}). Run `ollama pull {model}` and try again."
        )
    } else {
        err
    }
}

/// Result of the last background reachability check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub running: bool,
    pub checked: bool,
    pub reachable: bool,
    pub base: String,
    pub models: Vec<String>,
    pub error: Option<String>,
}

fn probe_slot() -> &'static Mutex<Probe> {
    static SLOT: std::sync::OnceLock<Mutex<Probe>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(Probe::default()))
}

pub fn cached_probe() -> Probe {
    probe_slot().lock().map(|p| p.clone()).unwrap_or_default()
}

/// Check `{base}/api/tags` synchronously. Never panics; failures are reported
/// in the returned `Probe`.
pub fn probe_sync(base: &str) -> Probe {
    let base = normalize_base(base);
    match OllamaClient::new(&base).tags() {
        Ok(models) => Probe {
            running: false,
            checked: true,
            reachable: true,
            base,
            models,
            error: None,
        },
        Err(err) => Probe {
            running: false,
            checked: true,
            reachable: false,
            base,
            models: Vec::new(),
            error: Some(err),
        },
    }
}

/// Start (or reuse) a background check of `{base}/api/tags`.
pub fn probe_async(base: &str) {
    let base = normalize_base(base);
    {
        let Ok(mut slot) = probe_slot().lock() else {
            return;
        };
        if slot.running && slot.base == base {
            return;
        }
        *slot = Probe {
            running: true,
            checked: false,
            reachable: false,
            base: base.clone(),
            models: Vec::new(),
            error: None,
        };
    }
    let _ = std::thread::Builder::new()
        .name("oxicode-ollama-probe".into())
        .spawn(move || {
            let result = probe_sync(&base);
            if let Ok(mut slot) = probe_slot().lock() {
                *slot = result;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_prefers_kilo_and_uses_ollama_only_when_selected() {
        assert_eq!(route_for(None), Route::Kilo);
        let kilo = ModelChoice {
            provider_id: "kilo".into(),
            model_id: "kilo-auto/free".into(),
        };
        assert_eq!(route_for(Some(&kilo)), Route::Kilo);
        let local = choice_for("qwen2.5-coder:7b");
        assert_eq!(route_for(Some(&local)), Route::Ollama);
        assert!(local.is_ollama());
        assert_eq!(local.label(), "qwen2.5-coder:7b");
    }

    #[test]
    fn default_base_and_normalization() {
        assert_eq!(normalize_base(""), DEFAULT_BASE_URL);
        assert_eq!(
            normalize_base("  http://127.0.0.1:11434/  "),
            "http://127.0.0.1:11434"
        );
    }

    #[test]
    fn tags_names_sort_and_dedup() {
        let resp: TagsResponse = serde_json::from_str(
            r#"{"models":[{"name":"qwen2.5-coder:7b"},{"name":"llama3:latest"},{"name":"qwen2.5-coder:7b"}]}"#,
        )
        .unwrap();
        assert_eq!(resp.names(), vec!["llama3:latest", "qwen2.5-coder:7b"]);
    }
}
