//! The built-in HTTP client: Thunder Client's request model, its saved
//! collections and the worker that sends a request off the UI thread.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Verb of a request, in the order the picker lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    #[serde(rename = "GET")]
    Get,
    #[serde(rename = "POST")]
    Post,
    #[serde(rename = "PUT")]
    Put,
    #[serde(rename = "PATCH")]
    Patch,
    #[serde(rename = "DELETE")]
    Delete,
    #[serde(rename = "HEAD")]
    Head,
    #[serde(rename = "OPTIONS")]
    Options,
}

impl Method {
    pub const ALL: [Method; 7] = [
        Method::Get,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
        Method::Head,
        Method::Options,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
            Method::Delete => "DELETE",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
        }
    }

    /// Methods that carry a request body.
    pub fn has_body(self) -> bool {
        !matches!(self, Method::Get | Method::Head | Method::Options)
    }
}

/// One key/value row: a query parameter, a header or a form field.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kv {
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
}

fn yes() -> bool {
    true
}

impl Kv {
    pub fn new() -> Self {
        Self {
            on: true,
            key: String::new(),
            value: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BodyKind {
    #[default]
    None,
    Json,
    Text,
    Form,
}

impl BodyKind {
    pub const ALL: [BodyKind; 4] = [
        BodyKind::None,
        BodyKind::Json,
        BodyKind::Text,
        BodyKind::Form,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BodyKind::None => "No Body",
            BodyKind::Json => "JSON",
            BodyKind::Text => "Text",
            BodyKind::Form => "Form URL Encoded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AuthKind {
    #[default]
    None,
    Bearer,
    Basic,
}

impl AuthKind {
    pub const ALL: [AuthKind; 3] = [AuthKind::None, AuthKind::Bearer, AuthKind::Basic];

    pub fn label(self) -> &'static str {
        match self {
            AuthKind::None => "No Auth",
            AuthKind::Bearer => "Bearer Token",
            AuthKind::Basic => "Basic Auth",
        }
    }
}

/// A request exactly as Thunder Client models one: method, URL, the enabled
/// query parameters, the header rows, the body and its auth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_method")]
    pub method: Method,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub params: Vec<Kv>,
    #[serde(default)]
    pub headers: Vec<Kv>,
    #[serde(default)]
    pub body_kind: BodyKind,
    #[serde(default)]
    pub body: String,
    /// Form rows, used when `body_kind` is [`BodyKind::Form`].
    #[serde(default)]
    pub form: Vec<Kv>,
    #[serde(default)]
    pub auth: AuthKind,
    #[serde(default)]
    pub auth_value: String,
}

fn default_method() -> Method {
    Method::Get
}

impl Default for Request {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            method: Method::Get,
            url: String::new(),
            params: vec![Kv::new()],
            headers: vec![Kv::new()],
            body_kind: BodyKind::None,
            body: String::new(),
            form: vec![Kv::new()],
            auth: AuthKind::None,
            auth_value: String::new(),
        }
    }
}

/// What came back: always present once a send finished, even on a transport
/// failure (which is reported in `error` with `status` 0).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Response {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub time_ms: u64,
    pub size: usize,
    pub error: Option<String>,
}

impl Response {
    /// Status families drive the colour of the pill, the way Thunder Client
    /// paints them: 2xx green, 3xx blue, 4xx amber, 5xx red.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn is_json(&self) -> bool {
        let header = self
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.to_ascii_lowercase())
            .unwrap_or_default();
        header.contains("json") || looks_like_json(&self.body)
    }
}

fn looks_like_json(body: &str) -> bool {
    let trimmed = body.trim_start();
    trimmed.starts_with('{') || trimmed.starts_with('[')
}

/// A named group of saved requests, the way Thunder Client's collections work.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    #[serde(default)]
    pub requests: Vec<Request>,
}

/// One line of the history list: enough to show and to restore the request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub method: Method,
    pub url: String,
    pub status: u16,
    pub time_ms: u64,
    pub request: Request,
}

/// Everything the client stores between sessions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub collections: Vec<Collection>,
    #[serde(default)]
    pub env: Vec<Kv>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

const MAX_HISTORY: usize = 50;

impl Store {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("Could not save requests: {e}"))
    }

    pub fn find(&self, id: &str) -> Option<&Request> {
        self.collections
            .iter()
            .flat_map(|c| c.requests.iter())
            .find(|r| r.id == id)
    }

    /// Save `request` into its collection (creating it if needed).
    pub fn upsert(&mut self, request: Request) {
        if let Some(existing) = self
            .collections
            .iter_mut()
            .flat_map(|c| c.requests.iter_mut())
            .find(|r| r.id == request.id)
        {
            *existing = request;
        }
    }

    pub fn push_history(&mut self, entry: HistoryEntry) {
        self.history.insert(0, entry);
        self.history.truncate(MAX_HISTORY);
    }
}

/// Where an id comes from when a new request is made or saved.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    format!("r{stamp:x}-{n}")
}

/// Substitute `{{name}}` with the environment values, the way Thunder Client
/// resolves its variables before a request goes out.
pub fn resolve(text: &str, env: &[Kv]) -> String {
    let mut out = text.to_string();
    for pair in env.iter().filter(|k| k.on && !k.key.trim().is_empty()) {
        let needle = format!("{{{{{}}}}}", pair.key.trim());
        if out.contains(&needle) {
            out = out.replace(&needle, pair.value.trim());
        }
    }
    out
}

/// The URL a request actually hits: base plus the enabled query rows.
pub fn full_url(request: &Request, env: &[Kv]) -> String {
    let base = resolve(request.url.trim(), env);
    let mut query: Vec<String> = request
        .params
        .iter()
        .filter(|p| p.on && !p.key.trim().is_empty())
        .map(|p| {
            format!(
                "{}={}",
                encode(&resolve(p.key.trim(), env)),
                encode(&resolve(p.value.trim(), env))
            )
        })
        .collect();
    if query.is_empty() {
        return base;
    }
    let sep = if base.contains('?') {
        if base.ends_with('?') || base.ends_with('&') {
            ""
        } else {
            "&"
        }
    } else {
        "?"
    };
    let joined = std::mem::take(&mut query).join("&");
    format!("{base}{sep}{joined}")
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'*' => {
                out.push(byte as char)
            }
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Header rows as they go out, with the auth header added.
pub fn headers_for(request: &Request, env: &[Kv]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = request
        .headers
        .iter()
        .filter(|h| h.on && !h.key.trim().is_empty())
        .map(|h| (resolve(h.key.trim(), env), resolve(h.value.trim(), env)))
        .collect();
    let value = resolve(request.auth_value.trim(), env);
    match request.auth {
        AuthKind::None => {}
        AuthKind::Bearer if !value.is_empty() => {
            out.push(("Authorization".into(), format!("Bearer {value}")));
        }
        AuthKind::Basic if !value.is_empty() => {
            out.push(("Authorization".into(), format!("Basic {value}")));
        }
        _ => {}
    }
    out
}

/// The body bytes for the request, plus the content type it implies.
pub fn body_for(request: &Request, env: &[Kv]) -> Option<(String, Option<String>)> {
    match request.body_kind {
        BodyKind::None => None,
        BodyKind::Json => Some((
            resolve(&request.body, env),
            Some("application/json".to_string()),
        )),
        BodyKind::Text => Some((resolve(&request.body, env), None)),
        BodyKind::Form => {
            let rows: Vec<Kv> = request
                .form
                .iter()
                .filter(|f| f.on && !f.key.trim().is_empty())
                .cloned()
                .collect();
            if rows.is_empty() {
                return None;
            }
            let body = rows
                .iter()
                .map(|f| {
                    format!(
                        "{}={}",
                        encode(&resolve(f.key.trim(), env)),
                        encode(&resolve(f.value.trim(), env))
                    )
                })
                .collect::<Vec<_>>()
                .join("&");
            Some((body, Some("application/x-www-form-urlencoded".into())))
        }
    }
}

/// Format a size the way Thunder Client labels it (B, kB, MB).
pub fn size_label(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} kB", bytes as f32 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f32 / (1024.0 * 1024.0))
    }
}

/// Pretty-print a JSON body when it parses; anything else comes back as is.
pub fn pretty_body(body: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| body.to_string()),
        Err(_) => body.to_string(),
    }
}

fn agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    ureq::Agent::config_builder()
        .user_agent(concat!("OxiCode/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// Send one request on the calling thread.
pub fn send(request: &Request, env: &[Kv]) -> Response {
    let url = full_url(request, env);
    if url.trim().is_empty() {
        return Response {
            error: Some("Enter a URL to send".into()),
            ..Default::default()
        };
    }
    let url = if url.contains("://") {
        url
    } else {
        format!("http://{url}")
    };
    let started = Instant::now();
    let mut builder = ureq::http::Request::builder()
        .method(request.method.label())
        .uri(url.as_str());
    let mut content_type: Option<String> = None;
    for (key, value) in headers_for(request, env) {
        if key.eq_ignore_ascii_case("content-type") {
            content_type = Some(value.clone());
        }
        builder = builder.header(key.as_str(), value.as_str());
    }
    let payload = if request.method.has_body() {
        body_for(request, env)
    } else {
        None
    };
    if content_type.is_none() {
        if let Some((_, Some(kind))) = &payload {
            builder = builder.header("content-type", kind.as_str());
        }
    }
    let agent = agent();
    let sent = match payload {
        Some((body, _)) => match builder.body(body) {
            Ok(request) => agent.run(request),
            Err(err) => {
                return Response {
                    error: Some(format!("Could not build the request: {err}")),
                    ..Default::default()
                }
            }
        },
        None => match builder.body(()) {
            Ok(request) => agent.run(request),
            Err(err) => {
                return Response {
                    error: Some(format!("Could not build the request: {err}")),
                    ..Default::default()
                }
            }
        },
    };
    match sent {
        Ok(mut response) => {
            let status = response.status();
            let mut text = String::new();
            if request.method != Method::Head {
                match response.body_mut().read_to_string() {
                    Ok(body) => text = body,
                    Err(err) => {
                        return Response {
                            status: status.as_u16(),
                            status_text: status.canonical_reason().unwrap_or_default().to_string(),
                            error: Some(format!("Could not read the response: {err}")),
                            time_ms: started.elapsed().as_millis() as u64,
                            ..Default::default()
                        };
                    }
                }
            }
            let size = text.len();
            let headers = response
                .headers()
                .iter()
                .map(|(k, v)| {
                    (
                        k.as_str().to_string(),
                        v.to_str().unwrap_or_default().to_string(),
                    )
                })
                .collect();
            Response {
                status: status.as_u16(),
                status_text: status.canonical_reason().unwrap_or_default().to_string(),
                headers,
                body: text,
                time_ms: started.elapsed().as_millis() as u64,
                size,
                error: None,
            }
        }
        Err(err) => Response {
            error: Some(format!("{err}")),
            time_ms: started.elapsed().as_millis() as u64,
            ..Default::default()
        },
    }
}

/// Live client state: what is being edited, what came back and the saved
/// collections, plus the worker channel behind a send.
pub struct Api {
    pub store: Store,
    pub path: PathBuf,
    pub current: Request,
    pub response: Option<Response>,
    pub running: bool,
    /// Index into `store.collections` when the current request is saved.
    pub saved_in: Option<usize>,
    /// Which request tab is open: params, headers, body or auth.
    pub req_tab: usize,
    /// Which response tab is open: body or headers.
    pub resp_tab: usize,
    /// The inline save bar, its two fields and the last note it showed.
    pub save_open: bool,
    pub save_name: String,
    pub save_collection: String,
    pub message: Option<String>,
    tx: Sender<(u64, Request, Response)>,
    rx: Receiver<(u64, Request, Response)>,
    seq: u64,
    /// Write time of the store when we last read or wrote it, so a change
    /// made by the agent over MCP is picked up without a restart.
    stamp: Option<std::time::SystemTime>,
}

impl Api {
    pub fn new(path: PathBuf) -> Self {
        let store = Store::load(&path);
        let stamp = file_stamp(&path);
        let (tx, rx) = channel();
        Self {
            store,
            path,
            current: Request::default(),
            response: None,
            running: false,
            saved_in: None,
            req_tab: 0,
            resp_tab: 0,
            save_open: false,
            save_name: String::new(),
            save_collection: String::new(),
            message: None,
            tx,
            rx,
            seq: 0,
            stamp,
        }
    }

    pub fn reload(&mut self, path: PathBuf) {
        self.path = path;
        self.store = Store::load(&self.path);
        self.stamp = file_stamp(&self.path);
        self.saved_in = None;
    }

    /// Persist the store and remember when we wrote it.
    pub fn save_store(&mut self) -> Result<(), String> {
        let result = self.store.save(&self.path);
        self.stamp = file_stamp(&self.path);
        result
    }

    /// Pick up edits another process made to the store (the agent's MCP
    /// tools). Returns `true` when it reloaded.
    pub fn sync_from_disk(&mut self) -> bool {
        let stamp = file_stamp(&self.path);
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        self.store = Store::load(&self.path);
        self.saved_in = self
            .store
            .collections
            .iter()
            .position(|c| c.requests.iter().any(|r| r.id == self.current.id));
        true
    }

    /// Start a fresh request (Thunder Client's "+").
    pub fn new_request(&mut self) {
        if self.current.id.is_empty() {
            self.current = Request::default();
            return;
        }
        self.current = Request {
            id: new_id(),
            ..Default::default()
        };
        self.response = None;
        self.saved_in = None;
    }

    /// Send the current request on a worker thread; poll picks up the answer.
    pub fn send(&mut self) {
        if self.running {
            return;
        }
        self.running = true;
        self.seq += 1;
        let seq = self.seq;
        let request = self.current.clone();
        let env = self.store.env.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let response = send(&request, &env);
            let _ = tx.send((seq, request, response));
        });
    }

    /// Drain a finished send; `true` when a response landed.
    pub fn poll(&mut self) -> bool {
        let mut landed = false;
        while let Ok((seq, request, response)) = self.rx.try_recv() {
            if seq != self.seq {
                continue;
            }
            self.running = false;
            self.store.push_history(HistoryEntry {
                method: request.method,
                url: full_url(&request, &self.store.env),
                status: response.status,
                time_ms: response.time_ms,
                request,
            });
            let _ = self.save_store();
            self.response = Some(response);
            landed = true;
        }
        landed
    }

    /// Save the current request into a collection (creating one named after
    /// the URL's host the first time).
    pub fn save_current(&mut self, collection: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        let collection = collection.trim();
        if name.is_empty() {
            return Err("Give the request a name".into());
        }
        if collection.is_empty() {
            return Err("Give the collection a name".into());
        }
        if self.current.id.is_empty() {
            self.current.id = new_id();
        }
        self.current.name = name.to_string();
        let mut request = self.current.clone();
        request.headers = request.headers.clone();
        let index = match self
            .store
            .collections
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(collection))
        {
            Some(index) => index,
            None => {
                self.store.collections.push(Collection {
                    name: collection.to_string(),
                    requests: Vec::new(),
                });
                self.store.collections.len() - 1
            }
        };
        let slot = self.store.collections[index]
            .requests
            .iter()
            .position(|r| r.id == request.id);
        match slot {
            Some(slot) => self.store.collections[index].requests[slot] = request,
            None => self.store.collections[index].requests.push(request),
        }
        self.saved_in = Some(index);
        self.save_store()
    }

    /// Delete a saved request by id.
    pub fn delete_request(&mut self, id: &str) {
        for collection in &mut self.store.collections {
            collection.requests.retain(|r| r.id != id);
        }
        self.store.collections.retain(|c| !c.requests.is_empty());
        if self.current.id == id {
            self.saved_in = None;
            self.current = Request {
                id: new_id(),
                ..Default::default()
            };
        }
        let _ = self.save_store();
    }

    /// Open a saved request in the editor.
    pub fn open(&mut self, request: Request) {
        self.current = request;
        self.response = None;
        self.saved_in = None;
    }
}

fn file_stamp(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Default storage location for the workspace: inside `.oxicode`, beside the
/// other per-folder files, falling back to the app's own directory.
pub fn store_path(workspace: Option<&Path>) -> PathBuf {
    match workspace {
        Some(root) => root.join(".oxicode").join("api.json"),
        None => crate::config::Settings::dir().join("api.json"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(url: &str) -> Request {
        Request {
            url: url.to_string(),
            id: "r1".into(),
            name: "Test".into(),
            ..Default::default()
        }
    }

    #[test]
    fn query_rows_join_the_url_skipping_disabled_ones() {
        let mut req = request("https://api.test/users");
        req.params = vec![
            Kv {
                on: true,
                key: "page".into(),
                value: "2".into(),
            },
            Kv {
                on: false,
                key: "off".into(),
                value: "1".into(),
            },
            Kv {
                on: true,
                key: "q".into(),
                value: "a b".into(),
            },
        ];
        assert_eq!(full_url(&req, &[]), "https://api.test/users?page=2&q=a%20b");
        // A URL that already carries a query keeps it.
        let mut req = request("https://api.test/users?sort=asc");
        req.params = vec![Kv {
            on: true,
            key: "page".into(),
            value: "2".into(),
        }];
        assert_eq!(
            full_url(&req, &[]),
            "https://api.test/users?sort=asc&page=2"
        );
    }

    #[test]
    fn environment_variables_fill_in_every_part() {
        let env = vec![
            Kv {
                on: true,
                key: "host".into(),
                value: "http://localhost:8080".into(),
            },
            Kv {
                on: true,
                key: "token".into(),
                value: "abc123".into(),
            },
        ];
        let mut req = request("{{host}}/v1/items");
        req.headers = vec![Kv {
            on: true,
            key: "X-Trace".into(),
            value: "{{token}}".into(),
        }];
        req.auth = AuthKind::Bearer;
        req.auth_value = "{{token}}".into();
        assert_eq!(full_url(&req, &env), "http://localhost:8080/v1/items");
        let headers = headers_for(&req, &env);
        assert!(headers.contains(&("X-Trace".into(), "abc123".into())));
        assert!(headers.contains(&("Authorization".into(), "Bearer abc123".into())));
        // Unknown names are left alone rather than eating the text.
        assert_eq!(resolve("{{nope}}/x", &env), "{{nope}}/x");
    }

    #[test]
    fn bodies_carry_the_content_type_they_imply() {
        let mut req = request("https://api.test");
        req.body_kind = BodyKind::Json;
        req.body = r#"{"a":1}"#.into();
        let (body, kind) = body_for(&req, &[]).expect("a json body");
        assert_eq!(body, r#"{"a":1}"#);
        assert_eq!(kind.as_deref(), Some("application/json"));

        req.body_kind = BodyKind::Form;
        req.form = vec![
            Kv {
                on: true,
                key: "name".into(),
                value: "Oxi Code".into(),
            },
            Kv {
                on: true,
                key: "skip".into(),
                value: "".into(),
            },
        ];
        let (body, kind) = body_for(&req, &[]).expect("a form body");
        assert_eq!(body, "name=Oxi%20Code&skip=");
        assert_eq!(kind.as_deref(), Some("application/x-www-form-urlencoded"));

        req.body_kind = BodyKind::None;
        assert!(body_for(&req, &[]).is_none());
    }

    #[test]
    fn pretty_body_formats_json_and_passes_text_through() {
        assert_eq!(pretty_body(r#"{"a":1}"#), "{\n  \"a\": 1\n}");
        assert_eq!(pretty_body("plain text"), "plain text");
        let mut response = Response {
            status: 200,
            body: "{\"ok\":true}".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            ..Default::default()
        };
        assert!(response.is_json());
        assert!(response.ok());
        response.status = 500;
        assert!(!response.ok());
    }

    #[test]
    fn sizes_read_in_thunder_clients_units() {
        assert_eq!(size_label(512), "512 B");
        assert_eq!(size_label(2048), "2.0 kB");
        assert_eq!(size_label(3 * 1024 * 1024), "3.00 MB");
    }

    #[test]
    fn a_store_round_trips_through_disk() {
        let path = std::env::temp_dir().join(format!("oxicode-api-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = Store::default();
        store.collections.push(Collection {
            name: "Users".into(),
            requests: vec![Request {
                name: "List".into(),
                url: "https://api.test/users".into(),
                ..request("https://api.test/users")
            }],
        });
        store.env = vec![Kv {
            on: true,
            key: "host".into(),
            value: "https://api.test".into(),
        }];
        store.save(&path).expect("saved");
        let back = Store::load(&path);
        assert_eq!(back, store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn history_keeps_the_newest_entries_first_and_capped() {
        let mut store = Store::default();
        for i in 0..60 {
            store.push_history(HistoryEntry {
                method: Method::Get,
                url: format!("https://api.test/{i}"),
                status: 200,
                time_ms: 1,
                request: request("https://api.test"),
            });
        }
        assert_eq!(store.history.len(), MAX_HISTORY);
        assert_eq!(store.history[0].url, "https://api.test/59");
    }

    #[test]
    fn saving_puts_a_request_in_a_collection_and_again_replaces_it() {
        let path =
            std::env::temp_dir().join(format!("oxicode-api-save-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut api = Api::new(path.clone());
        api.current = request("https://api.test/users");
        api.save_current("Users", "List users").expect("saved");
        assert_eq!(api.store.collections.len(), 1);
        assert_eq!(api.store.collections[0].requests.len(), 1);
        assert_eq!(api.store.collections[0].requests[0].name, "List users");

        api.current.name = "ignored".into();
        api.current.url = "https://api.test/users?page=2".into();
        api.save_current("Users", "List users")
            .expect("saved again");
        assert_eq!(
            api.store.collections[0].requests.len(),
            1,
            "saving the same request twice must not duplicate it"
        );
        assert_eq!(
            api.store.collections[0].requests[0].url,
            "https://api.test/users?page=2"
        );

        let id = api.current.id.clone();
        api.delete_request(&id);
        assert!(api.store.collections.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_request_without_a_url_reports_instead_of_firing() {
        let response = send(&Request::default(), &[]);
        assert_eq!(response.status, 0);
        assert_eq!(response.error.as_deref(), Some("Enter a URL to send"));
    }
}
