//! Workspace linters: run clippy, eslint, ruff/flake8 or go vet over a folder
//! and parse their machine-readable output into the same `Diagnostic` list the
//! Problems panel shows, tagged with the tool that reported each finding.

use crate::diagnostics::{Diagnostic, Severity};
use regex_lite::Regex;
use serde_json::Value;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const CLIPPY: &str = "clippy";
pub const ESLINT: &str = "eslint";
pub const RUFF: &str = "ruff";
pub const FLAKE8: &str = "flake8";
pub const GO_VET: &str = "go vet";

/// Diagnostics plus the notes the UI should surface (for example when a linter
/// is missing from PATH).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LintOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub notes: Vec<String>,
}

/// Which linters apply to this workspace, in run order.
pub fn tools_for(workspace: &Path) -> Vec<&'static str> {
    let mut tools = Vec::new();
    if workspace.join("Cargo.toml").exists() {
        tools.push(CLIPPY);
    }
    if workspace.join("package.json").exists() || workspace.join("tsconfig.json").exists() {
        tools.push(ESLINT);
    }
    if workspace.join("pyproject.toml").exists()
        || workspace.join("requirements.txt").exists()
        || workspace.join("setup.py").exists()
        || has_ext(workspace, "py", 0)
    {
        tools.push(RUFF);
    }
    if workspace.join("go.mod").exists() {
        tools.push(GO_VET);
    }
    tools
}

fn has_ext(dir: &Path, ext: &str, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        if path.is_dir() {
            if has_ext(&path, ext, depth + 1) {
                return true;
            }
        } else if path.extension().and_then(OsStr::to_str) == Some(ext) {
            return true;
        }
    }
    false
}

/// True when `tool` (or its Windows `.exe`/`.cmd`/`.bat` shim) sits in one of
/// the folders on PATH.
pub fn tool_on_path(tool: &str) -> bool {
    match std::env::var_os("PATH") {
        Some(path) => find_tool_in(tool, &path),
        None => false,
    }
}

pub fn find_tool_in(tool: &str, path: &OsStr) -> bool {
    std::env::split_paths(path).any(|dir| executable_in(&dir, tool))
}

fn executable_in(dir: &Path, tool: &str) -> bool {
    if dir.join(tool).is_file() {
        return true;
    }
    #[cfg(windows)]
    {
        for ext in ["exe", "cmd", "bat"] {
            if dir.join(format!("{tool}.{ext}")).is_file() {
                return true;
            }
        }
    }
    false
}

/// Run every applicable linter over the workspace. Blocking: call it off the
/// UI thread.
pub fn lint_workspace(workspace: &Path) -> Vec<Diagnostic> {
    lint_workspace_detailed(workspace).diagnostics
}

/// Same as `lint_workspace`, also returning notes about skipped linters.
pub fn lint_workspace_detailed(workspace: &Path) -> LintOutcome {
    let mut outcome = LintOutcome::default();
    for tool in tools_for(workspace) {
        match tool {
            CLIPPY => run_clippy(workspace, &mut outcome),
            ESLINT => run_eslint(workspace, &mut outcome),
            RUFF => run_ruff(workspace, &mut outcome),
            GO_VET => run_go_vet(workspace, &mut outcome),
            _ => {}
        }
    }
    outcome
}

pub fn run_clippy(workspace: &Path, outcome: &mut LintOutcome) {
    let mut cmd = Command::new("cargo");
    cmd.args(["clippy", "--message-format=json", "--", "-W", "clippy::all"]);
    let Some((stdout, stderr)) = capture(&mut cmd, workspace) else {
        outcome.notes.push("cargo is not on PATH".into());
        return;
    };
    if stderr.contains("no such command") && stdout.trim().is_empty() {
        outcome
            .notes
            .push("clippy is not installed (rustup component add clippy)".into());
        return;
    }
    outcome.diagnostics.extend(parse_clippy(&stdout, workspace));
}

pub fn run_eslint(workspace: &Path, outcome: &mut LintOutcome) {
    let program = if cfg!(windows) { "npx.cmd" } else { "npx" };
    let mut cmd = Command::new(program);
    cmd.args(["--no-install", "eslint", "-f", "json", "."]);
    let Some((stdout, stderr)) = capture(&mut cmd, workspace) else {
        outcome.notes.push("npx is not on PATH".into());
        return;
    };
    let found = parse_eslint(&stdout, workspace);
    if found.is_empty() && !stdout.trim_start().starts_with('[') {
        let lower = stderr.to_lowercase();
        if lower.contains("not found") || lower.contains("could not determine") {
            outcome
                .notes
                .push("eslint is not installed in this workspace".into());
            return;
        }
    }
    outcome.diagnostics.extend(found);
}

pub fn run_ruff(workspace: &Path, outcome: &mut LintOutcome) {
    if tool_on_path("ruff") {
        let mut cmd = Command::new("ruff");
        cmd.args(["check", "--output-format", "json", "."]);
        if let Some((stdout, _)) = capture(&mut cmd, workspace) {
            outcome.diagnostics.extend(parse_ruff(&stdout, workspace));
            return;
        }
    }
    if tool_on_path("flake8") {
        let mut cmd = Command::new("flake8");
        cmd.arg(".");
        if let Some((stdout, stderr)) = capture(&mut cmd, workspace) {
            let text = format!("{stdout}{stderr}");
            outcome.diagnostics.extend(parse_flake8(&text, workspace));
            return;
        }
    }
    outcome
        .notes
        .push("ruff is not on PATH (flake8 not found either)".into());
}

pub fn run_go_vet(workspace: &Path, outcome: &mut LintOutcome) {
    let mut cmd = Command::new("go");
    cmd.args(["vet", "./..."]);
    let Some((stdout, stderr)) = capture(&mut cmd, workspace) else {
        outcome.notes.push("go is not on PATH".into());
        return;
    };
    let text = format!("{stdout}{stderr}");
    outcome.diagnostics.extend(parse_go_vet(&text, workspace));
}

fn capture(cmd: &mut Command, cwd: &Path) -> Option<(String, String)> {
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    Some((
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

fn path_from(workspace: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        workspace.join(path)
    }
}

fn py_severity(code: &str) -> Severity {
    if code.starts_with('F') || code.starts_with("E9") {
        Severity::Error
    } else {
        Severity::Warning
    }
}

/// `cargo clippy --message-format=json` emits one JSON object per line; keep
/// the `compiler-message` entries with an error or warning level and a span.
pub fn parse_clippy(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if value.get("reason").and_then(Value::as_str) != Some("compiler-message") {
            continue;
        }
        let Some(message) = value.get("message") else {
            continue;
        };
        let severity = match message.get("level").and_then(Value::as_str) {
            Some("error") => Severity::Error,
            Some("warning") => Severity::Warning,
            _ => continue,
        };
        let Some(spans) = message.get("spans").and_then(Value::as_array) else {
            continue;
        };
        let Some(span) = spans
            .iter()
            .find(|s| s.get("is_primary").and_then(Value::as_bool) == Some(true))
            .or_else(|| spans.first())
        else {
            continue;
        };
        let file = span.get("file_name").and_then(Value::as_str).unwrap_or("");
        if file.is_empty() {
            continue;
        }
        let msg = message.get("message").and_then(Value::as_str).unwrap_or("");
        let code = message
            .get("code")
            .and_then(|c| c.get("code"))
            .and_then(Value::as_str);
        let message = match code {
            Some(code) if !code.is_empty() => format!("{msg} [{code}]"),
            _ => msg.to_string(),
        };
        out.push(Diagnostic {
            path: path_from(workspace, file),
            line: span
                .get("line_start")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize,
            col: span
                .get("column_start")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize,
            severity,
            message,
            source: Some(CLIPPY.to_string()),
        });
    }
    out
}

fn json_array(text: &str) -> Option<Vec<Value>> {
    let start = text.find('[')?;
    let end = text.rfind(']')?;
    if end < start {
        return None;
    }
    match serde_json::from_str::<Value>(&text[start..=end]) {
        Ok(Value::Array(items)) => Some(items),
        _ => None,
    }
}

/// `eslint -f json` prints one entry per file with a list of messages.
pub fn parse_eslint(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let Some(files) = json_array(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for file in files {
        let file_path = file.get("filePath").and_then(Value::as_str).unwrap_or("");
        if file_path.is_empty() {
            continue;
        }
        let Some(messages) = file.get("messages").and_then(Value::as_array) else {
            continue;
        };
        for m in messages {
            let severity = match m.get("severity").and_then(Value::as_i64).unwrap_or(1) {
                2 => Severity::Error,
                _ => Severity::Warning,
            };
            let msg = m.get("message").and_then(Value::as_str).unwrap_or("");
            let rule = m.get("ruleId").and_then(Value::as_str);
            let message = match rule {
                Some(rule) if !rule.is_empty() => format!("{msg} ({rule})"),
                _ => msg.to_string(),
            };
            out.push(Diagnostic {
                path: path_from(workspace, file_path),
                line: m.get("line").and_then(Value::as_u64).unwrap_or(1).max(1) as usize,
                col: m.get("column").and_then(Value::as_u64).unwrap_or(1).max(1) as usize,
                severity,
                message,
                source: Some(ESLINT.to_string()),
            });
        }
    }
    out
}

/// `ruff check --output-format json` prints one object per finding.
pub fn parse_ruff(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let Some(items) = json_array(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let filename = item.get("filename").and_then(Value::as_str).unwrap_or("");
        if filename.is_empty() {
            continue;
        }
        let code = item.get("code").and_then(Value::as_str).unwrap_or("");
        let msg = item.get("message").and_then(Value::as_str).unwrap_or("");
        let message = if code.is_empty() {
            msg.to_string()
        } else {
            format!("{msg} [{code}]")
        };
        out.push(Diagnostic {
            path: path_from(workspace, filename),
            line: item
                .pointer("/location/row")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize,
            col: item
                .pointer("/location/column")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize,
            severity: py_severity(code),
            message,
            source: Some(RUFF.to_string()),
        });
    }
    out
}

/// `flake8` default output: `path:line:col: CODE message`.
pub fn parse_flake8(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let pattern = Regex::new(r"^(.+?):(\d+):(\d+): ([A-Z]+\d+) ?(.*)$").expect("pattern");
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(caps) = pattern.captures(line) else {
            continue;
        };
        let path = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
        let code = caps.get(4).map(|m| m.as_str()).unwrap_or_default();
        let msg = caps.get(5).map(|m| m.as_str()).unwrap_or_default();
        out.push(Diagnostic {
            path: path_from(workspace, path),
            line: caps
                .get(2)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1),
            col: caps
                .get(3)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1),
            severity: py_severity(code),
            message: if code.is_empty() {
                msg.to_string()
            } else {
                format!("{msg} [{code}]")
            },
            source: Some(FLAKE8.to_string()),
        });
    }
    out
}

/// `go vet ./...` prints `file.go:line:col: message` (package headers start
/// with `#`).
pub fn parse_go_vet(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let pattern = Regex::new(r"^(.+\.go):(\d+):(\d+): (.*)$").expect("pattern");
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(caps) = pattern.captures(line) else {
            continue;
        };
        let path = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
        out.push(Diagnostic {
            path: path_from(workspace, path),
            line: caps
                .get(2)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1),
            col: caps
                .get(3)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1),
            severity: Severity::Warning,
            message: caps
                .get(4)
                .map(|m| m.as_str())
                .unwrap_or_default()
                .to_string(),
            source: Some(GO_VET.to_string()),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clippy_json_becomes_tagged_problems() {
        let line = r#"{"reason":"compiler-message","message":{"level":"warning","message":"used `unwrap()` on a `Result` value","code":{"code":"clippy::unwrap_used"},"spans":[{"file_name":"src/main.rs","line_start":9,"column_start":5,"is_primary":true}]}}"#;
        let found = parse_clippy(line, Path::new("/ws"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, Path::new("/ws/src/main.rs"));
        assert_eq!((found[0].line, found[0].col), (9, 5));
        assert_eq!(found[0].source.as_deref(), Some(CLIPPY));
        assert!(found[0].message.contains("clippy::unwrap_used"));
    }
}
