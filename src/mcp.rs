//! OxiCode's API client, exposed to the IDE's agent over MCP (JSON-RPC on
//! stdio) so Kilo can send requests, read the collections and fill the
//! environment the same way a person does in the client pane.

use crate::api::{self, AuthKind, BodyKind, HistoryEntry, Kv, Method, Request, Store};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const PROTOCOL: &str = "2024-11-05";
const BODY_LIMIT: usize = 24_000;

/// Where the client's store lives: the project first, then the app's own
/// directory when the agent runs outside a folder.
fn workspace() -> PathBuf {
    if let Some(dir) = std::env::var_os("OXICODE_WORKSPACE") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn store_path() -> PathBuf {
    let dir = workspace();
    // The agent's cwd is the project, but a nested process may start deeper;
    // the nearest `.oxicode` folder owns the store.
    let mut probe = Some(dir.as_path());
    while let Some(found) = probe {
        if found.join(".oxicode").is_dir() {
            return api::store_path(Some(found));
        }
        probe = found.parent();
    }
    api::store_path(Some(&dir))
}

/// Run the stdio MCP server until stdin closes.
pub fn serve() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(reply) = handle(&message) else {
            continue;
        };
        if writeln!(out, "{reply}").is_err() || out.flush().is_err() {
            break;
        }
    }
}

fn handle(message: &Value) -> Option<String> {
    let method = message.get("method")?.as_str()?;
    let id = message.get("id").cloned();
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    // Notifications carry no id and get no reply.
    let id = id?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "oxicode-api", "version": env!("CARGO_PKG_VERSION") }
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(&name, &args) {
                Ok(text) => json!({
                    "content": [{ "type": "text", "text": text }],
                    "isError": false
                }),
                Err(err) => json!({
                    "content": [{ "type": "text", "text": err }],
                    "isError": true
                }),
            }
        }
        "resources/list" => json!({ "resources": [] }),
        "prompts/list" => json!({ "prompts": [] }),
        other => {
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("unknown method {other}") }
                })
                .to_string(),
            );
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
}

fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": "send_request",
            "description": "Send an HTTP request through OxiCode's API client. The response comes back as status, timing, headers and body, and the call is recorded in the client's History. Supports {{name}} variables from the client's environment and can save the request into a collection.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Request URL, may contain {{env}} variables." },
                    "method": { "type": "string", "description": "GET, POST, PUT, PATCH, DELETE, HEAD or OPTIONS. Default GET." },
                    "headers": { "type": "object", "description": "Header name to value.", "additionalProperties": { "type": "string" } },
                    "params": { "type": "object", "description": "Query parameters appended to the URL.", "additionalProperties": { "type": "string" } },
                    "body": { "type": "string", "description": "Request body, usually a JSON string." },
                    "body_type": { "type": "string", "enum": ["json", "text", "form", "none"], "description": "How to send the body. Defaults to json when the body parses as JSON, else text." },
                    "form": { "type": "object", "description": "Form fields when body_type is form.", "additionalProperties": { "type": "string" } },
                    "auth": { "type": "string", "description": "Authorization value: a bearer token, 'Bearer <token>', or 'Basic <base64>'." },
                    "save_as": {
                        "type": "object",
                        "description": "Also save the request into the client's collections.",
                        "properties": {
                            "collection": { "type": "string" },
                            "name": { "type": "string" }
                        }
                    }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "send_saved",
            "description": "Send a request saved in the API client's collections, by name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Saved request name." },
                    "collection": { "type": "string", "description": "Collection to look in; optional when the name is unique." }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "list_collections",
            "description": "List the API client's collections and their saved requests (name, method, URL), plus recent History.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "save_request",
            "description": "Save or update a request in the API client's collections so it shows up in the client pane and survives restarts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "name": { "type": "string" },
                    "url": { "type": "string" },
                    "method": { "type": "string" },
                    "headers": { "type": "object", "additionalProperties": { "type": "string" } },
                    "params": { "type": "object", "additionalProperties": { "type": "string" } },
                    "body": { "type": "string" },
                    "body_type": { "type": "string", "enum": ["json", "text", "form", "none"] },
                    "auth": { "type": "string" }
                },
                "required": ["collection", "name", "url"]
            }
        }),
        json!({
            "name": "history",
            "description": "Read the API client's request history, newest first.",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer", "description": "How many entries, default 20." } }
            }
        }),
        json!({
            "name": "set_env",
            "description": "Read or set the API client's environment variables used for {{name}} substitution.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "set": { "type": "object", "description": "Variables to set.", "additionalProperties": { "type": "string" } },
                    "remove": { "type": "array", "items": { "type": "string" }, "description": "Variable names to delete." }
                }
            }
        }),
    ]
}

fn call(name: &str, args: &Value) -> Result<String, String> {
    let path = store_path();
    let mut store = Store::load(&path);
    match name {
        "send_request" => {
            let request = build(args, Request::default())?;
            let reply = fire(&mut store, &path, &request);
            if let Some(save) = args.get("save_as").filter(|v| v.is_object()) {
                let collection = str_of(save, "collection").unwrap_or_else(|| "Agent".into());
                let request_name = str_of(save, "name").unwrap_or_else(|| "Request".into());
                save_into(&mut store, &path, &collection, &request_name, request)?;
            }
            Ok(reply)
        }
        "send_saved" => {
            let wanted = str_of(args, "name").ok_or("Give the name of a saved request")?;
            let collection = str_of(args, "collection");
            let request = store
                .collections
                .iter()
                .filter(|c| match &collection {
                    Some(name) => c.name.eq_ignore_ascii_case(name),
                    None => true,
                })
                .flat_map(|c| c.requests.iter())
                .find(|r| r.name.eq_ignore_ascii_case(&wanted))
                .cloned()
                .ok_or_else(|| format!("No saved request named {wanted}"))?;
            Ok(fire(&mut store, &path, &request))
        }
        "list_collections" => {
            let mut out = String::new();
            if store.collections.is_empty() {
                out.push_str("No collections yet.\n");
            }
            for collection in &store.collections {
                out.push_str(&format!("## {}\n", collection.name));
                for request in &collection.requests {
                    out.push_str(&format!(
                        "- {} {} — {}\n",
                        request.method.label(),
                        request.name,
                        request.url
                    ));
                }
            }
            if !store.history.is_empty() {
                out.push_str("\n## History (newest first)\n");
                for entry in store.history.iter().take(10) {
                    out.push_str(&format!(
                        "- {} {} → {}\n",
                        entry.method.label(),
                        entry.url,
                        entry.status
                    ));
                }
            }
            if !store.env.is_empty() {
                out.push_str("\n## Environment\n");
                for pair in store.env.iter().filter(|p| !p.key.trim().is_empty()) {
                    out.push_str(&format!("- {} = {}\n", pair.key, pair.value));
                }
            }
            Ok(out)
        }
        "save_request" => {
            let collection = str_of(args, "collection").ok_or("Give a collection name")?;
            let request_name = str_of(args, "name").ok_or("Give the request a name")?;
            let url = str_of(args, "url").ok_or("Give the request a URL")?;
            // Saving over an existing name replaces it in place.
            let existing = store
                .collections
                .iter()
                .filter(|c| c.name.eq_ignore_ascii_case(&collection))
                .flat_map(|c| c.requests.iter())
                .find(|r| r.name.eq_ignore_ascii_case(&request_name))
                .cloned()
                .unwrap_or_else(|| Request {
                    id: api::new_id(),
                    ..Request::default()
                });
            let mut request = build(args, existing)?;
            request.url = url;
            request.name = request_name.clone();
            save_into(&mut store, &path, &collection, &request_name, request)?;
            Ok(format!("Saved {request_name} to {collection}"))
        }
        "history" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(20);
            if store.history.is_empty() {
                return Ok("No requests yet.".into());
            }
            Ok(store
                .history
                .iter()
                .take(limit)
                .map(|entry| {
                    format!(
                        "{} {} → {} ({} ms)",
                        entry.method.label(),
                        entry.url,
                        entry.status,
                        entry.time_ms
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "set_env" => {
            let mut changed = false;
            if let Some(set) = args.get("set").and_then(Value::as_object) {
                for (key, value) in set {
                    let text = match value {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    match store
                        .env
                        .iter_mut()
                        .find(|pair| pair.key.trim() == key.trim())
                    {
                        Some(pair) => {
                            pair.value = text;
                            pair.on = true;
                        }
                        None => store.env.push(Kv {
                            on: true,
                            key: key.clone(),
                            value: text,
                        }),
                    }
                }
                changed = true;
            }
            if let Some(remove) = args.get("remove").and_then(Value::as_array) {
                store
                    .env
                    .retain(|pair| !remove.iter().any(|k| k.as_str() == Some(pair.key.as_str())));
                changed = true;
            }
            if changed {
                store.save(&path)?;
            }
            if store.env.is_empty() {
                return Ok("The environment is empty.".into());
            }
            Ok(store
                .env
                .iter()
                .filter(|pair| !pair.key.trim().is_empty())
                .map(|pair| format!("{} = {}", pair.key, pair.value))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        other => Err(format!("Unknown tool {other}")),
    }
}

fn str_of(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn pairs(value: Option<&Value>) -> Vec<Kv> {
    match value {
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, value)| Kv {
                on: true,
                key: key.clone(),
                value: match value {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                },
            })
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let key = item.get("key")?.as_str()?.to_string();
                let value = match item.get("value") {
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                };
                Some(Kv {
                    on: item.get("on").and_then(Value::as_bool).unwrap_or(true),
                    key,
                    value,
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn method_of(text: Option<String>) -> Method {
    match text.unwrap_or_default().to_ascii_uppercase().as_str() {
        "POST" => Method::Post,
        "PUT" => Method::Put,
        "PATCH" => Method::Patch,
        "DELETE" => Method::Delete,
        "HEAD" => Method::Head,
        "OPTIONS" => Method::Options,
        _ => Method::Get,
    }
}

fn auth_of(args: &Value, request: &mut Request) {
    let Some(raw) = args.get("auth").and_then(Value::as_str).map(str::trim) else {
        return;
    };
    if raw.is_empty() {
        return;
    }
    if let Some(token) = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
    {
        request.auth = AuthKind::Bearer;
        request.auth_value = token.trim().to_string();
    } else if let Some(token) = raw
        .strip_prefix("Basic ")
        .or_else(|| raw.strip_prefix("basic "))
    {
        request.auth = AuthKind::Basic;
        request.auth_value = token.trim().to_string();
    } else {
        request.auth = AuthKind::Bearer;
        request.auth_value = raw.to_string();
    }
}

/// Fold tool arguments over a request: anything left out keeps what the
/// request already had, so `save_request` merges rather than blanks fields.
fn build(args: &Value, mut request: Request) -> Result<Request, String> {
    if let Some(method) = args.get("method") {
        if let Some(text) = method.as_str() {
            request.method = method_of(Some(text.to_string()));
        }
    }
    if let Some(url) = str_of(args, "url") {
        request.url = url;
    }
    if request.url.trim().is_empty() {
        return Err("Give the request a URL".into());
    }
    if let Some(headers) = args.get("headers") {
        let rows = pairs(Some(headers));
        if rows.is_empty() {
            request.headers = vec![Kv::new()];
        } else {
            request.headers = rows;
        }
    }
    if let Some(params) = args.get("params") {
        let rows = pairs(Some(params));
        if rows.is_empty() {
            request.params = vec![Kv::new()];
        } else {
            request.params = rows;
        }
    }
    if let Some(body) = args.get("body").and_then(Value::as_str) {
        request.body = body.to_string();
        request.body_kind = match args.get("body_type").and_then(Value::as_str) {
            Some("json") => BodyKind::Json,
            Some("text") => BodyKind::Text,
            Some("form") => BodyKind::Form,
            Some("none") => BodyKind::None,
            _ => {
                if serde_json::from_str::<Value>(body).is_ok() {
                    BodyKind::Json
                } else {
                    BodyKind::Text
                }
            }
        };
    } else if let Some(kind) = args.get("body_type").and_then(Value::as_str) {
        request.body_kind = match kind {
            "json" => BodyKind::Json,
            "text" => BodyKind::Text,
            "form" => BodyKind::Form,
            _ => BodyKind::None,
        };
    }
    if let Some(form) = args.get("form") {
        let rows = pairs(Some(form));
        request.form = if rows.is_empty() {
            vec![Kv::new()]
        } else {
            rows
        };
        request.body_kind = BodyKind::Form;
    }
    auth_of(args, &mut request);
    Ok(request)
}

/// Send, record the request in History and hand back the readable response.
fn fire(store: &mut Store, path: &std::path::Path, request: &Request) -> String {
    let response = api::send(request, &store.env);
    store.push_history(HistoryEntry {
        method: request.method,
        url: api::full_url(request, &store.env),
        status: response.status,
        time_ms: response.time_ms,
        request: request.clone(),
    });
    let _ = store.save(path);
    if let Some(err) = &response.error {
        return format!("{} {} failed: {err}", request.method.label(), request.url);
    }
    let mut out = format!(
        "HTTP {} {} · {} ms · {}\n",
        response.status,
        response.status_text,
        response.time_ms,
        api::size_label(response.size)
    );
    for (key, value) in &response.headers {
        out.push_str(&format!("{key}: {value}\n"));
    }
    out.push('\n');
    let body = if response.is_json() {
        api::pretty_body(&response.body)
    } else {
        response.body.clone()
    };
    if body.is_empty() {
        out.push_str("(empty body)");
    } else if body.chars().count() > BODY_LIMIT {
        let cut: String = body.chars().take(BODY_LIMIT).collect();
        out.push_str(&cut);
        out.push_str("\n… (body truncated)");
    } else {
        out.push_str(&body);
    }
    out
}

fn save_into(
    store: &mut Store,
    path: &std::path::Path,
    collection: &str,
    name: &str,
    mut request: Request,
) -> Result<(), String> {
    if request.id.is_empty() {
        request.id = api::new_id();
    }
    request.name = name.to_string();
    let index = match store
        .collections
        .iter()
        .position(|c| c.name.eq_ignore_ascii_case(collection))
    {
        Some(index) => index,
        None => {
            store.collections.push(api::Collection {
                name: collection.to_string(),
                requests: Vec::new(),
                folders: Vec::new(),
            });
            store.collections.len() - 1
        }
    };
    let slot = store.collections[index]
        .requests
        .iter()
        .position(|r| r.name.eq_ignore_ascii_case(name));
    match slot {
        Some(slot) => store.collections[index].requests[slot] = request,
        None => store.collections[index].requests.push(request),
    }
    store.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_covers_the_client() {
        let names: Vec<String> = tools()
            .iter()
            .filter_map(|t| t.get("name")?.as_str().map(str::to_string))
            .collect();
        for wanted in [
            "send_request",
            "send_saved",
            "list_collections",
            "save_request",
            "history",
            "set_env",
        ] {
            assert!(names.contains(&wanted.to_string()), "missing {wanted}");
        }
    }

    #[test]
    fn a_tool_call_builds_a_full_request() {
        let args = json!({
            "url": "{{host}}/echo",
            "method": "post",
            "headers": { "X-Trace": "abc" },
            "params": { "x": "1" },
            "body": "{\"hello\": \"world\"}",
            "auth": "Bearer tok123"
        });
        let request = build(&args, Request::default()).expect("built");
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.body_kind, BodyKind::Json);
        assert_eq!(request.auth, AuthKind::Bearer);
        assert_eq!(request.auth_value, "tok123");
        assert_eq!(request.headers[0].key, "X-Trace");
        assert_eq!(request.params[0].value, "1");
    }

    #[test]
    fn saving_through_the_tool_replaces_by_name() {
        let path = std::env::temp_dir().join(format!("oxicode-mcp-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = Store::default();
        let args = json!({ "url": "https://api.test/a", "method": "GET" });
        let first = build(&args, Request::default()).expect("built");
        save_into(&mut store, &path, "Agent", "Ping", first).expect("saved");
        let args = json!({ "url": "https://api.test/b", "method": "POST" });
        let second = build(&args, Request::default()).expect("built");
        save_into(&mut store, &path, "Agent", "Ping", second).expect("saved");
        let back = Store::load(&path);
        assert_eq!(back.collections.len(), 1);
        assert_eq!(back.collections[0].requests.len(), 1);
        assert_eq!(back.collections[0].requests[0].url, "https://api.test/b");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn initialize_answers_the_protocol() {
        let reply = handle(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }))
        .expect("a reply");
        let value: Value = serde_json::from_str(&reply).expect("json");
        assert_eq!(value["result"]["protocolVersion"], "2024-11-05");
        assert!(value["result"]["capabilities"]["tools"].is_object());
        // Notifications produce nothing.
        assert!(
            handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none()
        );
    }
}
