//! A tiny in-memory stand-in for `kilo serve`, used to exercise OxiCode's
//! agent panel without a Kilo install:
//!
//! ```text
//! cargo run --example mock_kilo -- 8799
//! set OXICODE_KILO_URL=http://127.0.0.1:8799
//! cargo run
//! ```

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

#[derive(Default)]
struct Store {
    sessions: Vec<Value>,
    messages: HashMap<String, Vec<Value>>,
    todos: HashMap<String, Vec<Value>>,
    busy: HashMap<String, bool>,
    clients: Vec<Sender<String>>,
    permissions: Vec<Value>,
    next: u64,
}

type Shared = Arc<Mutex<Store>>;

fn main() {
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(8799);
    let store: Shared = Arc::new(Mutex::new(Store::default()));
    seed(&store);
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind mock port");
    println!("mock kilo listening on http://127.0.0.1:{port}");
    for stream in listener.incoming().flatten() {
        let store = store.clone();
        std::thread::spawn(move || handle(stream, store));
    }
}

fn seed(store: &Shared) {
    let mut s = store.lock().unwrap();
    s.sessions.push(json!({
        "id": "ses_demo",
        "title": "Polish the demo service",
        "time": {"created": now_ms() - 120_000, "updated": now_ms() - 60_000}
    }));
    s.messages.insert(
        "ses_demo".into(),
        vec![json!({
            "info": {"id": "msg_u1", "role": "user", "time": {"created": now_ms() - 60_000}},
            "parts": [{"type": "text", "text": "What does this project do?"}]
        })],
    );
    s.todos.insert("ses_demo".into(), vec![]);
    s.busy.insert("ses_demo".into(), false);
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn handle(mut stream: TcpStream, store: Shared) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();

    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            break;
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body);
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

    if path == "/event" && method == "GET" {
        event_stream(stream, store);
        return;
    }

    let (status, payload) = route(&method, &path, &body, &store);
    let text = payload.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
}

fn route(method: &str, path: &str, body: &Value, store: &Shared) -> (u16, Value) {
    match (method, path) {
        ("GET", "/global/health") => (200, json!({"version": "0.0.0-mock"})),
        ("GET", "/agent") => (
            200,
            json!([
                {"name": "build", "description": "Default coding agent", "mode": "primary"},
                {"name": "plan", "description": "Read-only planner", "mode": "primary"}
            ]),
        ),
        ("GET", "/config/providers") => (
            200,
            json!({
                "providers": [
                    {"id": "kilo", "name": "Kilo", "models": {
                        "kilo-auto/free": {"id": "kilo-auto/free", "name": "Kilo Auto (Free)"},
                        "kilo/kilo-pro": {"id": "kilo/kilo-pro", "name": "Kilo Pro"}
                    }},
                    {"id": "anthropic", "name": "Anthropic", "models": {
                        "claude-sonnet-4.5": {"id": "claude-sonnet-4.5", "name": "Claude Sonnet 4.5"}
                    }}
                ]
            }),
        ),
        ("GET", "/session") => {
            let s = store.lock().unwrap();
            (200, Value::Array(s.sessions.clone()))
        }
        ("POST", "/session") => {
            let mut s = store.lock().unwrap();
            s.next += 1;
            let id = format!("ses_{}", s.next);
            let title = body
                .get("title")
                .and_then(|t| t.as_str())
                .unwrap_or("New session");
            let session = json!({
                "id": id,
                "title": title,
                "time": {"created": now_ms(), "updated": now_ms()}
            });
            s.sessions.insert(0, session.clone());
            s.messages.insert(id.clone(), vec![]);
            s.busy.insert(id.clone(), false);
            (200, session)
        }
        ("GET", "/session/status") => {
            let s = store.lock().unwrap();
            let map: serde_json::Map<String, Value> = s
                .busy
                .iter()
                .map(|(k, v)| (k.clone(), json!({"type": if *v { "busy" } else { "idle" }})))
                .collect();
            (200, Value::Object(map))
        }
        _ => {
            if let Some(rest) = path.strip_prefix("/session/") {
                let mut segments = rest.split('/');
                let sid = segments.next().unwrap_or("").to_string();
                let tail: Vec<&str> = segments.collect();
                return match (method, tail.as_slice()) {
                    ("GET", ["message"]) => {
                        let s = store.lock().unwrap();
                        (
                            200,
                            Value::Array(s.messages.get(&sid).cloned().unwrap_or_default()),
                        )
                    }
                    ("GET", ["todo"]) => {
                        let s = store.lock().unwrap();
                        (
                            200,
                            Value::Array(s.todos.get(&sid).cloned().unwrap_or_default()),
                        )
                    }
                    ("POST", ["prompt_async"]) => {
                        start_run(store, &sid, body.clone());
                        (204, Value::Null)
                    }
                    ("POST", ["abort"]) => {
                        let mut s = store.lock().unwrap();
                        s.busy.insert(sid.clone(), false);
                        drop(s);
                        broadcast(
                            store,
                            json!({"type": "session.idle", "properties": {"sessionID": sid}}),
                        );
                        (204, Value::Null)
                    }
                    ("DELETE", []) => {
                        let mut s = store.lock().unwrap();
                        s.sessions.retain(|x| x["id"] != sid);
                        (200, json!(true))
                    }
                    ("POST", ["permissions", pid]) => {
                        let mut s = store.lock().unwrap();
                        let pid = pid.to_string();
                        s.permissions
                            .retain(|p| p["id"] != Value::String(pid.clone()));
                        drop(s);
                        broadcast(
                            store,
                            json!({"type": "permission.replied", "properties": {"sessionID": sid, "permissionID": pid}}),
                        );
                        (204, Value::Null)
                    }
                    _ => (404, json!({"error": "not found"})),
                };
            }
            (404, json!({"error": "not found"}))
        }
    }
}

fn start_run(store: &Shared, sid: &str, body: Value) {
    let text = body["parts"]
        .as_array()
        .and_then(|p| p.first())
        .and_then(|p| p["text"].as_str())
        .unwrap_or("")
        .to_string();
    {
        let mut s = store.lock().unwrap();
        s.busy.insert(sid.to_string(), true);
        if let Some(session) = s.sessions.iter_mut().find(|x| x["id"] == sid) {
            session["time"]["updated"] = json!(now_ms());
        }
        let user = json!({
            "info": {"id": format!("msg_{}", now_ms()), "role": "user", "time": {"created": now_ms()}},
            "parts": [{"type": "text", "text": text}]
        });
        let assistant = json!({
            "info": {"id": format!("msg_a{}", now_ms()), "role": "assistant", "time": {"created": now_ms()}},
            "parts": []
        });
        let entry = s.messages.entry(sid.to_string()).or_default();
        entry.push(user);
        entry.push(assistant);
        s.todos.insert(
            sid.to_string(),
            vec![
                json!({"id": "t1", "content": "Inspect project structure", "status": "in_progress", "priority": "high"}),
                json!({"id": "t2", "content": "Summarize what the service does", "status": "pending", "priority": "medium"}),
                json!({"id": "t3", "content": "Suggest one improvement", "status": "pending", "priority": "low"}),
            ],
        );
    }
    broadcast(
        store,
        json!({"type": "message.updated", "properties": {"sessionID": sid, "info": {"id": "u", "role": "user"}}}),
    );

    let store2 = store.clone();
    let sid2 = sid.to_string();
    std::thread::spawn(move || {
        let steps: Vec<(u64, &str, Value)> = vec![
            (
                250,
                "part",
                json!({"type": "reasoning", "text": "The user wants a tour of the workspace. Let me look at the files first."}),
            ),
            (
                550,
                "part",
                json!({"type": "tool", "tool": "read", "callID": "call_1",
                    "state": {"status": "running", "input": {"filePath": "README.md"}}}),
            ),
            (
                1000,
                "part",
                json!({"type": "tool", "tool": "read", "callID": "call_1",
                    "state": {"status": "completed", "input": {"filePath": "README.md"},
                              "output": "# Demo Workspace\n\nA small project used to showcase OxiCode.\n",
                              "title": "Read README.md"}}),
            ),
            (
                1150,
                "part",
                json!({"type": "tool", "tool": "read", "callID": "call_2",
                    "state": {"status": "completed", "input": {"filePath": "src/main.rs"},
                              "output": "fn main() {
    let config = Config::default();
}
",
                              "title": "Read src/main.rs"}}),
            ),
            (
                1300,
                "part",
                json!({"type": "text", "text": "**Demo Workspace** is a miniature service used to showcase OxiCode. It contains:\n\n- `src/main.rs` — a Rust word counter with a `Config` struct\n- `src/server.ts` — a tiny Node HTTP router\n- `docs/notes.md` — project notes\n\nHere is the entry point:\n\n```rust\nfn main() {\n    let config = Config::default();\n    println!(\"starting {} on port {}\", config.name, config.port);\n}\n```\n\nThe Rust side compiles with `cargo run`; the TypeScript router is standalone. One improvement: add a `GET /count` route that reuses `count_words`.

| File | Role |
| --- | --- |
| `src/main.rs` | Rust word counter |
| `src/server.ts` | Node HTTP router |
| `docs/notes.md` | Project notes |"}),
            ),
        ];
        for (delay, kind, part) in steps {
            std::thread::sleep(Duration::from_millis(delay));
            let mut s = store2.lock().unwrap();
            let msg_id = {
                let entry = s.messages.entry(sid2.clone()).or_default();
                let Some(last) = entry.last_mut() else {
                    continue;
                };
                let id = last["info"]["id"].as_str().unwrap_or("msg").to_string();
                let parts = last["parts"].as_array_mut().unwrap();
                let mut updated = part.clone();
                updated["id"] = json!(format!("prt_{}", parts.len() + 1));
                updated["messageID"] = json!(id);
                parts.push(updated.clone());
                id
            };
            s.busy.insert(sid2.clone(), true);
            if let Some(todos) = s.todos.get_mut(&sid2) {
                if todos.len() > 1 {
                    todos[0]["status"] = json!("completed");
                    todos[1]["status"] = json!("in_progress");
                }
            }
            drop(s);
            broadcast(
                &store2,
                json!({"type": "message.part.updated", "properties": {
                    "sessionID": sid2, "part": part, "messageID": msg_id
                }}),
            );
            let _ = kind;
        }
        std::thread::sleep(Duration::from_millis(500));
        {
            let mut s = store2.lock().unwrap();
            s.busy.insert(sid2.clone(), false);
            if let Some(todos) = s.todos.get_mut(&sid2) {
                for t in todos.iter_mut() {
                    t["status"] = json!("completed");
                }
            }
        }
        broadcast(
            &store2,
            json!({"type": "session.idle", "properties": {"sessionID": sid2}}),
        );
    });
}

fn broadcast(store: &Shared, event: Value) {
    let frame = format!("data: {event}\n\n");
    let mut s = store.lock().unwrap();
    s.clients.retain(|tx| tx.send(frame.clone()).is_ok());
}

fn event_stream(mut stream: TcpStream, store: Shared) {
    if write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: keep-alive\r\n\r\n"
    )
    .is_err()
    {
        return;
    }
    let (tx, rx) = channel::<String>();
    store.lock().unwrap().clients.push(tx);
    let _ = stream.write_all(b": connected\n\n");
    loop {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(frame) => {
                if stream.write_all(frame.as_bytes()).is_err() {
                    break;
                }
            }
            Err(_) => {
                if stream.write_all(b": ping\n\n").is_err() {
                    break;
                }
            }
        }
    }
}
