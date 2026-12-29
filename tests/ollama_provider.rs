//! Local model provider (Ollama): request/response shapes, routing, error
//! mapping, an end-to-end client against an in-process stub HTTP server, the
//! ghost-text completer, and the settings rows.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{pos2, vec2, Context, RawInput, Rect};
use oxicode::agent::ollama::{
    choice_for, route_for, ChatMessage, ChatRequest, ChatResponse, GenerateRequest,
    GenerateResponse, OllamaClient, Route, TagsResponse,
};
use oxicode::agent::types::AgentStatus;
use oxicode::config::{ModelChoice, Settings};
use oxicode::theme::{self, DARK};
use oxicode::ui::settings_view::{self, Page, Scope, View};

struct Stub {
    addr: String,
    requests: Arc<Mutex<Vec<(String, String, String)>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Stub {
    fn start(handler: impl Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let req_log = requests.clone();
        let stop_flag = stop.clone();
        let handler: Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync> =
            Arc::new(handler);
        std::thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => handle_connection(stream, &req_log, &handler),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            requests,
            stop,
        }
    }

    fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn requests(&self) -> Vec<(String, String, String)> {
        self.requests.lock().unwrap().clone()
    }
}

fn handle_connection(
    mut stream: TcpStream,
    log: &Arc<Mutex<Vec<(String, String, String)>>>,
    handler: &Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync>,
) {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end;
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => n,
            Err(_) => return,
        };
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut content_length = 0usize;
    for line in head.lines() {
        let lower = line.to_lowercase();
        if let Some(rest) = lower.strip_prefix("content-length:") {
            content_length = rest.trim().parse().unwrap_or(0);
        }
    }
    while raw.len() < header_end + content_length {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(_) => break,
        }
    }
    let body =
        String::from_utf8_lossy(&raw[header_end..raw.len().min(header_end + content_length)])
            .to_string();
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    log.lock()
        .unwrap()
        .push((method.clone(), path.clone(), body.clone()));
    let (status, response) = handler(&method, &path, &body);
    let reply = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
        response.len()
    );
    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.flush();
}

#[test]
fn serde_for_tags_chat_and_generate_shapes() {
    let tags: TagsResponse = serde_json::from_str(
        r#"{"models":[
            {"name":"qwen2.5-coder:7b","model":"qwen2.5-coder:7b","size":4683087332,"modified_at":"2026-01-01T00:00:00Z"},
            {"name":"llama3:latest"}
        ]}"#,
    )
    .unwrap();
    assert_eq!(tags.names(), vec!["llama3:latest", "qwen2.5-coder:7b"]);

    let chat = ChatRequest {
        model: "qwen2.5-coder:7b".into(),
        messages: vec![
            ChatMessage {
                role: "system".into(),
                content: "be brief".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            },
        ],
        stream: false,
        options: None,
    };
    let value = serde_json::to_value(&chat).unwrap();
    assert_eq!(value["model"], "qwen2.5-coder:7b");
    assert_eq!(value["stream"], false);
    assert_eq!(value["messages"][0]["role"], "system");
    assert_eq!(value["messages"][1]["content"], "hi");

    let reply: ChatResponse = serde_json::from_str(
        r#"{"model":"qwen2.5-coder:7b","message":{"role":"assistant","content":"hello"},"done":true,"eval_count":2}"#,
    )
    .unwrap();
    assert_eq!(reply.message.content, "hello");
    assert!(reply.done);

    let generate = GenerateRequest {
        model: "llama3:latest".into(),
        prompt: "complete this".into(),
        stream: false,
        options: None,
    };
    let value = serde_json::to_value(&generate).unwrap();
    assert_eq!(value["model"], "llama3:latest");
    assert_eq!(value["prompt"], "complete this");
    assert_eq!(value["stream"], false);

    let reply: GenerateResponse =
        serde_json::from_str(r#"{"model":"llama3:latest","response":"return 1;","done":true}"#)
            .unwrap();
    assert_eq!(reply.response, "return 1;");
}

#[test]
fn routing_decides_between_kilo_and_ollama() {
    assert_eq!(route_for(None), Route::Kilo);
    let kilo = ModelChoice {
        provider_id: "kilo".into(),
        model_id: "kilo-auto/free".into(),
    };
    assert_eq!(route_for(Some(&kilo)), Route::Kilo);
    let local = choice_for("qwen2.5-coder:7b");
    assert_eq!(route_for(Some(&local)), Route::Ollama);
    assert!(local.is_ollama());
    assert!(!kilo.is_ollama());
}

#[test]
fn client_exercises_tags_chat_and_generate_against_stub() {
    let stub = Stub::start(|method, path, body| match (method, path) {
        ("GET", "/api/tags") => (
            200,
            r#"{"models":[{"name":"qwen2.5-coder:7b"},{"name":"llama3:latest"}]}"#.into(),
        ),
        ("POST", "/api/chat") => {
            assert!(body.contains("\"stream\":false"));
            assert!(body.contains("\"role\":\"user\""));
            (
                200,
                r#"{"model":"qwen2.5-coder:7b","message":{"role":"assistant","content":"pong"},"done":true}"#.into(),
            )
        }
        ("POST", "/api/generate") => {
            assert!(body.contains("complete this"));
            (
                200,
                r#"{"model":"llama3:latest","response":" + 1;","done":true}"#.into(),
            )
        }
        _ => (404, r#"{"error":"unknown endpoint"}"#.into()),
    });
    let client = OllamaClient::new(stub.base());
    assert_eq!(
        client.tags().unwrap(),
        vec!["llama3:latest".to_string(), "qwen2.5-coder:7b".to_string()]
    );
    let reply = client
        .chat(
            "qwen2.5-coder:7b",
            &[ChatMessage {
                role: "user".into(),
                content: "ping".into(),
            }],
        )
        .unwrap();
    assert_eq!(reply, "pong");
    let generated = client.generate("llama3:latest", "complete this").unwrap();
    assert_eq!(generated, " + 1;");
    let requests = stub.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].0, "GET");
    assert_eq!(requests[0].1, "/api/tags");
    assert_eq!(requests[1].1, "/api/chat");
    assert_eq!(requests[2].1, "/api/generate");
}

#[test]
fn error_mapping_covers_missing_model_http_and_connection_refused() {
    let stub = Stub::start(|_method, path, _body| match path {
        "/api/chat" => (
            404,
            r#"{"error":"model 'ghost' not found, try pulling it first"}"#.into(),
        ),
        _ => (500, r#"{"error":"boom"}"#.into()),
    });
    let client = OllamaClient::new(stub.base());
    let err = client
        .chat(
            "ghost",
            &[ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
        )
        .unwrap_err();
    assert!(
        err.contains("not installed"),
        "missing model message: {err}"
    );
    assert!(
        err.contains("ollama pull ghost"),
        "actionable message: {err}"
    );
    let err = client.generate("llama3:latest", "hi").unwrap_err();
    assert!(err.contains("HTTP 500"), "http error: {err}");

    // Bind a port and drop the listener so nothing is listening there.
    let dead = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = dead.local_addr().unwrap().to_string();
    drop(dead);
    let unreachable = OllamaClient::new(format!("http://{addr}"));
    let err = unreachable.chat("m", &[]).unwrap_err();
    assert!(
        err.contains("Could not reach Ollama"),
        "connection refused message: {err}"
    );
}

#[test]
fn worker_routes_an_ollama_send_to_chat_and_emits_kilo_style_events() {
    let stub = Stub::start(|method, path, body| {
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/chat");
        assert!(body.contains("\"stream\":false"));
        (
            200,
            r#"{"model":"qwen2.5-coder:7b","message":{"role":"assistant","content":"pong from ollama"},"done":true}"#.into(),
        )
    });
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let (notice_tx, _notice_rx) = std::sync::mpsc::channel();
    let handle = oxicode::agent::spawn(ev_tx, notice_tx);
    handle.send(oxicode::agent::Cmd::ConfigureOllama {
        base_url: stub.base(),
    });
    handle.send(oxicode::agent::Cmd::Send {
        text: "ping".into(),
        model: Some(choice_for("qwen2.5-coder:7b")),
        agent: None,
        variant: None,
        images: Vec::new(),
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut saw_user = false;
    let mut saw_reply = false;
    let mut saw_idle = false;
    while std::time::Instant::now() < deadline && !(saw_reply && saw_idle) {
        let Ok(ev) = ev_rx.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        match ev {
            oxicode::agent::Ev::Messages {
                messages, status, ..
            } => {
                if messages
                    .iter()
                    .any(|m| m.is_user() && m.plain_text() == "ping")
                {
                    saw_user = true;
                }
                if messages
                    .iter()
                    .any(|m| m.is_assistant() && m.plain_text() == "pong from ollama")
                {
                    saw_reply = true;
                }
                if status == oxicode::agent::RunStatus::Idle && saw_reply {
                    saw_idle = true;
                }
            }
            oxicode::agent::Ev::Busy { status, .. }
                if status == oxicode::agent::RunStatus::Idle && saw_reply =>
            {
                saw_idle = true;
            }
            _ => {}
        }
    }
    let requests = stub.requests();
    assert!(saw_user, "the user prompt is stored in the local session");
    assert!(saw_reply, "the Ollama reply becomes an assistant message");
    assert!(saw_idle, "the run ends idle");
    assert!(
        requests.iter().any(|(_, path, _)| path == "/api/chat"),
        "the worker used POST /api/chat: {requests:?}"
    );
    handle.send(oxicode::agent::Cmd::Shutdown);
}

#[test]
fn settings_defaults_and_partial_json_for_ollama() {
    let defaults = Settings::default();
    assert_eq!(defaults.ollama_base_url, "http://127.0.0.1:11434");
    assert_eq!(defaults.ollama_model, "");
    let parsed: Settings = serde_json::from_str(r#"{"mono_size": 14}"#).unwrap();
    assert_eq!(parsed.ollama_base_url, "http://127.0.0.1:11434");
    assert_eq!(parsed.ollama_model, "");
}

#[test]
fn ollama_rows_render_in_settings_features() {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    let mut settings = Settings::default();
    settings.ollama_model = "qwen2.5-coder:7b".into();
    let base = Settings::default();
    let update = oxicode::update::Updater::new();
    let mut page = Page::EditorFonts;
    let mut scope = Scope::User;
    let size = vec2(1280.0, 1600.0);
    let mut found: Vec<String> = Vec::new();
    for frame in 0..3 {
        if frame > 0 {
            page = Page::Features;
            scope = Scope::User;
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = settings_view::show(
                ui,
                &mut settings,
                View {
                    status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                    has_workspace: false,
                    baseline: &base,
                    model_label: "qwen2.5-coder:7b",
                    usage: Default::default(),
                    profile: None,
                    update: &update,
                },
                &mut page,
                &mut scope,
                &DARK,
            );
        });
        out.textures_delta.clear();
        fn visit(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        visit(s, out);
                    }
                }
                _ => {}
            }
        }
        found.clear();
        for cs in &out.shapes {
            visit(&cs.shape, &mut found);
        }
    }
    for label in ["Ollama: Server", "Ollama: Model"] {
        assert!(
            found.iter().any(|t| t == label),
            "expected `{label}` row in Settings → Features, painted: {found:?}"
        );
    }
    assert!(found.iter().any(|t| t == "Detect"), "Detect button painted");
}
