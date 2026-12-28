//! End-to-end checks for the DAP client against a scripted adapter.
//!
//! The stub adapter is this very test binary re-executed: libtest runs the
//! `dap_stub_server_entry` test in a child process with `OXICODE_STUB_DAP=1`,
//! which turns that test into a tiny debug adapter speaking framed DAP on
//! stdin/stdout. No real debugger is needed.

use oxicode::dap::{
    encode_message, no_adapter_message, read_message, Adapter, DapEvent, DebugLanguage,
    DebugManager, DebugStatus, LaunchConfig,
};
use serde_json::{json, Value};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const STUB_TEST: &str = "dap_stub_server_entry";

// ---------------------------------------------------------------------------
// The scripted adapter (runs inside the child process)
// ---------------------------------------------------------------------------

fn log_line(path: &str, line: &str) {
    if path.is_empty() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

fn respond(out: &mut impl Write, seq: &mut i64, request_seq: i64, command: &str, body: Value) {
    let s = *seq;
    *seq += 1;
    let msg = json!({
        "seq": s,
        "type": "response",
        "request_seq": request_seq,
        "success": true,
        "command": command,
        "body": body,
    });
    let _ = out.write_all(&encode_message(&msg));
    let _ = out.flush();
}

fn event(out: &mut impl Write, seq: &mut i64, name: &str, body: Value) {
    let s = *seq;
    *seq += 1;
    let msg = json!({ "seq": s, "type": "event", "event": name, "body": body });
    let _ = out.write_all(&encode_message(&msg));
    let _ = out.flush();
}

fn run_stub() {
    if std::env::var("OXICODE_STUB_DAP_CRASH").ok().as_deref() == Some("1") {
        return;
    }
    let log_path = std::env::var("OXICODE_STUB_DAP_LOG").unwrap_or_default();
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    // Terminate the partial "test ... " line libtest may have written.
    let _ = out.write_all(b"\n");
    let _ = out.flush();
    let mut seq = 1i64;
    while let Ok(Some(msg)) = read_message(&mut reader) {
        let command = msg
            .get("command")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        let id = msg.get("seq").and_then(|s| s.as_i64()).unwrap_or(0);
        let args = msg.get("arguments").cloned().unwrap_or(Value::Null);
        log_line(&log_path, &command);
        match command.as_str() {
            "initialize" => {
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "initialize",
                    json!({
                        "supportsConfigurationDoneRequest": true,
                        "supportsFunctionBreakpoints": false,
                        "supportsConditionalBreakpoints": false,
                        "supportsEvaluateForHovers": true
                    }),
                );
                event(&mut out, &mut seq, "initialized", json!({}));
            }
            "launch" | "attach" => {
                let program = args
                    .get("program")
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string();
                log_line(&log_path, &format!("{command} program={program}"));
                respond(&mut out, &mut seq, id, &command, json!({}));
            }
            "setBreakpoints" => {
                let lines: Vec<Value> = args
                    .get("breakpoints")
                    .and_then(|b| b.as_array())
                    .map(|a| a.iter().filter_map(|b| b.get("line").cloned()).collect())
                    .unwrap_or_default();
                let joined = lines
                    .iter()
                    .filter_map(|l| l.as_u64())
                    .map(|l| l.to_string())
                    .collect::<Vec<_>>()
                    .join(",");
                log_line(&log_path, &format!("setBreakpoints lines={joined}"));
                let bps: Vec<Value> = lines
                    .iter()
                    .enumerate()
                    .map(|(idx, line)| {
                        json!({ "id": idx as i64 + 1, "verified": true, "line": line })
                    })
                    .collect();
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "setBreakpoints",
                    json!({ "breakpoints": bps }),
                );
            }
            "setExceptionBreakpoints" => {
                respond(&mut out, &mut seq, id, "setExceptionBreakpoints", json!({}));
            }
            "configurationDone" => {
                respond(&mut out, &mut seq, id, "configurationDone", json!({}));
                event(
                    &mut out,
                    &mut seq,
                    "output",
                    json!({ "category": "stdout", "output": "starting demo\n" }),
                );
                event(
                    &mut out,
                    &mut seq,
                    "stopped",
                    json!({ "reason": "breakpoint", "threadId": 1, "allThreadsStopped": true }),
                );
            }
            "threads" => {
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "threads",
                    json!({ "threads": [
                        { "id": 1, "name": "main" },
                        { "id": 2, "name": "worker" }
                    ] }),
                );
            }
            "stackTrace" => {
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "stackTrace",
                    json!({ "stackFrames": [
                        { "id": 10, "name": "main", "source": { "path": "C:/demo/main.py" }, "line": 4, "column": 1 },
                        { "id": 11, "name": "helper", "source": { "path": "C:/demo/util.py" }, "line": 9, "column": 1 }
                    ], "totalFrames": 2 }),
                );
            }
            "scopes" => {
                let frame = args.get("frameId").and_then(|f| f.as_i64()).unwrap_or(10);
                let scopes = if frame == 11 {
                    json!([{ "name": "Locals", "variablesReference": 102, "expensive": false }])
                } else {
                    json!([
                        { "name": "Locals", "variablesReference": 100, "expensive": false },
                        { "name": "Globals", "variablesReference": 101, "expensive": true }
                    ])
                };
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "scopes",
                    json!({ "scopes": scopes }),
                );
            }
            "variables" => {
                let reference = args
                    .get("variablesReference")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let vars = match reference {
                    100 => json!([
                        { "name": "x", "value": "42", "type": "int", "variablesReference": 0 },
                        { "name": "items", "value": "Vec (3)", "type": "Vec", "variablesReference": 200 }
                    ]),
                    101 => json!([{ "name": "GLOBAL", "value": "1", "variablesReference": 0 }]),
                    200 => json!([{ "name": "[0]", "value": "\"a\"", "variablesReference": 0 }]),
                    102 => json!([{ "name": "arg", "value": "7", "variablesReference": 0 }]),
                    _ => json!([]),
                };
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "variables",
                    json!({ "variables": vars }),
                );
            }
            "evaluate" => {
                let expr = args
                    .get("expression")
                    .and_then(|e| e.as_str())
                    .unwrap_or("")
                    .to_string();
                let result = match expr.as_str() {
                    "x" => "42".to_string(),
                    "x + 1" => "43".to_string(),
                    other => format!("?{other}"),
                };
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "evaluate",
                    json!({ "result": result, "variablesReference": 0 }),
                );
            }
            "next" | "stepIn" | "stepOut" => {
                respond(&mut out, &mut seq, id, &command, json!({}));
                event(
                    &mut out,
                    &mut seq,
                    "continued",
                    json!({ "threadId": 1, "allThreadsContinued": true }),
                );
                event(
                    &mut out,
                    &mut seq,
                    "output",
                    json!({ "category": "stdout", "output": "step\n" }),
                );
                event(
                    &mut out,
                    &mut seq,
                    "stopped",
                    json!({ "reason": "step", "threadId": 1 }),
                );
            }
            "continue" => {
                respond(
                    &mut out,
                    &mut seq,
                    id,
                    "continue",
                    json!({ "allThreadsContinued": true }),
                );
                event(
                    &mut out,
                    &mut seq,
                    "continued",
                    json!({ "threadId": 1, "allThreadsContinued": true }),
                );
                event(
                    &mut out,
                    &mut seq,
                    "output",
                    json!({ "category": "stdout", "output": "done\n" }),
                );
                event(&mut out, &mut seq, "terminated", json!({}));
            }
            "pause" => {
                respond(&mut out, &mut seq, id, "pause", json!({}));
                event(
                    &mut out,
                    &mut seq,
                    "stopped",
                    json!({ "reason": "pause", "threadId": 1 }),
                );
            }
            "disconnect" => {
                respond(&mut out, &mut seq, id, "disconnect", json!({}));
                break;
            }
            _ => {
                respond(&mut out, &mut seq, id, &command, Value::Null);
            }
        }
    }
}

/// When run in the child process this test becomes the stub adapter; under a
/// normal `cargo test` it returns immediately.
#[test]
fn dap_stub_server_entry() {
    if std::env::var("OXICODE_STUB_DAP").ok().as_deref() != Some("1") {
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
    let dir = std::env::temp_dir().join(format!("oxicode-dap-{tag}-{stamp}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn stub_script(dir: &Path, exe: &Path, log: &Path, crash: bool) -> PathBuf {
    #[cfg(windows)]
    {
        let crash_line = if crash {
            "set OXICODE_STUB_DAP_CRASH=1\r\n"
        } else {
            ""
        };
        let path = dir.join(if crash {
            "stub-dap-crash.cmd"
        } else {
            "stub-dap.cmd"
        });
        let script = format!(
            "@echo off\r\nset OXICODE_STUB_DAP=1\r\nset OXICODE_STUB_DAP_LOG={}\r\n{crash_line}\"{}\" --exact {} --nocapture --test-threads=1\r\n",
            log.display(),
            exe.display(),
            STUB_TEST
        );
        std::fs::write(&path, script).unwrap();
        path
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let crash_line = if crash {
            "OXICODE_STUB_DAP_CRASH=1 "
        } else {
            ""
        };
        let path = dir.join(if crash {
            "stub-dap-crash.sh"
        } else {
            "stub-dap.sh"
        });
        let script = format!(
            "#!/bin/sh\nOXICODE_STUB_DAP=1 OXICODE_STUB_DAP_LOG=\"{}\" {crash_line}exec \"{}\" --exact {} --nocapture --test-threads=1\n",
            log.display(),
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

fn stub_adapter(dir: &Path, log: &Path, crash: bool) -> Adapter {
    let exe = std::env::current_exe().expect("test exe");
    let script = stub_script(dir, &exe, log, crash);
    Adapter {
        program: script,
        args: Vec::new(),
        label: "stub-dap",
    }
}

fn sample_config(dir: &Path, program: &Path) -> LaunchConfig {
    LaunchConfig {
        name: "Stub".into(),
        kind: "debugpy".into(),
        request: "launch".into(),
        program: Some(program.to_string_lossy().to_string()),
        args: vec!["--flag".into()],
        cwd: Some(dir.to_string_lossy().to_string()),
        stop_on_entry: false,
    }
}

fn pump_until<T>(
    mgr: &mut DebugManager,
    mut pick: impl FnMut(&DapEvent) -> Option<T>,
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
            panic!(
                "timed out waiting for a DAP event (status {:?}, message {:?})",
                mgr.status(),
                mgr.message
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_until(
    mgr: &mut DebugManager,
    mut done: impl FnMut(&DebugManager) -> bool,
    timeout: Duration,
) {
    let start = Instant::now();
    loop {
        let _ = mgr.poll();
        if done(mgr) {
            return;
        }
        if start.elapsed() > timeout {
            panic!(
                "timed out waiting for debugger state (status {:?}, message {:?})",
                mgr.status(),
                mgr.message
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn log_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn wait_for_log(path: &Path, needle: &str, timeout: Duration) {
    let start = Instant::now();
    loop {
        if log_text(path)
            .lines()
            .any(|l| l == needle || l.starts_with(needle))
        {
            return;
        }
        if start.elapsed() > timeout {
            panic!(
                "timed out waiting for `{needle}` in the adapter log:\n{}",
                log_text(path)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn assert_order(log: &str, needles: &[&str]) {
    let lines: Vec<&str> = log.lines().collect();
    let mut from = 0usize;
    for needle in needles {
        let found = lines[from..]
            .iter()
            .position(|l| l == needle || l.starts_with(needle))
            .unwrap_or_else(|| {
                panic!("`{needle}` missing after line {from} of the adapter log:\n{log}")
            });
        from += found + 1;
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn stub_debug_session_breakpoints_stack_variables_watch_and_stepping() {
    let dir = temp_dir("flow");
    let src = dir.join("main.py");
    std::fs::write(
        &src,
        "x = 1\ndef helper():\n    return x\nprint(helper())\n",
    )
    .unwrap();
    let log = dir.join("commands.log");
    let adapter = stub_adapter(&dir, &log, false);

    let mut mgr = DebugManager::new();
    assert!(mgr.toggle_breakpoint(&src, 3));
    assert!(mgr.toggle_breakpoint(&src, 1));
    assert_eq!(mgr.breakpoints.enabled_lines(&src), vec![1, 3]);
    assert_eq!(mgr.status(), DebugStatus::Idle);

    let config = sample_config(&dir, &src);
    mgr.start(&dir, config, adapter)
        .expect("start stub adapter");
    assert_eq!(mgr.status(), DebugStatus::Starting);

    let (reason, location) = pump_until(
        &mut mgr,
        |event| match event {
            DapEvent::Stopped {
                reason, location, ..
            } => Some((reason.clone(), location.clone())),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert_eq!(reason, "breakpoint");
    assert_eq!(
        location,
        Some((PathBuf::from("C:/demo/main.py"), 3)),
        "top frame line 4 maps to 0-based line 3"
    );
    assert_eq!(mgr.status(), DebugStatus::Stopped);
    assert_eq!(mgr.threads.len(), 2);
    assert_eq!(mgr.threads[0].name, "main");
    assert_eq!(mgr.frames.len(), 2);
    assert_eq!(mgr.frames[0].name, "main");
    assert_eq!(mgr.selected_frame, Some(10));
    assert_eq!(mgr.selected_thread, Some(1));
    assert_eq!(mgr.execution, Some((PathBuf::from("C:/demo/main.py"), 3)));
    wait_until(&mut mgr, |m| m.scopes.len() == 2, Duration::from_secs(10));
    assert_eq!(mgr.scopes[0].name, "Locals");
    assert_eq!(mgr.scopes[0].variables_reference, 100);
    assert!(mgr.scopes[1].expensive);

    // The adapter's setBreakpoints reply verified both breakpoints.
    let bp = mgr
        .breakpoints
        .all()
        .iter()
        .find(|b| b.path == src && b.line == 3)
        .unwrap();
    assert_eq!(bp.verified, Some(true));
    assert_eq!(bp.id, Some(2));

    // Adapter output streamed into the console.
    assert!(
        mgr.console
            .iter()
            .any(|line| line.kind == oxicode::dap::ConsoleKind::Output
                && line.text == "starting demo")
    );

    // Variables are fetched lazily when a scope is expanded.
    assert!(mgr.variables.is_empty());
    mgr.request_variables(100);
    wait_until(
        &mut mgr,
        |m| m.variables.contains_key(&100),
        Duration::from_secs(10),
    );
    let locals = &mgr.variables[&100];
    assert_eq!(locals.len(), 2);
    assert_eq!(locals[0].name, "x");
    assert_eq!(locals[0].value, "42");
    assert_eq!(locals[1].variables_reference, 200);
    mgr.request_variables(200);
    wait_until(
        &mut mgr,
        |m| m.variables.contains_key(&200),
        Duration::from_secs(10),
    );
    assert_eq!(mgr.variables[&200][0].value, "\"a\"");

    // Watch expressions are evaluated on stop / when added.
    mgr.add_watch("x");
    wait_until(
        &mut mgr,
        |m| m.watch_results.first().is_some_and(|(_, v)| v == "42"),
        Duration::from_secs(10),
    );
    mgr.remove_watch(0);
    assert!(mgr.watch.is_empty());
    mgr.add_watch("x + 1");
    wait_until(
        &mut mgr,
        |m| m.watch_results.first().is_some_and(|(_, v)| v == "43"),
        Duration::from_secs(10),
    );

    // Debug Console evaluation.
    mgr.evaluate("x + 1");
    wait_until(
        &mut mgr,
        |m| {
            m.console.iter().any(|line| {
                line.kind == oxicode::dap::ConsoleKind::Output && line.text == "x + 1 = 43"
            })
        },
        Duration::from_secs(10),
    );
    assert!(mgr
        .console
        .iter()
        .any(|line| line.kind == oxicode::dap::ConsoleKind::Input && line.text == "> x + 1"));

    // Selecting another frame re-requests scopes for it.
    mgr.select_frame(11);
    wait_until(
        &mut mgr,
        |m| {
            m.scopes
                .first()
                .is_some_and(|s| s.variables_reference == 102)
        },
        Duration::from_secs(10),
    );

    // Step Over: continued, output, then stopped again.
    mgr.next().expect("step over");
    let mut saw_continued = false;
    let (reason, location) = pump_until(
        &mut mgr,
        |event| match event {
            DapEvent::Continued => {
                saw_continued = true;
                None
            }
            DapEvent::Stopped {
                reason, location, ..
            } => Some((reason.clone(), location.clone())),
            _ => None,
        },
        Duration::from_secs(20),
    );
    assert!(saw_continued, "step over sent a continued event");
    assert_eq!(reason, "step");
    assert_eq!(location, Some((PathBuf::from("C:/demo/main.py"), 3)));
    assert_eq!(mgr.status(), DebugStatus::Stopped);
    assert!(mgr
        .console
        .iter()
        .any(|line| line.kind == oxicode::dap::ConsoleKind::Output && line.text == "step"));

    // Pause is only allowed while running.
    assert!(mgr.pause().is_err());

    // Continue: runs to termination.
    mgr.continue_().expect("continue");
    pump_until(
        &mut mgr,
        |event| matches!(event, DapEvent::Terminated).then_some(()),
        Duration::from_secs(20),
    );
    wait_until(
        &mut mgr,
        |m| m.status() == DebugStatus::Terminated,
        Duration::from_secs(5),
    );
    assert!(mgr.frames.is_empty());
    assert!(mgr.execution.is_none());
    assert!(mgr
        .console
        .iter()
        .any(|line| line.kind == oxicode::dap::ConsoleKind::Output && line.text == "done"));

    // The stub log shows the full protocol sequence.
    let log_text = log_text(&log);
    assert_order(
        &log_text,
        &[
            "initialize",
            "launch",
            "setBreakpoints",
            "setExceptionBreakpoints",
            "configurationDone",
            "threads",
            "stackTrace",
            "scopes",
            "variables",
            "evaluate",
            "next",
            "continue",
        ],
    );
    assert!(
        log_text.contains(&format!("launch program={}", src.display())),
        "launch config reached the adapter:\n{log_text}"
    );
    assert!(
        log_text.contains("setBreakpoints lines=2,4"),
        "0-based breakpoints are sent as 1-based DAP lines:\n{log_text}"
    );
    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stub_stop_disconnects_cleanly() {
    let dir = temp_dir("disconnect");
    let src = dir.join("app.py");
    std::fs::write(&src, "print(1)\n").unwrap();
    let log = dir.join("commands.log");
    let adapter = stub_adapter(&dir, &log, false);
    let mut mgr = DebugManager::new();
    mgr.start(&dir, sample_config(&dir, &src), adapter)
        .expect("start stub adapter");
    pump_until(
        &mut mgr,
        |event| matches!(event, DapEvent::Stopped { .. }).then_some(()),
        Duration::from_secs(20),
    );
    mgr.stop();
    assert_eq!(mgr.status(), DebugStatus::Terminated);
    assert!(!mgr.is_live());
    // The disconnect request is written before the adapter is reaped.
    wait_for_log(&log, "disconnect", Duration::from_secs(5));
    // Polling a stopped session yields nothing and never panics.
    assert!(mgr.poll().is_empty());
    assert!(mgr.next().is_err());
    mgr.shutdown();
    assert_eq!(mgr.status(), DebugStatus::Idle);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stub_adapter_crash_reports_termination_without_panicking() {
    let dir = temp_dir("crash");
    let src = dir.join("crash.py");
    std::fs::write(&src, "raise SystemExit\n").unwrap();
    let log = dir.join("commands.log");
    let adapter = stub_adapter(&dir, &log, true);
    let mut mgr = DebugManager::new();
    mgr.start(&dir, sample_config(&dir, &src), adapter)
        .expect("spawn crashing stub");
    pump_until(
        &mut mgr,
        |event| matches!(event, DapEvent::Terminated).then_some(()),
        Duration::from_secs(20),
    );
    assert_eq!(mgr.status(), DebugStatus::Terminated);
    assert!(
        mgr.message.is_some(),
        "the crash leaves an explanatory message"
    );
    // Calling every control method on a dead session is safe.
    assert!(mgr.continue_().is_err());
    assert!(mgr.step_in().is_err());
    assert!(mgr.step_out().is_err());
    assert!(mgr.pause().is_err());
    mgr.stop();
    mgr.shutdown();
    let _ = mgr.poll();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_adapter_message_names_the_language_and_installs() {
    let msg = no_adapter_message(DebugLanguage::Python);
    assert_eq!(
        msg,
        "No debug adapter installed for Python (install lldb-dap / debugpy / dlv)"
    );
    assert!(
        no_adapter_message(DebugLanguage::Cpp).starts_with("No debug adapter installed for C++")
    );
}
