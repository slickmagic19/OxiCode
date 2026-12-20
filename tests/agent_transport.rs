//! End-to-end transport tests against a minimal in-process HTTP stand-in for
//! `kilo serve`. These exercise the same client code the app uses at runtime.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use oxicode::agent::events::SseParser;
use oxicode::agent::KiloClient;
use serde_json::{json, Value};

#[derive(Default)]
struct Captured {
    requests: Vec<(String, String, String)>,
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn handle(mut stream: TcpStream, captured: Arc<Mutex<Captured>>) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();

    let mut len = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some(v) = header.to_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; len];
    if len > 0 {
        let _ = reader.read_exact(&mut body);
    }
    let body = String::from_utf8_lossy(&body).to_string();
    captured
        .lock()
        .unwrap()
        .requests
        .push((method.clone(), path.clone(), body.clone()));

    match (method.as_str(), path.as_str()) {
        ("GET", "/global/health") => respond(&mut stream, 200, r#"{"version":"1.2.3"}"#),
        ("GET", "/agent") => respond(
            &mut stream,
            200,
            r#"[{"name":"build","description":"builder","mode":"primary"},{"name":"helper","mode":"subagent"}]"#,
        ),
        ("GET", "/config/providers") => respond(
            &mut stream,
            200,
            r#"{"providers":[{"id":"kilo","name":"Kilo","models":{"kilo-auto/free":{"id":"kilo-auto/free","name":"Kilo Auto (Free)"}}}]}"#,
        ),
        ("GET", "/session") => respond(
            &mut stream,
            200,
            r#"[{"id":"ses_1","title":"First","time":{"updated":10}},{"id":"ses_2","title":"Second","time":{"updated":20}}]"#,
        ),
        ("POST", "/session") => respond(&mut stream, 200, r#"{"id":"ses_new","title":"New"}"#),
        ("GET", "/session/ses_1/message") => respond(
            &mut stream,
            200,
            r#"[{"info":{"role":"user"},"parts":[{"type":"text","text":"hi"}]},
                {"info":{"role":"assistant","error":null},"parts":[{"type":"text","text":"hello"},{"type":"tool","tool":"bash","state":{"status":"completed","input":{"command":"ls"}}}]}]"#,
        ),
        ("GET", "/session/ses_1/todo") => respond(
            &mut stream,
            200,
            r#"[{"id":"t1","content":"do it","status":"completed"},{"id":"t2","content":"later","status":"pending"}]"#,
        ),
        ("GET", "/session/status") => respond(&mut stream, 200, r#"{"ses_1":{"type":"busy"}}"#),
        ("POST", "/session/ses_1/prompt_async") => respond(&mut stream, 204, ""),
        ("POST", "/session/ses_1/permissions/per_1") => respond(&mut stream, 204, ""),
        ("GET", "/event") => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
            );
            let _ = stream.write_all(
                b"data: {\"type\":\"session.idle\",\"properties\":{\"sessionID\":\"ses_1\"}}\n\n",
            );
            let _ = stream.write_all(b"data: {\"type\":\"permission.asked\",\"properties\":{\"id\":\"per_1\",\"sessionID\":\"ses_1\",\"permission\":\"bash\",\"patterns\":[\"rm -rf x\"]}}\n\n");
        }
        _ => respond(&mut stream, 404, r#"{"error":"not found"}"#),
    }
}

fn spawn() -> (String, Arc<Mutex<Captured>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(Captured::default()));
    let cap = captured.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let cap = cap.clone();
            thread::spawn(move || handle(stream, cap));
        }
    });
    (format!("http://127.0.0.1:{port}"), captured)
}

#[test]
fn health_sessions_and_catalog() {
    let (base, _cap) = spawn();
    let client = KiloClient::new(base, None);

    assert_eq!(client.health().unwrap(), "1.2.3");

    let sessions = client.sessions().unwrap();
    assert_eq!(sessions.len(), 2);
    // Newest update first.
    assert_eq!(sessions[0].id, "ses_2");
    assert_eq!(sessions[1].title, "First");

    let agents = client.agents().unwrap();
    assert_eq!(agents.len(), 1, "subagents are filtered out");
    assert_eq!(agents[0].name, "build");

    let models = client.models().unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].label, "Kilo Auto (Free)");
    assert_eq!(models[0].provider_id, "kilo");
}

#[test]
fn prompt_payload_roundtrip() {
    let (base, cap) = spawn();
    let client = KiloClient::new(base, None);
    let payload = json!({
        "messageID": "msg_1",
        "model": {"providerID": "kilo", "modelID": "kilo-auto/free"},
        "agent": "build",
        "parts": [{"type": "text", "text": "hello world"}]
    });
    client.prompt_async("ses_1", &payload).unwrap();

    let requests = &cap.lock().unwrap().requests;
    let sent = requests
        .iter()
        .find(|(m, p, _)| m == "POST" && p == "/session/ses_1/prompt_async")
        .expect("prompt request captured");
    let body: Value = serde_json::from_str(&sent.2).unwrap();
    assert_eq!(body["messageID"], "msg_1");
    assert_eq!(body["parts"][0]["text"], "hello world");
    assert_eq!(body["model"]["modelID"], "kilo-auto/free");
}

#[test]
fn messages_todos_and_status_parse() {
    let (base, _cap) = spawn();
    let client = KiloClient::new(base, None);

    let messages = client.messages("ses_1").unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages[0].is_user());
    assert!(messages[1].is_assistant());
    assert_eq!(messages[1].plain_text(), "hello");
    let tool = messages[1].parts.iter().find(|p| p.kind == "tool").unwrap();
    assert_eq!(tool.tool.as_deref(), Some("bash"));
    assert_eq!(tool.state.as_ref().unwrap().status, "completed");

    let todos = client.todos("ses_1").unwrap();
    assert_eq!(todos.len(), 2);
    assert!(todos[0].done());

    let statuses = client.statuses().unwrap();
    assert_eq!(
        statuses.get("ses_1").copied(),
        Some(oxicode::agent::RunStatus::Busy)
    );
}

#[test]
fn event_stream_and_permission_mapping() {
    let (base, _cap) = spawn();
    let client = KiloClient::new(base, None);
    let mut body = client.open_events().unwrap();
    let mut text = String::new();
    body.as_reader().read_to_string(&mut text).unwrap();
    assert!(text.contains("session.idle"));

    let mut parser = SseParser::new();
    let frames = parser.push(&text);
    assert_eq!(frames.len(), 2);
    let idle = oxicode::agent::parse_event(&frames[0]).unwrap();
    assert_eq!(idle.kind, "session.idle");
    let asked = oxicode::agent::parse_event(&frames[1]).unwrap();
    let card = oxicode::agent::permission_from_props(&asked.props).unwrap();
    assert_eq!(card.permission_id, "per_1");
    assert_eq!(card.session_id, "ses_1");
    assert_eq!(card.kind, "bash");
    assert!(card.title.contains("rm -rf x"));
}

#[test]
fn permission_reply_and_error_status() {
    let (base, cap) = spawn();
    let client = KiloClient::new(base.clone(), None);
    client.reply_permission("ses_1", "per_1", "once").unwrap();
    let captured = cap.lock().unwrap();
    let reply = captured
        .requests
        .iter()
        .find(|(m, p, _)| m == "POST" && p.contains("/permissions/per_1"))
        .expect("reply captured");
    let body: Value = serde_json::from_str(&reply.2).unwrap();
    assert_eq!(body["response"], "once");

    let missing = KiloClient::new(base, None).messages("nope");
    assert!(missing.is_err());
}
