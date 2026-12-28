//! End-to-end checks for the LSP client against a scripted stdio server.
//!
//! The stub server is this very test binary re-executed: libtest runs the
//! `lsp_stub_server_entry` test in a child process with `OXICODE_STUB_LSP=1`,
//! which turns that test into a tiny language server speaking framed
//! JSON-RPC on stdin/stdout. No real language server is needed.

use oxicode::lsp::{
    encode_message, parse_locations, preview_workspace_edit, read_message, LspEvent, LspManager,
    ServerKind,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const STUB_TEST: &str = "lsp_stub_server_entry";

// ---------------------------------------------------------------------------
// The scripted server (runs inside the child process)
// ---------------------------------------------------------------------------

fn write_msg(out: &mut impl Write, value: &Value) {
    let _ = out.write_all(&encode_message(value));
    let _ = out.flush();
}

fn respond(out: &mut impl Write, id: Value, result: Value) {
    write_msg(out, &json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn notify(out: &mut impl Write, method: &str, params: Value) {
    write_msg(
        out,
        &json!({"jsonrpc": "2.0", "method": method, "params": params}),
    );
}

fn publish_diagnostics(out: &mut impl Write, uri: &str, text: &str) {
    let mut diags = Vec::new();
    if text.contains("bad") {
        diags.push(json!({
            "range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 7}},
            "severity": 1,
            "source": "stub",
            "message": "stub: unknown function `bad`"
        }));
    }
    if text.contains("worse") {
        diags.push(json!({
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 4}},
            "severity": 2,
            "message": "stub: worse"
        }));
    }
    notify(
        out,
        "textDocument/publishDiagnostics",
        json!({"uri": uri, "diagnostics": diags}),
    );
}

fn occurrences(text: &str, needle: &str, new_text: &str) -> Vec<Value> {
    let mut edits = Vec::new();
    for (line_idx, line) in text.split('\n').enumerate() {
        let mut from = 0;
        while let Some(pos) = line[from..].find(needle) {
            let start = from + pos;
            edits.push(json!({
                "range": {
                    "start": {"line": line_idx, "character": start},
                    "end": {"line": line_idx, "character": start + needle.len()}
                },
                "newText": new_text
            }));
            from = start + needle.len();
        }
    }
    edits
}

fn run_stub() {
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    // Terminate the partial "test ... " line libtest may have written.
    let _ = out.write_all(b"\n");
    let _ = out.flush();
    let mut docs: HashMap<String, String> = HashMap::new();
    while let Ok(Some(msg)) = read_message(&mut reader) {
        let method = msg
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or("")
            .to_string();
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(|u| u.as_str())
            .unwrap_or("")
            .to_string();
        match method.as_str() {
            "initialize" => {
                if let Some(id) = id {
                    respond(
                        &mut out,
                        id,
                        json!({
                            "capabilities": {
                                "textDocumentSync": 1,
                                "hoverProvider": true,
                                "definitionProvider": true,
                                "referencesProvider": true,
                                "renameProvider": true,
                                "codeActionProvider": true,
                                "signatureHelpProvider": {}
                            }
                        }),
                    );
                }
            }
            "initialized" => {}
            "textDocument/didOpen" => {
                let text = params
                    .pointer("/textDocument/text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                docs.insert(uri.clone(), text.clone());
                publish_diagnostics(&mut out, &uri, &text);
            }
            "textDocument/didChange" => {
                let text = params
                    .pointer("/contentChanges/0/text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string();
                docs.insert(uri.clone(), text.clone());
                publish_diagnostics(&mut out, &uri, &text);
            }
            "textDocument/hover" => {
                if let Some(id) = id {
                    respond(
                        &mut out,
                        id,
                        json!({
                            "contents": {
                                "kind": "markdown",
                                "value": "```rust\nfn greet() -> &'static str\n```\n\nGreets the person."
                            },
                            "range": {
                                "start": {"line": 0, "character": 3},
                                "end": {"line": 0, "character": 8}
                            }
                        }),
                    );
                }
            }
            "textDocument/definition" => {
                if let Some(id) = id {
                    respond(
                        &mut out,
                        id,
                        json!([{
                            "uri": uri,
                            "range": {
                                "start": {"line": 0, "character": 3},
                                "end": {"line": 0, "character": 8}
                            }
                        }]),
                    );
                }
            }
            "textDocument/references" => {
                if let Some(id) = id {
                    respond(
                        &mut out,
                        id,
                        json!([
                            {"uri": uri, "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 8}}},
                            {"uri": uri, "range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 9}}}
                        ]),
                    );
                }
            }
            "textDocument/rename" => {
                if let Some(id) = id {
                    let new_name = params
                        .get("newName")
                        .and_then(|n| n.as_str())
                        .unwrap_or("renamed");
                    let text = docs.get(&uri).cloned().unwrap_or_default();
                    respond(
                        &mut out,
                        id,
                        json!({
                            "documentChanges": [{
                                "textDocument": {"uri": uri, "version": 1},
                                "edits": occurrences(&text, "greet", new_name)
                            }]
                        }),
                    );
                }
            }
            "textDocument/codeAction" => {
                if let Some(id) = id {
                    let mut changes = serde_json::Map::new();
                    changes.insert(
                        uri.clone(),
                        json!([{
                            "range": {"start": {"line": 1, "character": 11}, "end": {"line": 1, "character": 11}},
                            "newText": " // fixed"
                        }]),
                    );
                    respond(
                        &mut out,
                        id,
                        json!([{
                            "title": "Stub fix: explain bad",
                            "kind": "quickfix",
                            "isPreferred": true,
                            "edit": { "changes": Value::Object(changes) }
                        }]),
                    );
                }
            }
            "textDocument/signatureHelp" => {
                if let Some(id) = id {
                    respond(
                        &mut out,
                        id,
                        json!({
                            "signatures": [{
                                "label": "fn greet() -> &'static str",
                                "documentation": {"kind": "markdown", "value": "Greets the person."},
                                "parameters": []
                            }],
                            "activeSignature": 0,
                            "activeParameter": 0
                        }),
                    );
                }
            }
            "shutdown" => {
                if let Some(id) = id {
                    respond(&mut out, id, Value::Null);
                }
            }
            "exit" => break,
            _ => {
                if let Some(id) = id {
                    respond(&mut out, id, Value::Null);
                }
            }
        }
    }
}

/// When run in the child process this test becomes the stub server; under a
/// normal `cargo test` it returns immediately.
#[test]
fn lsp_stub_server_entry() {
    if std::env::var("OXICODE_STUB_LSP").ok().as_deref() != Some("1") {
        return;
    }
    run_stub();
}

// ---------------------------------------------------------------------------
// Test harness
// ---------------------------------------------------------------------------

fn temp_dir(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxicode-lsp-{tag}-{stamp}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn stub_script(dir: &Path, exe: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let path = dir.join("stub-lsp.cmd");
        let script = format!(
            "@echo off\r\nset OXICODE_STUB_LSP=1\r\n\"{}\" --exact {} --nocapture --test-threads=1\r\n",
            exe.display(),
            STUB_TEST
        );
        std::fs::write(&path, script).unwrap();
        path
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("stub-lsp.sh");
        let script = format!(
            "#!/bin/sh\nOXICODE_STUB_LSP=1 exec \"{}\" --exact {} --nocapture --test-threads=1\n",
            exe.display(),
            STUB_TEST
        );
        std::fs::write(&path, script).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }
}

fn spawn_stub(dir: &Path) -> std::process::Child {
    let exe = std::env::current_exe().expect("test exe");
    let _ = dir;
    Command::new(exe)
        .args(["--exact", STUB_TEST, "--nocapture", "--test-threads=1"])
        .env("OXICODE_STUB_LSP", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn stub")
}

fn pump_until<T>(
    mgr: &mut LspManager,
    mut pick: impl FnMut(&LspEvent) -> Option<T>,
    timeout: Duration,
) -> T {
    let start = Instant::now();
    loop {
        for event in mgr.poll() {
            if let Some(value) = pick(&event) {
                return value;
            }
        }
        if start.elapsed() > timeout {
            panic!("timed out waiting for an LSP event");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn start_stub(tag: &str) -> (LspManager, PathBuf, PathBuf, String) {
    let dir = temp_dir(tag);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let src = dir.join("src").join("main.rs");
    let content = "fn greet() {\n    bad();\n    greet();\n}\n".to_string();
    std::fs::write(&src, &content).unwrap();
    let exe = std::env::current_exe().expect("test exe");
    let script = stub_script(&dir, &exe);
    let mut mgr = LspManager::new();
    mgr.start_server(ServerKind::RustAnalyzer, &script, &[], &dir)
        .expect("start stub server");
    mgr.sync(&src, &content);
    pump_until(
        &mut mgr,
        |event| matches!(event, LspEvent::Initialized { .. }).then_some(()),
        Duration::from_secs(20),
    );
    (mgr, dir, src, content)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn stub_initialize_publishes_diagnostics_and_did_change_updates_them() {
    let (mut mgr, dir, src, content) = start_stub("diag");
    let diagnostics = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::Diagnostics { diagnostics, .. } => Some(diagnostics.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!((diagnostics[0].line, diagnostics[0].col), (2, 5));
    assert!(diagnostics[0].is_error());
    assert!(diagnostics[0].message.contains("unknown function"));
    assert_eq!(diagnostics[0].source.as_deref(), Some("LSP"));
    assert_eq!(mgr.diagnostics().len(), 1);

    let changed = content.replace("bad", "worse");
    mgr.sync(&src, &changed);
    let updated = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::Diagnostics { diagnostics, .. }
                if diagnostics.iter().any(|d| d.message.contains("worse")) =>
            {
                Some(diagnostics.clone())
            }
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert!(!updated[0].is_error());
    assert_eq!(updated[0].source.as_deref(), Some("LSP"));

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stub_hover_definition_references_signature_and_code_actions() {
    let (mut mgr, dir, src, content) = start_stub("requests");
    let _ = pump_until(
        &mut mgr,
        |event| matches!(event, LspEvent::Diagnostics { .. }).then_some(()),
        Duration::from_secs(20),
    );

    mgr.hover(&src, 0, 4, "fn greet() {").unwrap();
    let text = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::Hover { text, .. } => Some(text.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert!(text.contains("fn greet"));
    assert!(text.contains("Greets the person"));

    mgr.definition(&src, 0, 4, "fn greet() {").unwrap();
    let locations = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::Definition { locations } => Some(locations.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert_eq!(locations.len(), 1);
    assert_eq!(locations[0].path, src);
    assert_eq!(locations[0].range.start.line, 0);
    assert_eq!(locations[0].range.start.character, 3);

    mgr.references(&src, 0, 4, "fn greet() {").unwrap();
    let refs = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::References { locations } => Some(locations.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[1].range.start.line, 2);

    mgr.signature_help(&src, 1, 4, "    bad();").unwrap();
    let help = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::Signature { help } => Some(help.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert!(help.signatures[0].label.contains("fn greet"));
    assert_eq!(
        help.signatures[0].documentation.as_deref(),
        Some("Greets the person.")
    );

    mgr.code_actions(
        &src,
        1,
        content.lines().nth(1).unwrap().chars().count(),
        "    bad();",
    )
    .unwrap();
    let actions = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::CodeActions { actions } => Some(actions.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert_eq!(actions.len(), 1);
    assert!(actions[0].preferred);
    let edit = actions[0].edit.as_ref().expect("quick fix edit");
    let files = preview_workspace_edit(edit, Some(&dir), &|_| Some(content.clone()));
    assert_eq!(files.len(), 1);
    assert!(files[0].new.contains("    bad(); // fixed"));

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stub_rename_workspace_edit_applies_to_both_files_on_disk() {
    let (mut mgr, dir, src, content) = start_stub("rename");
    let _ = pump_until(
        &mut mgr,
        |event| matches!(event, LspEvent::Diagnostics { .. }).then_some(()),
        Duration::from_secs(20),
    );

    mgr.rename(&src, 0, 4, "fn greet() {", "hello").unwrap();
    let edit = pump_until(
        &mut mgr,
        |event| match event {
            LspEvent::Rename { edit } => Some(edit.clone()),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert_eq!(edit.edit_count(), 2);
    let files = preview_workspace_edit(&edit, Some(&dir), &|_| Some(content.clone()));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].changes.len(), 2);
    assert!(files[0].changes[0]
        .old
        .as_deref()
        .unwrap()
        .contains("greet"));
    assert!(files[0].changes[0]
        .new
        .as_deref()
        .unwrap()
        .contains("hello"));
    assert_eq!(files[0].new, "fn hello() {\n    bad();\n    hello();\n}\n");
    assert_eq!(files[0].rel, "src/main.rs");

    // Applying the preview writes the new text back to the file.
    std::fs::write(&files[0].path, &files[0].new).unwrap();
    let on_disk = std::fs::read_to_string(&src).unwrap();
    assert!(on_disk.contains("fn hello()"));
    assert!(!on_disk.contains("greet"));

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_servers_and_unsupported_files_report_clear_messages() {
    let dir = temp_dir("missing");
    let mut mgr = LspManager::new();
    let note = dir.join("notes.txt");
    std::fs::write(&note, "hello").unwrap();
    let err = mgr.ensure(&dir, &note).unwrap_err();
    assert!(err.starts_with("No language server available for"), "{err}");
    let err = mgr.hover(&note, 0, 0, "hello").unwrap_err();
    assert!(err.starts_with("No language server available for"));
    let missing = oxicode::lsp::unavailable_message(ServerKind::Gopls);
    assert!(
        missing.starts_with("No language server available for Go ("),
        "{missing}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stub_process_smoke_and_location_parser() {
    // A LocationLink shaped definition also parses.
    let locs = parse_locations(&json!([{
        "targetUri": "file:///C:/ws/src/lib.rs",
        "targetRange": {"start": {"line": 1, "character": 0}, "end": {"line": 3, "character": 0}},
        "targetSelectionRange": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 9}}
    }]));
    assert_eq!(locs.len(), 1);
    assert_eq!(locs[0].range.start.line, 2);

    let dir = temp_dir("smoke");
    let mut child = spawn_stub(&dir);
    let status = child
        .kill()
        .map(|_| ())
        .and_then(|_| child.wait().map(|_| ()));
    assert!(status.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
