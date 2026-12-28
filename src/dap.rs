//! A lightweight Debug Adapter Protocol client over stdio.
//!
//! Messages are framed with `Content-Length` headers (the same framing the
//! language server client uses). Each debug adapter runs in its own process; a
//! reader thread turns its stdout into parsed JSON messages and the UI thread
//! polls them every frame, so the editor never blocks on the adapter.
//!
//! The client owns the whole session: it drives the initialize/launch/
//! configurationDone handshake, keeps breakpoints in sync, and turns `stopped`
//! events into a call stack, scopes and variables for the debug panel. When an
//! adapter is not installed the caller gets a clear message instead of a crash.

use egui::Color32;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub use crate::lsp::{encode_message, find_on_path, read_message};

// ---------------------------------------------------------------------------
// Protocol framing
// ---------------------------------------------------------------------------

/// A DAP request as it goes on the wire: `seq`, `type: "request"`, `command`
/// and `arguments`.
pub fn request_message(seq: i64, command: &str, arguments: Value) -> Value {
    json!({
        "seq": seq,
        "type": "request",
        "command": command,
        "arguments": arguments,
    })
}

/// A DAP response for a request that arrived from the adapter.
pub fn response_message(seq: i64, request_seq: i64, command: &str, body: Value) -> Value {
    json!({
        "seq": seq,
        "type": "response",
        "request_seq": request_seq,
        "success": true,
        "command": command,
        "body": body,
    })
}

/// A DAP event pushed by the adapter.
pub fn event_message(seq: i64, event: &str, body: Value) -> Value {
    json!({
        "seq": seq,
        "type": "event",
        "event": event,
        "body": body,
    })
}

/// A classified incoming message.
#[derive(Clone, Debug, PartialEq)]
pub enum DapMessage {
    Response {
        request_seq: i64,
        command: String,
        success: bool,
        body: Value,
        message: Option<String>,
    },
    Event {
        event: String,
        body: Value,
    },
    Request {
        seq: i64,
        command: String,
        arguments: Value,
    },
    Unknown,
}

pub fn classify(value: &Value) -> DapMessage {
    match value.get("type").and_then(|t| t.as_str()) {
        Some("response") => DapMessage::Response {
            request_seq: value
                .get("request_seq")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
            command: value
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            success: value
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            body: value.get("body").cloned().unwrap_or(Value::Null),
            message: value
                .get("message")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        },
        Some("event") => DapMessage::Event {
            event: value
                .get("event")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            body: value.get("body").cloned().unwrap_or(Value::Null),
        },
        Some("request") => DapMessage::Request {
            seq: value.get("seq").and_then(|v| v.as_i64()).unwrap_or(0),
            command: value
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            arguments: value.get("arguments").cloned().unwrap_or(Value::Null),
        },
        _ => DapMessage::Unknown,
    }
}

// ---------------------------------------------------------------------------
// Languages, adapters and launch configurations
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DebugLanguage {
    Rust,
    C,
    Cpp,
    Python,
    Go,
    JavaScript,
    TypeScript,
}

impl DebugLanguage {
    pub fn label(self) -> &'static str {
        match self {
            DebugLanguage::Rust => "Rust",
            DebugLanguage::C => "C",
            DebugLanguage::Cpp => "C++",
            DebugLanguage::Python => "Python",
            DebugLanguage::Go => "Go",
            DebugLanguage::JavaScript => "JavaScript",
            DebugLanguage::TypeScript => "TypeScript",
        }
    }

    /// The debug language for a source file extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())?;
        match ext.as_str() {
            "rs" => Some(DebugLanguage::Rust),
            "c" | "h" => Some(DebugLanguage::C),
            "cc" | "cpp" | "cxx" | "c++" | "hpp" | "hh" | "hxx" => Some(DebugLanguage::Cpp),
            "py" | "pyi" => Some(DebugLanguage::Python),
            "go" => Some(DebugLanguage::Go),
            "js" | "jsx" | "mjs" | "cjs" => Some(DebugLanguage::JavaScript),
            "ts" | "tsx" | "mts" | "cts" => Some(DebugLanguage::TypeScript),
            _ => None,
        }
    }

    /// The debug language named by a launch.json `type` field.
    pub fn from_type(kind: &str) -> Option<Self> {
        match kind.trim().to_ascii_lowercase().as_str() {
            "rust" => Some(DebugLanguage::Rust),
            "c" => Some(DebugLanguage::C),
            "cpp" | "cppdbg" | "gdb" | "codelldb" | "lldb" => Some(DebugLanguage::Cpp),
            "python" | "debugpy" => Some(DebugLanguage::Python),
            "go" | "dlv" | "delve" => Some(DebugLanguage::Go),
            "javascript" | "node" | "pwa-node" | "chrome" | "msedge" => {
                Some(DebugLanguage::JavaScript)
            }
            "typescript" | "pwa-chrome" => Some(DebugLanguage::TypeScript),
            _ => None,
        }
    }
}

/// A debug adapter executable and the arguments that make it speak DAP on
/// stdio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub label: &'static str,
}

/// Find a DAP adapter for `lang` on `PATH`. Returns `None` when nothing is
/// installed; callers show [`no_adapter_message`] in that case.
pub fn find_adapter(lang: DebugLanguage) -> Option<Adapter> {
    match lang {
        DebugLanguage::Rust | DebugLanguage::C | DebugLanguage::Cpp => {
            if let Some(program) = find_on_path("lldb-dap") {
                return Some(Adapter {
                    program,
                    args: Vec::new(),
                    label: "lldb-dap",
                });
            }
            if let Some(program) = find_on_path("codelldb") {
                return Some(Adapter {
                    program,
                    args: Vec::new(),
                    label: "codelldb",
                });
            }
            None
        }
        DebugLanguage::Python => {
            for name in ["debugpy.adapter", "debugpy-adapter"] {
                if let Some(program) = find_on_path(name) {
                    return Some(Adapter {
                        program,
                        args: Vec::new(),
                        label: "debugpy",
                    });
                }
            }
            for python in ["python", "python3", "py"] {
                if let Some(program) = find_on_path(python) {
                    return Some(Adapter {
                        program,
                        args: vec!["-m".into(), "debugpy.adapter".into()],
                        label: "debugpy",
                    });
                }
            }
            None
        }
        DebugLanguage::Go => find_on_path("dlv").map(|program| Adapter {
            program,
            args: vec!["dap".into()],
            label: "dlv",
        }),
        DebugLanguage::JavaScript | DebugLanguage::TypeScript => None,
    }
}

pub fn no_adapter_message(lang: DebugLanguage) -> String {
    format!(
        "No debug adapter installed for {} (install lldb-dap / debugpy / dlv)",
        lang.label()
    )
}

pub const CONFIGURE_PROMPT: &str = "Configure launch.json to choose a program to debug";

/// One entry of a `launch.json` file, or a built-in default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchConfig {
    pub name: String,
    /// The JSON `type` field: `lldb`, `debugpy`, `python`, `dlv`...
    pub kind: String,
    /// `launch` or `attach`.
    pub request: String,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub stop_on_entry: bool,
}

impl LaunchConfig {
    pub fn from_json(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        if !["name", "type", "request", "program"]
            .iter()
            .any(|key| obj.contains_key(*key))
        {
            return None;
        }
        let kind = obj
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        let name = obj
            .get("name")
            .and_then(|t| t.as_str())
            .unwrap_or("Launch")
            .to_string();
        let request = obj
            .get("request")
            .and_then(|t| t.as_str())
            .unwrap_or("launch")
            .to_string();
        let program = obj
            .get("program")
            .and_then(|t| t.as_str())
            .map(String::from);
        let args = obj
            .get("args")
            .and_then(|a| a.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let cwd = obj.get("cwd").and_then(|t| t.as_str()).map(String::from);
        let stop_on_entry = obj
            .get("stopOnEntry")
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        Some(LaunchConfig {
            name,
            kind,
            request,
            program,
            args,
            cwd,
            stop_on_entry,
        })
    }

    /// The language this configuration likely targets: its `type` first, then
    /// the program's extension, then the active file.
    pub fn language(&self, active_file: Option<&Path>) -> Option<DebugLanguage> {
        DebugLanguage::from_type(&self.kind)
            .or_else(|| {
                self.program
                    .as_deref()
                    .and_then(|p| DebugLanguage::from_path(Path::new(p)))
            })
            .or_else(|| active_file.and_then(DebugLanguage::from_path))
    }

    /// The `launch`/`attach` arguments sent to the adapter.
    pub fn to_dap_arguments(&self, root: &Path) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("name".into(), json!(self.name));
        obj.insert("type".into(), json!(self.kind));
        obj.insert("request".into(), json!(self.request));
        if let Some(program) = &self.program {
            obj.insert("program".into(), json!(program));
        }
        if !self.args.is_empty() {
            obj.insert("args".into(), json!(self.args));
        }
        let cwd = self
            .cwd
            .clone()
            .unwrap_or_else(|| root.to_string_lossy().to_string());
        obj.insert("cwd".into(), json!(cwd));
        if self.stop_on_entry {
            obj.insert("stopOnEntry".into(), json!(true));
        }
        Value::Object(obj)
    }
}

/// Parse `launch.json`: either `{"version": ..., "configurations": [...]}`, a
/// bare array of configurations, or one configuration object.
pub fn parse_launch_configs(text: &str) -> Vec<LaunchConfig> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    match &value {
        Value::Array(items) => items.iter().filter_map(LaunchConfig::from_json).collect(),
        Value::Object(obj) => {
            if let Some(configs) = obj.get("configurations").and_then(|c| c.as_array()) {
                configs.iter().filter_map(LaunchConfig::from_json).collect()
            } else {
                LaunchConfig::from_json(&value).into_iter().collect()
            }
        }
        _ => Vec::new(),
    }
}

/// Where a workspace's launch file lives: `.oxicode/launch.json` wins over a
/// root `launch.json`.
pub fn launch_json_path(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".oxicode").join("launch.json");
    if dot.is_file() {
        return Some(dot);
    }
    let plain = root.join("launch.json");
    if plain.is_file() {
        return Some(plain);
    }
    None
}

pub fn load_launch_configs(root: &Path) -> Vec<LaunchConfig> {
    launch_json_path(root)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| parse_launch_configs(&text))
        .unwrap_or_default()
}

/// Starter `.oxicode/launch.json` contents for the Configure launch.json
/// prompt.
pub fn starter_launch_json(lang: DebugLanguage, program: &str) -> String {
    let kind = match lang {
        DebugLanguage::Python => "debugpy",
        DebugLanguage::Go => "dlv",
        DebugLanguage::Rust | DebugLanguage::C | DebugLanguage::Cpp => "lldb",
        DebugLanguage::JavaScript | DebugLanguage::TypeScript => "node",
    };
    let program = if program.trim().is_empty() {
        "${file}"
    } else {
        program
    };
    let value = json!({
        "version": "0.2.0",
        "configurations": [{
            "name": format!("{}: Launch", lang.label()),
            "type": kind,
            "request": "launch",
            "program": program,
            "args": [],
            "cwd": "${workspaceFolder}"
        }]
    });
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

/// The package name from a Cargo.toml, for guessing a built Rust binary.
fn cargo_package_name(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if in_package {
            if let Some(rest) = trimmed.strip_prefix("name") {
                let rest = rest.trim_start().strip_prefix('=')?.trim();
                let name = rest.trim_matches('"').trim_matches('\'').to_string();
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

/// A sensible launch configuration for `lang` when the workspace has no
/// `launch.json`. Rust and C/C++ only work once a binary already exists; when
/// nothing can be guessed the caller shows [`CONFIGURE_PROMPT`].
pub fn default_launch_config(
    lang: DebugLanguage,
    active_file: Option<&Path>,
    root: &Path,
) -> Option<LaunchConfig> {
    let root_str = root.to_string_lossy().to_string();
    match lang {
        DebugLanguage::Python => {
            let file = active_file?;
            let name = file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "main.py".into());
            Some(LaunchConfig {
                name: format!("Python: {name}"),
                kind: "debugpy".into(),
                request: "launch".into(),
                program: Some(file.to_string_lossy().to_string()),
                args: Vec::new(),
                cwd: Some(root_str),
                stop_on_entry: false,
            })
        }
        DebugLanguage::Go => {
            let file = active_file?;
            let dir = file.parent().unwrap_or(root);
            Some(LaunchConfig {
                name: "Go: Debug package".into(),
                kind: "dlv".into(),
                request: "launch".into(),
                program: Some(dir.to_string_lossy().to_string()),
                args: Vec::new(),
                cwd: Some(root_str),
                stop_on_entry: false,
            })
        }
        DebugLanguage::Rust => {
            let name = cargo_package_name(root)?;
            let exe = root
                .join("target")
                .join("debug")
                .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            if !exe.is_file() {
                return None;
            }
            Some(LaunchConfig {
                name: format!("Rust: {name}"),
                kind: "lldb".into(),
                request: "launch".into(),
                program: Some(exe.to_string_lossy().to_string()),
                args: Vec::new(),
                cwd: Some(root_str),
                stop_on_entry: false,
            })
        }
        DebugLanguage::C | DebugLanguage::Cpp => {
            let file = active_file?;
            let stem = file.file_stem()?.to_string_lossy().to_string();
            let candidates = [
                root.join("build")
                    .join(format!("{stem}{}", std::env::consts::EXE_SUFFIX)),
                root.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX)),
            ];
            let exe = candidates.into_iter().find(|p| p.is_file())?;
            Some(LaunchConfig {
                name: format!("{}: {stem}", lang.label()),
                kind: "lldb".into(),
                request: "launch".into(),
                program: Some(exe.to_string_lossy().to_string()),
                args: Vec::new(),
                cwd: Some(root_str),
                stop_on_entry: false,
            })
        }
        DebugLanguage::JavaScript | DebugLanguage::TypeScript => None,
    }
}

// ---------------------------------------------------------------------------
// Breakpoints
// ---------------------------------------------------------------------------

/// One source breakpoint. `line` is 0-based, like the editor gutter; it is
/// converted to DAP's 1-based line when sent to the adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub path: PathBuf,
    pub line: u32,
    pub enabled: bool,
    pub verified: Option<bool>,
    pub message: Option<String>,
    pub id: Option<i64>,
}

/// Breakpoints for the whole session, keyed by (absolute path, line). The set
/// survives workspace switches and debug sessions for the life of the app.
#[derive(Clone, Debug, Default)]
pub struct BreakpointSet {
    entries: Vec<Breakpoint>,
}

impl BreakpointSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn all(&self) -> &[Breakpoint] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, path: &Path, line: u32) -> bool {
        self.entries
            .iter()
            .any(|b| b.path == path && b.line == line)
    }

    /// Toggle the breakpoint at `path:line` (0-based); returns true when it is
    /// now set.
    pub fn toggle(&mut self, path: &Path, line: u32) -> bool {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|b| b.path == path && b.line == line)
        {
            self.entries.remove(pos);
            false
        } else {
            self.entries.push(Breakpoint {
                path: path.to_path_buf(),
                line,
                enabled: true,
                verified: None,
                message: None,
                id: None,
            });
            self.entries
                .sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)));
            true
        }
    }

    pub fn remove(&mut self, path: &Path, line: u32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|b| !(b.path == path && b.line == line));
        before != self.entries.len()
    }

    pub fn set_enabled(&mut self, path: &Path, line: u32, enabled: bool) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|b| b.path == path && b.line == line)
        {
            entry.enabled = enabled;
            if !enabled {
                entry.verified = None;
            }
        }
    }

    /// All breakpoint lines for a file (0-based, sorted), enabled or not.
    pub fn lines_for(&self, path: &Path) -> Vec<u32> {
        self.entries
            .iter()
            .filter(|b| b.path == path)
            .map(|b| b.line)
            .collect()
    }

    /// Enabled breakpoint lines for a file, sorted.
    pub fn enabled_lines(&self, path: &Path) -> Vec<u32> {
        self.entries
            .iter()
            .filter(|b| b.path == path && b.enabled)
            .map(|b| b.line)
            .collect()
    }

    /// Distinct files that have any breakpoint, in stable order.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for entry in &self.entries {
            if seen.insert(entry.path.clone()) {
                out.push(entry.path.clone());
            }
        }
        out
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Fold a `setBreakpoints` response back into the entries of `path`:
    /// `lines` were the requested 0-based lines, `body` the adapter's reply.
    pub fn apply_verification(&mut self, path: &Path, lines: &[u32], body: &Value) {
        for entry in self.entries.iter_mut().filter(|b| b.path == path) {
            if !lines.contains(&entry.line) {
                entry.verified = None;
                entry.id = None;
            }
        }
        let results = body
            .get("breakpoints")
            .and_then(|b| b.as_array())
            .cloned()
            .unwrap_or_default();
        for (line, result) in lines.iter().zip(results.iter()) {
            if let Some(entry) = self
                .entries
                .iter_mut()
                .find(|b| b.path == path && b.line == *line)
            {
                entry.verified = result.get("verified").and_then(|v| v.as_bool());
                entry.message = result
                    .get("message")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                entry.id = result.get("id").and_then(|v| v.as_i64());
            }
        }
    }

    /// Update one breakpoint (matched by adapter id) from a `breakpoint` event.
    pub fn apply_event(&mut self, body: &Value) {
        let Some(bp) = body.get("breakpoint") else {
            return;
        };
        let Some(id) = bp.get("id").and_then(|v| v.as_i64()) else {
            return;
        };
        for entry in self.entries.iter_mut() {
            if entry.id == Some(id) {
                if let Some(verified) = bp.get("verified").and_then(|v| v.as_bool()) {
                    entry.verified = Some(verified);
                }
                if let Some(message) = bp.get("message").and_then(|v| v.as_str()) {
                    entry.message = Some(message.to_string());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Parsed protocol types
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugStatus {
    Idle,
    Starting,
    Running,
    Stopped,
    Terminated,
}

impl DebugStatus {
    pub fn label(self) -> &'static str {
        match self {
            DebugStatus::Idle => "not running",
            DebugStatus::Starting => "starting…",
            DebugStatus::Running => "running",
            DebugStatus::Stopped => "paused",
            DebugStatus::Terminated => "terminated",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    pub id: i64,
    pub name: String,
}

/// A call-stack frame. `line` is the 1-based DAP line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub line: u32,
    pub column: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub name: String,
    pub variables_reference: i64,
    pub expensive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: Option<String>,
    pub variables_reference: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleKind {
    Input,
    Output,
    Error,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    pub kind: ConsoleKind,
    pub text: String,
}

pub fn console_color(kind: ConsoleKind, theme: &crate::theme::Theme) -> Color32 {
    match kind {
        ConsoleKind::Input => theme.text,
        ConsoleKind::Output => theme.text_dim,
        ConsoleKind::Error => theme.red,
        ConsoleKind::Info => theme.text_faint,
    }
}

pub fn parse_threads(body: &Value) -> Vec<ThreadInfo> {
    body.get("threads")
        .and_then(|t| t.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(ThreadInfo {
                        id: item.get("id")?.as_i64()?,
                        name: item
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("Thread")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_stack_frames(body: &Value) -> Vec<StackFrame> {
    body.get("stackFrames")
        .and_then(|s| s.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let source = item.get("source");
                    let path = source
                        .and_then(|s| s.get("path"))
                        .and_then(|p| p.as_str())
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from);
                    Some(StackFrame {
                        id: item.get("id")?.as_i64()?,
                        name: item
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("?")
                            .to_string(),
                        path,
                        line: item.get("line").and_then(|l| l.as_u64()).unwrap_or(0) as u32,
                        column: item.get("column").and_then(|l| l.as_u64()).unwrap_or(1) as u32,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_scopes(body: &Value) -> Vec<Scope> {
    body.get("scopes")
        .and_then(|s| s.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(Scope {
                        name: item
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("Scope")
                            .to_string(),
                        variables_reference: item
                            .get("variablesReference")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0),
                        expensive: item
                            .get("expensive")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_variables(body: &Value) -> Vec<Variable> {
    body.get("variables")
        .and_then(|s| s.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(Variable {
                        name: item
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("?")
                            .to_string(),
                        value: item
                            .get("value")
                            .and_then(|n| n.as_str())
                            .unwrap_or("")
                            .to_string(),
                        kind: item.get("type").and_then(|n| n.as_str()).map(String::from),
                        variables_reference: item
                            .get("variablesReference")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `(result, variablesReference)` from an `evaluate` response.
pub fn parse_evaluate(body: &Value) -> (String, i64) {
    (
        body.get("result")
            .and_then(|r| r.as_str())
            .unwrap_or("")
            .to_string(),
        body.get("variablesReference")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
    )
}

/// Events the app acts on after polling the debug manager.
#[derive(Clone, Debug, PartialEq)]
pub enum DapEvent {
    Initialized,
    Launched,
    /// Execution stopped; `location` is the top frame's file and 0-based line.
    Stopped {
        reason: String,
        thread_id: Option<i64>,
        location: Option<(PathBuf, u32)>,
    },
    Continued,
    Terminated,
    Output {
        kind: ConsoleKind,
        text: String,
    },
    Error {
        message: String,
    },
}

// ---------------------------------------------------------------------------
// Stdio client
// ---------------------------------------------------------------------------

struct DapClient {
    child: Option<Child>,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    closed: Arc<AtomicBool>,
}

fn is_script(path: &Path) -> bool {
    matches!(
        path.extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .as_deref(),
        Some("cmd") | Some("bat")
    )
}

impl DapClient {
    fn spawn(program: &Path, args: &[String]) -> std::io::Result<Self> {
        let mut cmd = if cfg!(windows) && is_script(program) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(program);
            c
        } else {
            Command::new(program)
        };
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("no stdout pipe"))?;
        let (tx, rx) = channel();
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(message)) = read_message(&mut reader) {
                if tx.send(message).is_err() {
                    break;
                }
            }
            flag.store(true, Ordering::Release);
        });
        Ok(DapClient {
            child: Some(child),
            stdin,
            rx,
            closed,
        })
    }

    fn write_value(&mut self, message: &Value) {
        let bytes = encode_message(message);
        let _ = self
            .stdin
            .write_all(&bytes)
            .and_then(|_| self.stdin.flush());
    }

    fn try_recv(&self) -> Option<Value> {
        self.rx.try_recv().ok()
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Drop the connection without blocking the UI: the adapter has already
    /// been told to disconnect, and if it has not exited shortly it is killed.
    fn close_soon(mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let _ = child.stdin.take();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

// ---------------------------------------------------------------------------
// Session manager
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pending {
    Initialize,
    Launch,
    SetBreakpoints {
        path: PathBuf,
        lines: Vec<u32>,
    },
    SetExceptionBreakpoints,
    ConfigurationDone,
    Threads,
    StackTrace,
    Scopes,
    Variables {
        reference: i64,
    },
    Evaluate {
        expression: String,
        target: EvalTarget,
    },
    Continue,
    Next,
    StepIn,
    StepOut,
    Pause,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum EvalTarget {
    Console,
    Watch(usize),
}

/// The debug session: adapter process, protocol state and everything the
/// debug panel shows.
pub struct DebugManager {
    client: Option<DapClient>,
    root: Option<PathBuf>,
    config: Option<LaunchConfig>,
    engine: Option<String>,
    status: DebugStatus,
    seq: i64,
    pending: HashMap<i64, Pending>,
    connected: bool,
    initialized_received: bool,
    launch_ok: bool,
    config_sent: bool,
    stopped_thread: Option<i64>,
    open_output: Option<(ConsoleKind, usize)>,
    /// Breakpoints for every workspace seen this session.
    pub breakpoints: BreakpointSet,
    pub threads: Vec<ThreadInfo>,
    pub frames: Vec<StackFrame>,
    pub scopes: Vec<Scope>,
    pub variables: HashMap<i64, Vec<Variable>>,
    pub console: Vec<ConsoleLine>,
    /// Watch expressions the person added, and their latest values.
    pub watch: Vec<String>,
    pub watch_results: Vec<(String, String)>,
    pub selected_thread: Option<i64>,
    pub selected_frame: Option<i64>,
    pub stopped_reason: Option<String>,
    /// Where the debugger is stopped: file and 0-based line.
    pub execution: Option<(PathBuf, u32)>,
    /// A prompt or error shown at the top of the debug panel.
    pub message: Option<String>,
}

impl Default for DebugManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DebugManager {
    pub fn new() -> Self {
        Self {
            client: None,
            root: None,
            config: None,
            engine: None,
            status: DebugStatus::Idle,
            seq: 1,
            pending: HashMap::new(),
            connected: false,
            initialized_received: false,
            launch_ok: false,
            config_sent: false,
            stopped_thread: None,
            open_output: None,
            breakpoints: BreakpointSet::new(),
            threads: Vec::new(),
            frames: Vec::new(),
            scopes: Vec::new(),
            variables: HashMap::new(),
            console: Vec::new(),
            watch: Vec::new(),
            watch_results: Vec::new(),
            selected_thread: None,
            selected_frame: None,
            stopped_reason: None,
            execution: None,
            message: None,
        }
    }

    pub fn status(&self) -> DebugStatus {
        self.status
    }

    pub fn is_live(&self) -> bool {
        self.client.is_some()
            && matches!(
                self.status,
                DebugStatus::Starting | DebugStatus::Running | DebugStatus::Stopped
            )
    }

    pub fn is_stopped(&self) -> bool {
        self.status == DebugStatus::Stopped
    }

    pub fn engine(&self) -> Option<&str> {
        self.engine.as_deref()
    }

    pub fn config(&self) -> Option<&LaunchConfig> {
        self.config.as_ref()
    }

    pub fn set_message(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
    }

    /// Spawn `adapter`, send `initialize`, and begin a fresh session.
    pub fn start(
        &mut self,
        root: &Path,
        config: LaunchConfig,
        adapter: Adapter,
    ) -> Result<(), String> {
        self.stop();
        self.reset_session();
        self.root = Some(root.to_path_buf());
        self.config = Some(config.clone());
        self.engine = Some(adapter.label.to_string());
        self.status = DebugStatus::Starting;
        let mut client = DapClient::spawn(&adapter.program, &adapter.args)
            .map_err(|e| format!("Could not start debug adapter {}: {e}", adapter.label))?;
        let adapter_id = if config.kind.is_empty() {
            config
                .language(None)
                .map(|l| l.label().to_ascii_lowercase())
                .unwrap_or_else(|| "oxicode".into())
        } else {
            config.kind.clone()
        };
        let args = json!({
            "clientID": "oxicode",
            "clientName": "OxiCode",
            "adapterID": adapter_id,
            "locale": "en-US",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path",
            "supportsVariableType": true,
            "supportsVariablePaging": false,
            "supportsEvaluateForHovers": true,
            "supportsRunInTerminalRequest": false,
        });
        self.connected = false;
        self.initialized_received = false;
        self.launch_ok = false;
        self.config_sent = false;
        self.seq = 1;
        self.pending.clear();
        let seq = self.seq;
        self.seq += 1;
        client.write_value(&request_message(seq, "initialize", args));
        self.pending.insert(seq, Pending::Initialize);
        self.client = Some(client);
        Ok(())
    }

    fn reset_session(&mut self) {
        self.threads.clear();
        self.frames.clear();
        self.scopes.clear();
        self.variables.clear();
        self.console.clear();
        self.watch_results = self
            .watch
            .iter()
            .map(|w| (w.clone(), String::new()))
            .collect();
        self.selected_thread = None;
        self.selected_frame = None;
        self.stopped_thread = None;
        self.stopped_reason = None;
        self.execution = None;
        self.message = None;
        self.open_output = None;
    }

    fn request(&mut self, command: &str, arguments: Value, pending: Pending) -> Option<i64> {
        let client = self.client.as_mut()?;
        let seq = self.seq;
        self.seq += 1;
        client.write_value(&request_message(seq, command, arguments));
        self.pending.insert(seq, pending);
        Some(seq)
    }

    // -- breakpoints --------------------------------------------------------

    pub fn toggle_breakpoint(&mut self, path: &Path, line: u32) -> bool {
        let now_set = self.breakpoints.toggle(path, line);
        if self.connected {
            self.send_set_breakpoints(path);
        }
        now_set
    }

    pub fn set_breakpoint_enabled(&mut self, path: &Path, line: u32, enabled: bool) {
        self.breakpoints.set_enabled(path, line, enabled);
        if self.connected {
            self.send_set_breakpoints(path);
        }
    }

    pub fn remove_breakpoint(&mut self, path: &Path, line: u32) {
        self.breakpoints.remove(path, line);
        if self.connected {
            self.send_set_breakpoints(path);
        }
    }

    fn send_set_breakpoints(&mut self, path: &Path) {
        if !self.connected || self.client.is_none() {
            return;
        }
        let lines = self.breakpoints.enabled_lines(path);
        let dap_lines: Vec<u64> = lines.iter().map(|l| u64::from(*l) + 1).collect();
        let args = json!({
            "source": { "path": path.to_string_lossy() },
            "breakpoints": dap_lines.iter().map(|l| json!({ "line": l })).collect::<Vec<_>>(),
            "lines": dap_lines,
        });
        self.request(
            "setBreakpoints",
            args,
            Pending::SetBreakpoints {
                path: path.to_path_buf(),
                lines,
            },
        );
    }

    fn send_configuration(&mut self) {
        if self.config_sent || !self.connected {
            return;
        }
        self.config_sent = true;
        for path in self.breakpoints.files() {
            self.send_set_breakpoints(&path);
        }
        self.request(
            "setExceptionBreakpoints",
            json!({ "filters": ["uncaught"], "filterOptions": [] }),
            Pending::SetExceptionBreakpoints,
        );
        self.request("configurationDone", json!({}), Pending::ConfigurationDone);
    }

    // -- execution control --------------------------------------------------

    fn stopped_thread_id(&self) -> i64 {
        self.selected_thread
            .or(self.stopped_thread)
            .or_else(|| self.threads.first().map(|t| t.id))
            .unwrap_or(1)
    }

    pub fn continue_(&mut self) -> Result<(), String> {
        if !self.is_live() {
            return Err("Not debugging".into());
        }
        if self.status != DebugStatus::Stopped {
            return Err("The program is not paused".into());
        }
        let thread_id = self.stopped_thread_id();
        self.request(
            "continue",
            json!({ "threadId": thread_id }),
            Pending::Continue,
        )
        .map(|_| ())
        .ok_or_else(|| "Not debugging".into())
    }

    pub fn next(&mut self) -> Result<(), String> {
        self.step_request("next", Pending::Next)
    }

    pub fn step_in(&mut self) -> Result<(), String> {
        self.step_request("stepIn", Pending::StepIn)
    }

    pub fn step_out(&mut self) -> Result<(), String> {
        self.step_request("stepOut", Pending::StepOut)
    }

    fn step_request(&mut self, command: &str, pending: Pending) -> Result<(), String> {
        if !self.is_live() {
            return Err("Not debugging".into());
        }
        if self.status != DebugStatus::Stopped {
            return Err("The program is not paused".into());
        }
        let thread_id = self.stopped_thread_id();
        self.request(command, json!({ "threadId": thread_id }), pending)
            .map(|_| ())
            .ok_or_else(|| "Not debugging".into())
    }

    pub fn pause(&mut self) -> Result<(), String> {
        if !self.is_live() {
            return Err("Not debugging".into());
        }
        if self.status != DebugStatus::Running {
            return Err("The program is not running".into());
        }
        let thread_id = self.stopped_thread_id();
        self.request("pause", json!({ "threadId": thread_id }), Pending::Pause)
            .map(|_| ())
            .ok_or_else(|| "Not debugging".into())
    }

    /// Disconnect and end the session. Safe to call at any time.
    pub fn stop(&mut self) {
        if let Some(mut client) = self.client.take() {
            if self.connected
                && self.status != DebugStatus::Terminated
                && self.status != DebugStatus::Idle
            {
                let seq = self.seq;
                self.seq += 1;
                client.write_value(&request_message(
                    seq,
                    "disconnect",
                    json!({ "terminateDebuggee": true, "restart": false }),
                ));
            }
            client.close_soon();
        }
        self.pending.clear();
        self.connected = false;
        self.frames.clear();
        self.scopes.clear();
        self.variables.clear();
        self.selected_frame = None;
        self.execution = None;
        self.stopped_reason = None;
        self.stopped_thread = None;
        if matches!(
            self.status,
            DebugStatus::Starting | DebugStatus::Running | DebugStatus::Stopped
        ) {
            self.status = DebugStatus::Terminated;
        }
    }

    /// Stop the adapter and wipe the session state (workspace change, exit).
    /// Breakpoints and watch expressions stay in memory for the app session.
    pub fn shutdown(&mut self) {
        if self.client.is_some() {
            if self.connected {
                if let Some(client) = self.client.as_mut() {
                    let seq = self.seq;
                    self.seq += 1;
                    client.write_value(&request_message(
                        seq,
                        "disconnect",
                        json!({ "terminateDebuggee": true, "restart": false }),
                    ));
                }
            }
            if let Some(client) = self.client.take() {
                client.close_soon();
            }
        }
        self.pending.clear();
        self.reset_session();
        self.threads.clear();
        self.status = DebugStatus::Idle;
        self.config = None;
        self.engine = None;
        self.connected = false;
        self.initialized_received = false;
        self.launch_ok = false;
        self.config_sent = false;
    }

    // -- stack, scopes, variables, watches, console -------------------------

    pub fn select_frame(&mut self, frame_id: i64) {
        if !self.frames.iter().any(|f| f.id == frame_id) {
            return;
        }
        self.selected_frame = Some(frame_id);
        if self.status == DebugStatus::Stopped {
            self.scopes.clear();
            self.variables.clear();
            self.request("scopes", json!({ "frameId": frame_id }), Pending::Scopes);
        }
    }

    pub fn request_variables(&mut self, reference: i64) {
        if reference == 0 || !self.is_live() || self.variables.contains_key(&reference) {
            return;
        }
        self.request(
            "variables",
            json!({ "variablesReference": reference }),
            Pending::Variables { reference },
        );
    }

    pub fn evaluate(&mut self, expression: &str) {
        let expr = expression.trim();
        if expr.is_empty() {
            return;
        }
        if !self.is_live() {
            self.push_console(ConsoleKind::Info, "Not debugging");
            return;
        }
        self.push_console(ConsoleKind::Input, &format!("> {expr}"));
        let mut args = json!({ "expression": expr, "context": "repl" });
        if let Some(frame) = self.selected_frame {
            args["frameId"] = json!(frame);
        }
        self.request(
            "evaluate",
            args,
            Pending::Evaluate {
                expression: expr.to_string(),
                target: EvalTarget::Console,
            },
        );
    }

    pub fn add_watch(&mut self, expression: &str) {
        let expr = expression.trim();
        if expr.is_empty() || self.watch.iter().any(|w| w == expr) {
            return;
        }
        self.watch.push(expr.to_string());
        self.watch_results.push((expr.to_string(), String::new()));
        if self.status == DebugStatus::Stopped {
            let idx = self.watch.len() - 1;
            self.evaluate_watch(idx);
        }
    }

    pub fn remove_watch(&mut self, idx: usize) {
        if idx < self.watch.len() {
            self.watch.remove(idx);
            if idx < self.watch_results.len() {
                self.watch_results.remove(idx);
            }
        }
    }

    fn evaluate_watch(&mut self, idx: usize) {
        let Some(expr) = self.watch.get(idx).cloned() else {
            return;
        };
        let mut args = json!({ "expression": expr, "context": "watch" });
        if let Some(frame) = self.selected_frame {
            args["frameId"] = json!(frame);
        }
        self.request(
            "evaluate",
            args,
            Pending::Evaluate {
                expression: expr,
                target: EvalTarget::Watch(idx),
            },
        );
    }

    fn evaluate_watches(&mut self) {
        for idx in 0..self.watch.len() {
            if let Some(slot) = self.watch_results.get_mut(idx) {
                slot.1.clear();
            }
            self.evaluate_watch(idx);
        }
    }

    pub fn clear_console(&mut self) {
        self.console.clear();
        self.open_output = None;
    }

    fn push_console(&mut self, kind: ConsoleKind, text: &str) {
        self.console.push(ConsoleLine {
            kind,
            text: text.to_string(),
        });
    }

    /// Append adapter output, joining partial chunks into whole lines.
    fn push_output(&mut self, kind: ConsoleKind, text: &str) {
        let mut rest = text;
        while !rest.is_empty() {
            if let Some((open_kind, idx)) = self.open_output {
                if open_kind == kind {
                    if let Some(pos) = rest.find('\n') {
                        if let Some(line) = self.console.get_mut(idx) {
                            line.text.push_str(rest[..pos].trim_end_matches('\r'));
                        }
                        rest = &rest[pos + 1..];
                        self.open_output = None;
                    } else {
                        if let Some(line) = self.console.get_mut(idx) {
                            line.text.push_str(rest);
                        }
                        rest = "";
                    }
                    continue;
                }
                self.open_output = None;
            }
            match rest.find('\n') {
                Some(pos) => {
                    self.push_console(kind, rest[..pos].trim_end_matches('\r'));
                    rest = &rest[pos + 1..];
                }
                None => {
                    self.push_console(kind, rest);
                    self.open_output = Some((kind, self.console.len() - 1));
                    rest = "";
                }
            }
        }
    }

    fn clear_stack(&mut self) {
        self.frames.clear();
        self.scopes.clear();
        self.variables.clear();
        self.selected_frame = None;
        self.execution = None;
        self.stopped_reason = None;
    }

    fn resume(&mut self, events: &mut Vec<DapEvent>) {
        if matches!(self.status, DebugStatus::Stopped | DebugStatus::Running) {
            self.status = DebugStatus::Running;
            self.clear_stack();
            events.push(DapEvent::Continued);
        }
    }

    fn mark_running(&mut self) {
        if matches!(self.status, DebugStatus::Starting | DebugStatus::Running) {
            self.status = DebugStatus::Running;
        }
    }

    // -- polling ------------------------------------------------------------

    /// Drain adapter messages without blocking, updating state and returning
    /// the events the app reacts to.
    pub fn poll(&mut self) -> Vec<DapEvent> {
        let mut events = Vec::new();
        loop {
            let Some(client) = self.client.as_ref() else {
                break;
            };
            let Some(raw) = client.try_recv() else {
                break;
            };
            self.handle_message(raw, &mut events);
        }
        let closed = self
            .client
            .as_ref()
            .is_some_and(|client| client.is_closed());
        if closed && self.is_live() {
            self.client = None;
            self.status = DebugStatus::Terminated;
            self.clear_stack();
            self.pending.clear();
            if self.message.is_none() {
                self.message = Some("Debug adapter exited".into());
            }
            events.push(DapEvent::Terminated);
        }
        events
    }

    fn handle_message(&mut self, raw: Value, events: &mut Vec<DapEvent>) {
        match classify(&raw) {
            DapMessage::Response {
                request_seq,
                command,
                success,
                body,
                message,
            } => self.handle_response(request_seq, &command, success, body, message, events),
            DapMessage::Event { event, body } => self.handle_event(&event, body, events),
            DapMessage::Request {
                seq,
                command,
                arguments: _,
            } => {
                // Reverse requests (runInTerminal, startDebugging) are not
                // supported; answer so the adapter does not wait forever.
                if let Some(client) = self.client.as_mut() {
                    let seq_out = self.seq;
                    self.seq += 1;
                    client.write_value(&json!({
                        "seq": seq_out,
                        "type": "response",
                        "request_seq": seq,
                        "success": false,
                        "command": command,
                        "message": "OxiCode does not support this request",
                    }));
                }
            }
            DapMessage::Unknown => {}
        }
    }

    fn handle_response(
        &mut self,
        request_seq: i64,
        command: &str,
        success: bool,
        body: Value,
        message: Option<String>,
        events: &mut Vec<DapEvent>,
    ) {
        let pending = self.pending.remove(&request_seq);
        if !success {
            let text = message.unwrap_or_else(|| format!("{command} request failed"));
            match pending {
                Some(Pending::SetExceptionBreakpoints) => {}
                Some(Pending::Evaluate {
                    target: EvalTarget::Watch(idx),
                    ..
                }) => {
                    if let Some(slot) = self.watch_results.get_mut(idx) {
                        slot.1 = format!("<error: {text}>");
                    }
                }
                _ => {
                    self.message = Some(format!("Debugger {command}: {text}"));
                    events.push(DapEvent::Error {
                        message: format!("Debugger {command} failed: {text}"),
                    });
                }
            }
            return;
        }
        match pending {
            Some(Pending::Initialize) => {
                self.connected = true;
                let root = self.root.clone().unwrap_or_default();
                let args = self
                    .config
                    .as_ref()
                    .map(|c| c.to_dap_arguments(&root))
                    .unwrap_or(Value::Null);
                let command = self
                    .config
                    .as_ref()
                    .map(|c| c.request.clone())
                    .filter(|r| r == "attach")
                    .unwrap_or_else(|| "launch".into());
                self.request(&command, args, Pending::Launch);
                if self.initialized_received {
                    self.send_configuration();
                }
            }
            Some(Pending::Launch) => {
                self.launch_ok = true;
                if !self.config_sent {
                    self.send_configuration();
                }
                self.mark_running();
                events.push(DapEvent::Launched);
            }
            Some(Pending::SetBreakpoints { path, lines }) => {
                self.breakpoints.apply_verification(&path, &lines, &body);
            }
            Some(Pending::ConfigurationDone) => {
                self.mark_running();
            }
            Some(Pending::Threads) => {
                self.threads = parse_threads(&body);
                let pick = self
                    .stopped_thread
                    .filter(|id| self.threads.iter().any(|t| t.id == *id))
                    .or_else(|| self.threads.first().map(|t| t.id));
                self.selected_thread = pick;
                if let Some(thread_id) = pick {
                    self.request(
                        "stackTrace",
                        json!({ "threadId": thread_id, "startFrame": 0, "levels": 20 }),
                        Pending::StackTrace,
                    );
                } else {
                    let reason = self
                        .stopped_reason
                        .clone()
                        .unwrap_or_else(|| "pause".into());
                    events.push(DapEvent::Stopped {
                        reason,
                        thread_id: None,
                        location: None,
                    });
                }
            }
            Some(Pending::StackTrace) => {
                self.frames = parse_stack_frames(&body);
                if let Some(first) = self.frames.first().cloned() {
                    self.selected_frame = Some(first.id);
                    self.execution = first
                        .path
                        .clone()
                        .map(|p| (p, first.line.saturating_sub(1)));
                    let reason = self
                        .stopped_reason
                        .clone()
                        .unwrap_or_else(|| "pause".into());
                    let thread_id = self.selected_thread;
                    events.push(DapEvent::Stopped {
                        reason,
                        thread_id,
                        location: self.execution.clone(),
                    });
                    self.request("scopes", json!({ "frameId": first.id }), Pending::Scopes);
                    self.evaluate_watches();
                } else {
                    let reason = self
                        .stopped_reason
                        .clone()
                        .unwrap_or_else(|| "pause".into());
                    events.push(DapEvent::Stopped {
                        reason,
                        thread_id: self.selected_thread,
                        location: None,
                    });
                }
            }
            Some(Pending::Scopes) => {
                self.scopes = parse_scopes(&body);
                self.variables.clear();
            }
            Some(Pending::Variables { reference }) => {
                let vars = parse_variables(&body);
                self.variables.insert(reference, vars);
            }
            Some(Pending::Evaluate { expression, target }) => {
                let (result, _variables_reference) = parse_evaluate(&body);
                match target {
                    EvalTarget::Watch(idx) => {
                        if let Some(slot) = self.watch_results.get_mut(idx) {
                            slot.1 = result;
                        }
                    }
                    EvalTarget::Console => {
                        self.push_console(ConsoleKind::Output, &format!("{expression} = {result}"));
                    }
                }
            }
            Some(Pending::Continue)
            | Some(Pending::Next)
            | Some(Pending::StepIn)
            | Some(Pending::StepOut) => {
                self.resume(events);
            }
            Some(Pending::Pause) | Some(Pending::SetExceptionBreakpoints) | None => {}
        }
    }

    fn handle_event(&mut self, event: &str, body: Value, events: &mut Vec<DapEvent>) {
        match event {
            "initialized" => {
                self.initialized_received = true;
                self.send_configuration();
                events.push(DapEvent::Initialized);
            }
            "stopped" => {
                let reason = body
                    .get("reason")
                    .and_then(|r| r.as_str())
                    .unwrap_or("pause")
                    .to_string();
                self.stopped_reason = Some(reason);
                self.stopped_thread = body.get("threadId").and_then(|t| t.as_i64());
                self.status = DebugStatus::Stopped;
                self.request("threads", json!({}), Pending::Threads);
            }
            "continued" => {
                self.resume(events);
            }
            "output" => {
                let category = body
                    .get("category")
                    .and_then(|c| c.as_str())
                    .unwrap_or("console");
                let text = body
                    .get("output")
                    .and_then(|o| o.as_str())
                    .unwrap_or("")
                    .to_string();
                let kind = match category {
                    "stderr" => ConsoleKind::Error,
                    "stdout" => ConsoleKind::Output,
                    _ => ConsoleKind::Info,
                };
                self.push_output(kind, &text);
                events.push(DapEvent::Output { kind, text });
            }
            "terminated" | "exited" => {
                if self.status != DebugStatus::Terminated {
                    self.status = DebugStatus::Terminated;
                    self.clear_stack();
                    self.pending.clear();
                    if let Some(client) = self.client.take() {
                        client.close_soon();
                    }
                    events.push(DapEvent::Terminated);
                }
            }
            "breakpoint" => {
                self.breakpoints.apply_event(&body);
            }
            "thread" => {
                if let Some(t) = body.get("thread") {
                    if let Some(id) = t.get("id").and_then(|v| v.as_i64()) {
                        let name = t
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("Thread")
                            .to_string();
                        if let Some(existing) = self.threads.iter_mut().find(|th| th.id == id) {
                            existing.name = name;
                        } else {
                            self.threads.push(ThreadInfo { id, name });
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl Drop for DebugManager {
    fn drop(&mut self) {
        if let Some(mut client) = self.client.take() {
            client.kill();
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framing_round_trips_requests_events_and_responses() {
        let req = request_message(3, "setBreakpoints", json!({ "lines": [4, 9] }));
        assert_eq!(req["type"], "request");
        assert_eq!(req["seq"], 3);
        let bytes = encode_message(&req);
        let mut reader = Cursor::new(bytes);
        let decoded = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(decoded, req);
        assert!(read_message(&mut reader).unwrap().is_none());

        let ev = event_message(
            7,
            "stopped",
            json!({ "reason": "breakpoint", "threadId": 1 }),
        );
        assert_eq!(ev["event"], "stopped");
        let resp = response_message(9, 3, "setBreakpoints", json!({ "breakpoints": [] }));
        assert!(matches!(
            classify(&resp),
            DapMessage::Response {
                request_seq: 3,
                success: true,
                ..
            }
        ));
    }

    #[test]
    fn classify_handles_every_message_kind() {
        match classify(&json!({
            "seq": 1, "type": "response", "request_seq": 12, "success": false,
            "command": "launch", "message": "no program"
        })) {
            DapMessage::Response {
                request_seq,
                command,
                success,
                message,
                ..
            } => {
                assert_eq!(request_seq, 12);
                assert_eq!(command, "launch");
                assert!(!success);
                assert_eq!(message.as_deref(), Some("no program"));
            }
            other => panic!("unexpected {other:?}"),
        }
        match classify(&event_message(2, "output", json!({ "output": "hi\n" }))) {
            DapMessage::Event { event, body } => {
                assert_eq!(event, "output");
                assert_eq!(body["output"], "hi\n");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            classify(&json!({ "seq": 4, "type": "request", "command": "runInTerminal" })),
            DapMessage::Request { seq: 4, .. }
        ));
        assert_eq!(classify(&json!({ "hello": 1 })), DapMessage::Unknown);
    }

    #[test]
    fn protocol_parsers_read_threads_frames_scopes_and_variables() {
        let threads = parse_threads(&json!({
            "threads": [{"id": 1, "name": "main"}, {"id": 2, "name": "worker"}]
        }));
        assert_eq!(threads.len(), 2);
        assert_eq!(threads[1].name, "worker");

        let frames = parse_stack_frames(&json!({
            "stackFrames": [
                {"id": 10, "name": "main", "source": {"path": "/ws/src/main.rs"}, "line": 4, "column": 1},
                {"id": 11, "name": "helper", "line": 9}
            ]
        }));
        assert_eq!(frames.len(), 2);
        assert_eq!(
            frames[0].path.as_deref(),
            Some(Path::new("/ws/src/main.rs"))
        );
        assert_eq!(frames[0].line, 4);
        assert!(frames[1].path.is_none());

        let scopes = parse_scopes(&json!({
            "scopes": [
                {"name": "Locals", "variablesReference": 100, "expensive": false},
                {"name": "Globals", "variablesReference": 101, "expensive": true}
            ]
        }));
        assert_eq!(scopes[0].name, "Locals");
        assert_eq!(scopes[0].variables_reference, 100);
        assert!(scopes[1].expensive);

        let vars = parse_variables(&json!({
            "variables": [
                {"name": "x", "value": "42", "type": "int", "variablesReference": 0},
                {"name": "items", "value": "Vec(3)", "variablesReference": 200}
            ]
        }));
        assert_eq!(vars[0].value, "42");
        assert_eq!(vars[0].kind.as_deref(), Some("int"));
        assert_eq!(vars[1].variables_reference, 200);

        let (result, reference) =
            parse_evaluate(&json!({ "result": "43", "variablesReference": 0 }));
        assert_eq!(result, "43");
        assert_eq!(reference, 0);
    }

    #[test]
    fn launch_config_parses_vscode_files_single_objects_and_garbage() {
        let file = r#"{
            "version": "0.2.0",
            "configurations": [
                {"name": "Run main", "type": "debugpy", "request": "launch", "program": "src/main.py", "args": ["--flag", "1"], "cwd": "C:/ws", "stopOnEntry": true},
                {"name": "Attach", "type": "lldb", "request": "attach"}
            ]
        }"#;
        let configs = parse_launch_configs(file);
        assert_eq!(configs.len(), 2);
        assert_eq!(configs[0].name, "Run main");
        assert_eq!(configs[0].kind, "debugpy");
        assert_eq!(configs[0].program.as_deref(), Some("src/main.py"));
        assert_eq!(configs[0].args, vec!["--flag", "1"]);
        assert_eq!(configs[0].cwd.as_deref(), Some("C:/ws"));
        assert!(configs[0].stop_on_entry);
        assert_eq!(configs[1].request, "attach");
        assert_eq!(configs[0].language(None), Some(DebugLanguage::Python));

        let single = parse_launch_configs(
            r#"{"name": "Solo", "type": "dlv", "request": "launch", "program": "cmd/app"}"#,
        );
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].language(None), Some(DebugLanguage::Go));

        let array = parse_launch_configs(
            r#"[{"name": "A", "type": "lldb", "request": "launch", "program": "a.exe"}]"#,
        );
        assert_eq!(array.len(), 1);

        assert!(parse_launch_configs("not json").is_empty());
        assert!(parse_launch_configs("{}").is_empty());
        assert_eq!(parse_launch_configs("[1, 2]").len(), 0);
    }

    #[test]
    fn launch_json_prefers_dot_oxicode_and_defaults_pick_a_program() {
        let root = std::env::temp_dir().join(format!("oxicode-dap-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".oxicode")).unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(
            root.join("launch.json"),
            r#"{"configurations":[{"name":"Root","type":"lldb","request":"launch","program":"root.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(load_launch_configs(&root)[0].name, "Root");
        std::fs::write(
            root.join(".oxicode/launch.json"),
            r#"{"configurations":[{"name":"Dot","type":"lldb","request":"launch","program":"dot.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(load_launch_configs(&root)[0].name, "Dot");
        assert!(launch_json_path(&root).unwrap().ends_with("launch.json"));
        assert_eq!(
            parse_launch_configs(&starter_launch_json(DebugLanguage::Python, "")).len(),
            1
        );

        let main_py = root.join("main.py");
        std::fs::write(&main_py, "print(1)\n").unwrap();
        let py = default_launch_config(DebugLanguage::Python, Some(&main_py), &root).unwrap();
        assert_eq!(py.kind, "debugpy");
        assert_eq!(
            py.program.as_deref(),
            Some(main_py.to_string_lossy().as_ref())
        );

        // Rust needs an existing binary; the Cargo.toml package name is guessed.
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        assert!(default_launch_config(DebugLanguage::Rust, None, &root).is_none());
        let exe = root
            .join("target")
            .join("debug")
            .join(format!("demo{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&exe, b"").unwrap();
        let rust = default_launch_config(DebugLanguage::Rust, None, &root).unwrap();
        assert_eq!(
            rust.program.as_deref(),
            Some(exe.to_string_lossy().as_ref())
        );
        assert!(default_launch_config(DebugLanguage::TypeScript, None, &root).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn breakpoint_set_toggles_enables_removes_and_verifies() {
        let a = PathBuf::from("/ws/src/main.rs");
        let b = PathBuf::from("/ws/src/lib.rs");
        let mut set = BreakpointSet::new();
        assert!(set.toggle(&a, 4));
        assert!(set.toggle(&a, 1));
        assert!(set.toggle(&b, 2));
        assert!(!set.toggle(&a, 4));
        assert!(set.toggle(&a, 4));
        assert!(set.contains(&a, 4));
        assert_eq!(set.lines_for(&a), vec![1, 4]);
        assert_eq!(set.enabled_lines(&a), vec![1, 4]);
        let files = set.files();
        assert_eq!(files.len(), 2);
        assert!(files.contains(&a) && files.contains(&b));

        set.set_enabled(&a, 1, false);
        assert_eq!(set.enabled_lines(&a), vec![4]);
        assert!(set.all().iter().any(|bp| bp.line == 1 && !bp.enabled));

        // Verification applies in request order and clears stale entries.
        set.apply_verification(
            &a,
            &[4],
            &json!({"breakpoints": [{"id": 7, "verified": true, "line": 5}]}),
        );
        let verified = set
            .all()
            .iter()
            .find(|bp| bp.path == a && bp.line == 4)
            .unwrap();
        assert_eq!(verified.verified, Some(true));
        assert_eq!(verified.id, Some(7));
        let disabled = set
            .all()
            .iter()
            .find(|bp| bp.path == a && bp.line == 1)
            .unwrap();
        assert_eq!(disabled.verified, None);

        set.apply_event(&json!({"reason": "changed", "breakpoint": {"id": 7, "verified": false, "message": "pending"}}));
        let verified = set
            .all()
            .iter()
            .find(|bp| bp.path == a && bp.line == 4)
            .unwrap();
        assert_eq!(verified.verified, Some(false));
        assert_eq!(verified.message.as_deref(), Some("pending"));

        assert!(set.remove(&b, 2));
        assert!(!set.remove(&b, 2));
        assert!(set.is_empty() == false);
        set.clear();
        assert!(set.is_empty());
    }

    #[test]
    fn missing_adapter_and_language_detection_messages() {
        let msg = no_adapter_message(DebugLanguage::Rust);
        assert_eq!(
            msg,
            "No debug adapter installed for Rust (install lldb-dap / debugpy / dlv)"
        );
        assert!(no_adapter_message(DebugLanguage::Python).contains("Python"));
        assert!(no_adapter_message(DebugLanguage::Go).contains("Go"));
        assert_eq!(
            DebugLanguage::from_path(Path::new("/ws/src/main.rs")),
            Some(DebugLanguage::Rust)
        );
        assert_eq!(
            DebugLanguage::from_path(Path::new("/ws/app.py")),
            Some(DebugLanguage::Python)
        );
        assert_eq!(
            DebugLanguage::from_path(Path::new("/ws/main.cpp")),
            Some(DebugLanguage::Cpp)
        );
        assert_eq!(
            DebugLanguage::from_path(Path::new("/ws/main.go")),
            Some(DebugLanguage::Go)
        );
        assert_eq!(DebugLanguage::from_path(Path::new("/ws/notes.txt")), None);
        assert_eq!(
            DebugLanguage::from_type("debugpy"),
            Some(DebugLanguage::Python)
        );
        assert_eq!(DebugLanguage::from_type("nonsense"), None);
    }
}
