use crate::agent::types::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

const NORMAL_TIMEOUT: Duration = Duration::from_secs(25);

fn b64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Basic auth header for `kilo serve` when the CLI was started with a password.
pub fn auth_from_env() -> Option<String> {
    let password = std::env::var("KILO_SERVER_PASSWORD")
        .or_else(|_| std::env::var("OPENCODE_SERVER_PASSWORD"))
        .ok()?;
    if password.is_empty() {
        return None;
    }
    let user = std::env::var("KILO_SERVER_USERNAME")
        .or_else(|_| std::env::var("OPENCODE_SERVER_USERNAME"))
        .unwrap_or_else(|_| "kilo".to_string());
    Some(format!(
        "Basic {}",
        b64(format!("{user}:{password}").as_bytes())
    ))
}

/// Percent-encode a path for a query string, keeping the separators a
/// directory name needs to stay one value.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(*byte as char)
            }
            b'\\' => out.push_str("%5C"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[derive(Clone)]
pub struct KiloClient {
    pub base: String,
    auth: Option<String>,
    agent: ureq::Agent,
    stream_agent: ureq::Agent,
    /// The project this client talks to. One `kilo serve` process serves every
    /// folder once each request names its directory.
    directory: Option<String>,
}

impl KiloClient {
    pub fn new(base: impl Into<String>, auth: Option<String>) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(NORMAL_TIMEOUT))
            .user_agent("OxiCode")
            .build();
        let stream_config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(None)
            .user_agent("OxiCode")
            .build();
        Self {
            base: base.into().trim_end_matches('/').to_string(),
            auth,
            agent: ureq::Agent::new_with_config(config),
            stream_agent: ureq::Agent::new_with_config(stream_config),
            directory: None,
        }
    }

    /// Point this client at a project folder. Every project-scoped request
    /// carries it, so switching folders never needs a new server.
    pub fn with_directory(mut self, directory: Option<String>) -> Self {
        self.directory = directory.filter(|d| !d.trim().is_empty());
        self
    }

    fn url(&self, path: &str) -> String {
        let mut url = format!("{}{}", self.base, path);
        if let Some(dir) = &self.directory {
            if !path.starts_with("/global") {
                url.push(if url.contains('?') { '&' } else { '?' });
                url.push_str("directory=");
                url.push_str(&encode(dir));
            }
        }
        url
    }

    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let url = self.url(path);
        let resp = if method == "GET" {
            let mut req = self.agent.get(&url);
            if let Some(auth) = &self.auth {
                req = req.header("authorization", auth);
            }
            req.call()
        } else if method == "DELETE" {
            let mut req = self.agent.delete(&url);
            if let Some(auth) = &self.auth {
                req = req.header("authorization", auth);
            }
            req.call()
        } else {
            let mut req = if method == "POST" {
                self.agent.post(&url)
            } else if method == "PATCH" {
                self.agent.patch(&url)
            } else {
                return Err(format!("unsupported method {method}"));
            };
            if let Some(auth) = &self.auth {
                req = req.header("authorization", auth);
            }
            match body {
                Some(v) => req
                    .header("content-type", "application/json")
                    .send(v.to_string()),
                None => req.send_empty(),
            }
        };
        let mut resp = resp.map_err(|e| format!("{method} {path} failed: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("{method} {path}: reading body failed: {e}"))?;
        if !(200..300).contains(&status) {
            let snippet: String = text.chars().take(300).collect();
            return Err(format!("{method} {path} → HTTP {status} {snippet}"));
        }
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| format!("{method} {path}: bad JSON: {e}"))
    }

    pub fn health(&self) -> Result<String, String> {
        let value = self.request("GET", "/global/health", None)?;
        Ok(value
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string())
    }

    pub fn sessions(&self) -> Result<Vec<SessionInfo>, String> {
        let value = self.request("GET", "/session", None)?;
        let arr = value
            .as_array()
            .cloned()
            .or_else(|| value.get("value").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default();
        let mut sessions: Vec<SessionInfo> = arr
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .filter(|s: &SessionInfo| !s.id.is_empty())
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.time.updated));
        Ok(sessions)
    }

    pub fn agents(&self) -> Result<Vec<AgentInfo>, String> {
        let value = self.request("GET", "/agent", None)?;
        let arr = value
            .as_array()
            .cloned()
            .or_else(|| value.get("value").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default();
        let mut agents: Vec<AgentInfo> = arr
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .filter(|a: &AgentInfo| {
                !a.name.is_empty()
                    && a.mode != "subagent"
                    && !matches!(a.name.as_str(), "compaction" | "title" | "summary")
            })
            .collect();
        agents.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(agents)
    }

    /// The signed-in account, when Kilo reports one.
    pub fn profile(&self) -> Result<Option<crate::agent::types::Profile>, String> {
        let value = self.request("GET", "/kilo/profile", None)?;
        let profile = value.get("profile").cloned().unwrap_or(Value::Null);
        let field = |key: &str| {
            profile
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let (name, email) = (field("name"), field("email"));
        if name.is_empty() && email.is_empty() {
            Ok(None)
        } else {
            Ok(Some(crate::agent::types::Profile { name, email }))
        }
    }

    /// The name set in Kilo's own config, used when the account profile is not
    /// reachable (API-key setups have no profile to read).
    pub fn username(&self) -> Option<String> {
        let value = self.request("GET", "/config", None).ok()?;
        let name = value
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        (!name.is_empty()).then_some(name)
    }

    pub fn sign_out(&self) -> Result<(), String> {
        let value = self
            .request("DELETE", "/auth/kilo", None)
            .map_err(|e| map_sign_out_error(&e))?;
        if value.as_bool() == Some(false) {
            return Err(map_sign_out_error("HTTP 200 returned false"));
        }
        Ok(())
    }

    pub fn models(&self) -> Result<Vec<ModelRef>, String> {
        let value = self.request("GET", "/config/providers", None)?;
        Ok(parse_models(&value))
    }

    pub fn create_session(&self, title: Option<&str>) -> Result<SessionInfo, String> {
        let body = match title {
            Some(t) if !t.is_empty() => json!({ "title": t }),
            _ => json!({}),
        };
        let value = self.request("POST", "/session", Some(&body))?;
        serde_json::from_value(value).map_err(|e| format!("bad session payload: {e}"))
    }

    pub fn delete_session(&self, id: &str) -> Result<(), String> {
        self.request("DELETE", &format!("/session/{id}"), None)
            .map(|_| ())
    }

    pub fn messages(&self, id: &str) -> Result<Vec<Message>, String> {
        let value = self.request("GET", &format!("/session/{id}/message?limit=300"), None)?;
        let arr = value
            .as_array()
            .cloned()
            .or_else(|| value.get("value").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default();
        Ok(arr
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect())
    }

    pub fn todos(&self, id: &str) -> Result<Vec<Todo>, String> {
        let value = self.request("GET", &format!("/session/{id}/todo"), None)?;
        let arr = value
            .as_array()
            .cloned()
            .or_else(|| value.get("value").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default();
        Ok(arr
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect())
    }

    pub fn statuses(&self) -> Result<HashMap<String, RunStatus>, String> {
        let value = self.request("GET", "/session/status", None)?;
        let mut out = HashMap::new();
        if let Some(obj) = value.as_object() {
            for (sid, info) in obj {
                let kind = info.get("type").and_then(|v| v.as_str()).unwrap_or("idle");
                out.insert(
                    sid.clone(),
                    match kind {
                        "busy" => RunStatus::Busy,
                        "retry" => RunStatus::Retry,
                        _ => RunStatus::Idle,
                    },
                );
            }
        }
        Ok(out)
    }

    pub fn prompt_async(&self, id: &str, payload: &Value) -> Result<(), String> {
        self.request(
            "POST",
            &format!("/session/{id}/prompt_async"),
            Some(payload),
        )
        .map(|_| ())
    }

    /// Synchronous prompt: blocks until the run finishes and returns the
    /// assistant message. Used for short one-shot requests such as commit
    /// messages and inline AI edits.
    pub fn prompt_sync(&self, id: &str, payload: &Value) -> Result<Value, String> {
        self.request("POST", &format!("/session/{id}/message"), Some(payload))
    }

    pub fn abort(&self, id: &str) -> Result<(), String> {
        self.request("POST", &format!("/session/{id}/abort"), Some(&json!({})))
            .map(|_| ())
    }

    pub fn reply_permission(&self, sid: &str, pid: &str, response: &str) -> Result<(), String> {
        self.request(
            "POST",
            &format!("/session/{sid}/permissions/{pid}"),
            Some(&json!({ "response": response })),
        )
        .map(|_| ())
    }

    /// Blocking long-lived `/event` stream. Callers read chunks in a thread.
    pub fn open_events(&self) -> Result<ureq::Body, String> {
        let mut req = self.stream_agent.get(&self.url("/event"));
        if let Some(auth) = &self.auth {
            req = req.header("authorization", auth);
        }
        let resp = req.call().map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("event stream HTTP {status}"));
        }
        Ok(resp.into_body())
    }
}

/// Turn a raw sign-out failure into a message that says what went wrong and
/// what the person can try, while keeping the concrete error visible.
pub fn map_sign_out_error(raw: &str) -> String {
    let text = raw.trim();
    if text.contains("HTTP 404") {
        format!(
            "This Kilo server does not support sign-out (DELETE /auth/kilo returned 404). Update the Kilo Code CLI, or run `kilo account logout` in a terminal. Details: {text}"
        )
    } else if text.contains("HTTP 401") || text.contains("HTTP 403") {
        format!(
            "Kilo refused the sign-out request ({text}). Switch the Kilo server's mode off, or run `kilo account logout` in a terminal."
        )
    } else if text.contains("HTTP 200 returned false")
        || text.to_lowercase().contains("not signed in")
    {
        "Kilo reported no signed-in account to clear. Restart Kilo, then try signing out again."
            .to_string()
    } else if text.contains("HTTP 5") {
        format!("The Kilo server failed while signing out ({text}). Restart Kilo, then try again.")
    } else if text.contains("failed:") || text.contains("error sending request") {
        format!(
            "Could not reach the Kilo server to sign out ({text}). Restart Kilo, then try again."
        )
    } else {
        format!("Could not sign out of Kilo Code: {text}")
    }
}

/// One-shot prompt against the running Kilo kernel: opens a throwaway
/// session, waits for the reply text and deletes the session. Used for short
/// helpers like commit messages and pull request drafts; call it from a
/// background thread, never from the UI thread.
pub fn one_shot(
    prompt: &str,
    model: Option<&crate::config::ModelChoice>,
) -> Result<String, String> {
    let base = crate::agent::endpoint::kilo_base().ok_or_else(|| {
        "Kilo is not connected. Sign in from the agent panel, then try again.".to_string()
    })?;
    let client = KiloClient::new(base, auth_from_env());
    let session = client
        .create_session(Some("OxiCode helper"))
        .map_err(sign_in_hint)?;
    let result = (|| {
        let mut payload = json!({
            "parts": [{ "type": "text", "text": prompt }],
        });
        if let Some(model) = model {
            if !model.provider_id.is_empty() && !model.model_id.is_empty() {
                payload["model"] = json!({
                    "providerID": model.provider_id,
                    "modelID": model.model_id,
                });
            }
        }
        let reply = client
            .prompt_sync(&session.id, &payload)
            .map_err(sign_in_hint)?;
        let text = crate::agent::endpoint::extract_reply_text(&reply);
        if text.trim().is_empty() {
            return Err("The model returned an empty reply. Try again.".to_string());
        }
        Ok(text)
    })();
    let _ = client.delete_session(&session.id);
    result
}

fn sign_in_hint(err: String) -> String {
    let lower = err.to_lowercase();
    if lower.contains("http 401")
        || lower.contains("unauthor")
        || lower.contains("sign in")
        || lower.contains("not signed")
        || lower.contains("not connected")
        || lower.contains("auth")
    {
        return format!(
            "Not signed in to Kilo. Sign in from the agent panel, then try again. ({err})"
        );
    }
    err
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_is_a_query_value() {
        let client = KiloClient::new("http://127.0.0.1:1", None)
            .with_directory(Some(r"F:\Projects\Oxi Code".into()));
        assert_eq!(
            client.url("/session"),
            "http://127.0.0.1:1/session?directory=F:%5CProjects%5COxi%20Code"
        );
        assert_eq!(
            client.url("/global/health"),
            "http://127.0.0.1:1/global/health"
        );
        let bare = KiloClient::new("http://127.0.0.1:1", None);
        assert_eq!(bare.url("/session"), "http://127.0.0.1:1/session");
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"kilo:secret"), "a2lsbzpzZWNyZXQ=");
    }

    #[test]
    fn sign_out_deletes_the_auth_entry_not_the_enrollment() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntrue",
            );
            request
        });
        let client = KiloClient::new(format!("http://{addr}"), None);
        assert!(client.sign_out().is_ok(), "HTTP 200 true signs out");
        let request = server.join().expect("server");
        let first = request.lines().next().unwrap_or_default();
        assert!(
            first.starts_with("DELETE /auth/kilo"),
            "sign-out must call DELETE /auth/kilo, got: {first}"
        );
    }

    #[test]
    fn sign_out_maps_404_to_a_clear_endpoint_hint() {
        let msg = map_sign_out_error("DELETE /auth/kilo → HTTP 404 Not Found");
        assert!(msg.contains("does not support sign-out"));
        assert!(msg.contains("kilo account logout"));
        assert!(msg.contains("HTTP 404"), "keeps the concrete error");
    }

    #[test]
    fn sign_out_maps_unreachable_server_to_restart_hint() {
        let msg = map_sign_out_error("DELETE /auth/kilo failed: error sending request");
        assert!(msg.contains("Could not reach the Kilo server"));
        assert!(msg.contains("Restart Kilo"));
        assert!(msg.contains("error sending request"));
    }

    #[test]
    fn sign_out_maps_false_result_to_restart_hint() {
        let msg = map_sign_out_error("HTTP 200 returned false");
        assert!(msg.contains("no signed-in account"));
        assert!(msg.contains("Restart Kilo"));
    }

    #[test]
    fn sign_out_mapping_keeps_unknown_errors_verbatim() {
        let msg = map_sign_out_error("some unexpected failure");
        assert!(msg.starts_with("Could not sign out of Kilo Code:"));
        assert!(msg.contains("some unexpected failure"));
    }
}
