//! A lightweight Language Server Protocol client over stdio.
//!
//! JSON-RPC 2.0 messages are framed with `Content-Length` headers. Each
//! language server runs in its own process; a reader thread turns its stdout
//! into parsed JSON messages and the UI thread polls them every frame, so the
//! editor never blocks on a language server.

use crate::diagnostics::{Diagnostic, Severity};
use crate::theme::{self, Theme};
use egui::{pos2, vec2, Color32, CornerRadius, Id, Margin, Order, RichText, Stroke};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

// ---------------------------------------------------------------------------
// Framing
// ---------------------------------------------------------------------------

/// Wrap a JSON-RPC message in a `Content-Length` frame.
pub fn encode_message(message: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(message).unwrap_or_else(|_| b"{}".to_vec());
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(&body);
    out
}

/// Read one framed JSON-RPC message. Lines before the `Content-Length` header
/// are skipped, which keeps a misbehaving server from stalling the reader.
pub fn read_message<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Value>> {
    let len = loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            if let Ok(parsed) = rest.trim().parse::<usize>() {
                break parsed;
            }
        }
    };
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    let value = serde_json::from_slice(&body)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(Some(value))
}

// ---------------------------------------------------------------------------
// URIs and positions
// ---------------------------------------------------------------------------

pub fn path_to_uri(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    let mut out = String::from("file://");
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    #[cfg(windows)]
    {
        let trimmed = decoded
            .strip_prefix('/')
            .filter(|s| s.len() >= 2 && s.as_bytes()[1] == b':')
            .unwrap_or(&decoded);
        Some(PathBuf::from(trimmed.replace('/', "\\")))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from(decoded))
    }
}

/// UTF-16 code units from the start of `line` to `char_col`.
pub fn utf16_col(line: &str, char_col: usize) -> u32 {
    line.chars()
        .take(char_col)
        .map(|c| c.len_utf16() as u32)
        .sum()
}

/// Character column in `line` for a UTF-16 column from the server.
pub fn char_col_from_utf16(line: &str, utf16: u32) -> usize {
    let mut units = 0u32;
    let mut chars = 0usize;
    for c in line.chars() {
        if units >= utf16 {
            return chars;
        }
        units += c.len_utf16() as u32;
        chars += 1;
    }
    chars
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

pub fn parse_position(value: &Value) -> Option<Position> {
    Some(Position {
        line: value.get("line")?.as_u64()? as u32,
        character: value.get("character")?.as_u64()? as u32,
    })
}

pub fn parse_range(value: &Value) -> Option<Range> {
    Some(Range {
        start: parse_position(value.get("start")?)?,
        end: parse_position(value.get("end")?)?,
    })
}

// ---------------------------------------------------------------------------
// Text edits and WorkspaceEdit
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

pub fn parse_text_edits(value: &Value) -> Vec<TextEdit> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(range) = item.get("range").and_then(parse_range) else {
            continue;
        };
        let Some(new_text) = item.get("newText").and_then(|t| t.as_str()) else {
            continue;
        };
        out.push(TextEdit {
            range,
            new_text: new_text.to_string(),
        });
    }
    out
}

/// Byte offset in `text` for a UTF-16 LSP position.
pub fn offset_of_position(text: &str, pos: Position) -> usize {
    let mut line_start = 0usize;
    for (idx, line) in text.split('\n').enumerate() {
        if idx as u32 == pos.line {
            let mut units = 0u32;
            let mut byte = 0usize;
            for c in line.chars() {
                if units >= pos.character {
                    break;
                }
                units += c.len_utf16() as u32;
                byte += c.len_utf8();
            }
            return (line_start + byte).min(text.len());
        }
        line_start += line.len() + 1;
    }
    text.len()
}

/// Apply a list of LSP text edits to one document and return the new text.
pub fn apply_text_edits(text: &str, edits: &[TextEdit]) -> String {
    let mut spans: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|e| {
            (
                offset_of_position(text, e.range.start.clone()),
                offset_of_position(text, e.range.end.clone()),
                e.new_text.as_str(),
            )
        })
        .collect();
    spans.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut out = text.to_string();
    let mut last_start = usize::MAX;
    for (start, end, new_text) in spans {
        let start = start.min(out.len());
        let end = end.min(out.len()).max(start);
        if end > last_start {
            continue;
        }
        out.replace_range(start..end, new_text);
        last_start = start;
    }
    out
}

/// A parsed `WorkspaceEdit`: document edits grouped by document URI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceEdit {
    pub files: Vec<(String, Vec<TextEdit>)>,
}

fn push_edits(files: &mut Vec<(String, Vec<TextEdit>)>, uri: &str, edits: Vec<TextEdit>) {
    if edits.is_empty() {
        return;
    }
    if let Some(slot) = files.iter_mut().find(|(u, _)| u == uri) {
        slot.1.extend(edits);
    } else {
        files.push((uri.to_string(), edits));
    }
}

impl WorkspaceEdit {
    pub fn from_json(value: &Value) -> Self {
        let mut files: Vec<(String, Vec<TextEdit>)> = Vec::new();
        if let Some(changes) = value.get("changes").and_then(|c| c.as_object()) {
            for (uri, edits) in changes {
                push_edits(&mut files, uri, parse_text_edits(edits));
            }
        }
        if let Some(items) = value.get("documentChanges").and_then(|c| c.as_array()) {
            for item in items {
                let Some(uri) = item
                    .get("textDocument")
                    .and_then(|t| t.get("uri"))
                    .and_then(|u| u.as_str())
                else {
                    continue;
                };
                let edits = item.get("edits").map(parse_text_edits).unwrap_or_default();
                push_edits(&mut files, uri, edits);
            }
        }
        Self { files }
    }

    pub fn is_empty(&self) -> bool {
        self.files.iter().all(|(_, edits)| edits.is_empty())
    }

    pub fn edit_count(&self) -> usize {
        self.files.iter().map(|(_, edits)| edits.len()).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Delete,
    Insert,
    Replace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    /// 1-based line of the new file (or the removed line for a deletion).
    pub line: usize,
    pub kind: LineKind,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePreview {
    pub path: PathBuf,
    pub rel: String,
    pub edits: usize,
    pub old: String,
    pub new: String,
    pub changes: Vec<LineChange>,
}

/// Changed lines between two versions of a document.
pub fn changed_lines(old: &str, new: &str) -> Vec<LineChange> {
    use crate::ui::diff_view::{diff_rows, RowKind};
    let mut out = Vec::new();
    for row in diff_rows(old, new) {
        match row.kind {
            RowKind::Equal => {}
            RowKind::Delete => {
                if let Some((line, text)) = row.left {
                    out.push(LineChange {
                        line,
                        kind: LineKind::Delete,
                        old: Some(text),
                        new: None,
                    });
                }
            }
            RowKind::Insert => {
                if let Some((line, text)) = row.right {
                    out.push(LineChange {
                        line,
                        kind: LineKind::Insert,
                        old: None,
                        new: Some(text),
                    });
                }
            }
            RowKind::Replace => {
                let line = row
                    .right
                    .as_ref()
                    .map(|(l, _)| *l)
                    .or(row.left.as_ref().map(|(l, _)| *l))
                    .unwrap_or(1);
                out.push(LineChange {
                    line,
                    kind: LineKind::Replace,
                    old: row.left.map(|(_, t)| t),
                    new: row.right.map(|(_, t)| t),
                });
            }
        }
    }
    out
}

fn make_preview(
    path: PathBuf,
    root: Option<&Path>,
    edits: usize,
    old: String,
    new: String,
) -> FilePreview {
    let rel = root
        .and_then(|r| path.strip_prefix(r).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            name
        });
    let changes = changed_lines(&old, &new);
    FilePreview {
        path,
        rel,
        edits,
        old,
        new,
        changes,
    }
}

/// Resolve every document edit against a reader and build the diff preview.
pub fn preview_workspace_edit(
    edit: &WorkspaceEdit,
    root: Option<&Path>,
    read: &dyn Fn(&Path) -> Option<String>,
) -> Vec<FilePreview> {
    let mut out = Vec::new();
    for (uri, edits) in &edit.files {
        let path = match uri_to_path(uri) {
            Some(path) => path,
            None => match root {
                Some(root) => root.join(uri),
                None => continue,
            },
        };
        let Some(old) = read(&path) else {
            continue;
        };
        let new = apply_text_edits(&old, edits);
        if new == old {
            continue;
        }
        out.push(make_preview(path, root, edits.len(), old, new));
    }
    out
}

/// Word-boundary rename used when no language server is available.
pub fn rename_word_in_text(text: &str, old: &str, new: &str) -> (String, usize) {
    if old.is_empty() || old == new {
        return (text.to_string(), 0);
    }
    let chars: Vec<char> = text.chars().collect();
    let old_chars: Vec<char> = old.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut count = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&old_chars) {
            let before_ok = i == 0 || !crate::symbols::is_ident_char(chars[i - 1]);
            let after = i + old_chars.len();
            let after_ok = after >= chars.len() || !crate::symbols::is_ident_char(chars[after]);
            if before_ok && after_ok {
                out.push_str(new);
                i = after;
                count += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, count)
}

/// Project-wide fallback: replace the identifier in every source file.
pub fn fallback_rename_preview(
    root: &Path,
    word: &str,
    new_name: &str,
    read: &dyn Fn(&Path) -> Option<String>,
) -> Vec<FilePreview> {
    let mut out = Vec::new();
    for rel in crate::symbols::walk_source_files(root, 400) {
        let path = root.join(&rel);
        let Some(old) = read(&path) else {
            continue;
        };
        let (new, count) = rename_word_in_text(&old, word, new_name);
        if count > 0 {
            out.push(make_preview(path, Some(root), count, old, new));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Server detection
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKind {
    RustAnalyzer,
    TypeScript,
    Pyright,
    Gopls,
}

impl ServerKind {
    pub fn id(self) -> &'static str {
        match self {
            ServerKind::RustAnalyzer => "rust-analyzer",
            ServerKind::TypeScript => "typescript-language-server",
            ServerKind::Pyright => "pyright-langserver",
            ServerKind::Gopls => "gopls",
        }
    }

    pub fn command(self) -> &'static str {
        self.id()
    }

    pub fn args(self) -> &'static [&'static str] {
        match self {
            ServerKind::RustAnalyzer | ServerKind::Gopls => &[],
            ServerKind::TypeScript | ServerKind::Pyright => &["--stdio"],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ServerKind::RustAnalyzer => "Rust",
            ServerKind::TypeScript => "TypeScript/JavaScript",
            ServerKind::Pyright => "Python",
            ServerKind::Gopls => "Go",
        }
    }
}

/// The language id and server for a file path, if a server supports it.
pub fn language_for_path(path: &Path) -> Option<(&'static str, ServerKind)> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())?;
    match ext.as_str() {
        "rs" => Some(("rust", ServerKind::RustAnalyzer)),
        "ts" | "tsx" | "mts" | "cts" => Some(("typescript", ServerKind::TypeScript)),
        "js" | "jsx" | "mjs" | "cjs" => Some(("javascript", ServerKind::TypeScript)),
        "py" | "pyi" => Some(("python", ServerKind::Pyright)),
        "go" => Some(("go", ServerKind::Gopls)),
        _ => None,
    }
}

pub fn unsupported_message(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();
    let label = if ext.is_empty() {
        "this file".to_string()
    } else {
        ext
    };
    format!("No language server available for {label} ({name})")
}

pub fn unavailable_message(kind: ServerKind) -> String {
    format!(
        "No language server available for {} ({} not found on PATH)",
        kind.label(),
        kind.command()
    )
}

/// Find an executable on `PATH`, honouring Windows `PATHEXT` shims.
pub fn find_on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into())
            .split(';')
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .collect()
    } else {
        Vec::new()
    };
    for dir in std::env::split_paths(&path) {
        if cfg!(windows) {
            for ext in &exts {
                let cand = dir.join(format!("{program}{ext}"));
                if cand.is_file() {
                    return Some(cand);
                }
            }
            let plain = dir.join(program);
            if plain.is_file() {
                return Some(plain);
            }
        } else {
            let cand = dir.join(program);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn is_script(path: &Path) -> bool {
    matches!(
        path.extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .as_deref(),
        Some("cmd") | Some("bat")
    )
}

// ---------------------------------------------------------------------------
// Stdio client
// ---------------------------------------------------------------------------

pub struct Client {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: i64,
}

impl Client {
    pub fn spawn(program: &Path, args: &[String]) -> std::io::Result<Client> {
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
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "no stdout pipe"))?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(message)) = read_message(&mut reader) {
                if tx.send(message).is_err() {
                    break;
                }
            }
        });
        Ok(Client {
            child,
            stdin,
            rx,
            next_id: 1,
        })
    }

    pub fn send_request(&mut self, method: &str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.write(&message);
        id
    }

    pub fn send_notify(&mut self, method: &str, params: Value) {
        let message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        self.write(&message);
    }

    pub fn send_response(&mut self, id: Value, result: Value) {
        let message = json!({"jsonrpc": "2.0", "id": id, "result": result});
        self.write(&message);
    }

    fn write(&mut self, message: &Value) {
        let bytes = encode_message(message);
        let _ = self
            .stdin
            .write_all(&bytes)
            .and_then(|_| self.stdin.flush());
    }

    pub fn try_recv(&self) -> Option<Value> {
        self.rx.try_recv().ok()
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------------------
// Parsed protocol types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    pub uri: String,
    pub range: Range,
}

fn parse_location_any(value: &Value) -> Option<Location> {
    if let Some(uri) = value.get("uri").and_then(|u| u.as_str()) {
        let range = parse_range(value.get("range")?)?;
        let path = uri_to_path(uri)?;
        return Some(Location {
            path,
            uri: uri.to_string(),
            range,
        });
    }
    if let Some(uri) = value.get("targetUri").and_then(|u| u.as_str()) {
        let range = value
            .get("targetSelectionRange")
            .or_else(|| value.get("targetRange"))
            .and_then(parse_range)?;
        let path = uri_to_path(uri)?;
        return Some(Location {
            path,
            uri: uri.to_string(),
            range,
        });
    }
    None
}

pub fn parse_locations(result: &Value) -> Vec<Location> {
    match result {
        Value::Array(items) => items.iter().filter_map(parse_location_any).collect(),
        Value::Object(_) => parse_location_any(result).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn markup_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(markup_text)
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        Value::Object(map) => map
            .get("value")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

pub fn hover_text(result: &Value) -> Option<String> {
    let contents = result.get("contents")?;
    let text = markup_text(contents);
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureInfo {
    pub label: String,
    pub documentation: Option<String>,
    pub parameters: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    pub signatures: Vec<SignatureInfo>,
    pub active_signature: usize,
    pub active_parameter: usize,
}

pub fn parse_signature_help(result: &Value) -> Option<SignatureHelp> {
    let items = result.get("signatures")?.as_array()?;
    let mut signatures = Vec::new();
    for item in items {
        let Some(label) = item.get("label").and_then(|l| l.as_str()) else {
            continue;
        };
        let documentation = item
            .get("documentation")
            .map(markup_text)
            .filter(|d| !d.trim().is_empty());
        let parameters = item
            .get("parameters")
            .and_then(|p| p.as_array())
            .map(|params| {
                params
                    .iter()
                    .filter_map(|p| {
                        p.get("label")
                            .and_then(|l| l.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        signatures.push(SignatureInfo {
            label: label.to_string(),
            documentation,
            parameters,
        });
    }
    if signatures.is_empty() {
        return None;
    }
    let active_signature = result
        .get("activeSignature")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let active_parameter = result
        .get("activeParameter")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    Some(SignatureHelp {
        active_signature: active_signature.min(signatures.len() - 1),
        active_parameter,
        signatures,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAction {
    pub title: String,
    pub kind: Option<String>,
    pub preferred: bool,
    pub edit: Option<WorkspaceEdit>,
}

pub fn parse_code_actions(result: &Value) -> Vec<CodeAction> {
    let Some(items) = result.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let title = item.get("title")?.as_str()?.to_string();
            let kind = item
                .get("kind")
                .and_then(|k| k.as_str())
                .map(|s| s.to_string());
            let edit = item
                .get("edit")
                .map(WorkspaceEdit::from_json)
                .filter(|e| !e.is_empty());
            let preferred = item
                .get("isPreferred")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            Some(CodeAction {
                title,
                kind,
                preferred,
                edit,
            })
        })
        .collect()
}

/// Turn `publishDiagnostics` entries into Problems-panel diagnostics.
pub fn parse_diagnostics(path: &Path, raw: &[Value], text: Option<&str>) -> Vec<Diagnostic> {
    let lines: Vec<&str> = text.map(|t| t.split('\n').collect()).unwrap_or_default();
    raw.iter()
        .filter_map(|entry| {
            let range = parse_range(entry.get("range")?)?;
            let line = range.start.line as usize;
            let char_col = lines
                .get(line)
                .map(|l| char_col_from_utf16(l, range.start.character))
                .unwrap_or(range.start.character as usize);
            let severity = match entry.get("severity").and_then(|s| s.as_u64()) {
                Some(1) => Severity::Error,
                _ => Severity::Warning,
            };
            let message = entry.get("message")?.as_str()?.to_string();
            Some(Diagnostic {
                path: path.to_path_buf(),
                line: line + 1,
                col: char_col + 1,
                severity,
                message,
                source: Some("LSP".into()),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Manager
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum LspEvent {
    Initialized {
        kind: ServerKind,
    },
    Diagnostics {
        path: PathBuf,
        diagnostics: Vec<Diagnostic>,
    },
    Hover {
        text: String,
        range: Option<Range>,
    },
    Definition {
        locations: Vec<Location>,
    },
    References {
        locations: Vec<Location>,
    },
    Rename {
        edit: WorkspaceEdit,
    },
    CodeActions {
        actions: Vec<CodeAction>,
    },
    Signature {
        help: SignatureHelp,
    },
    RequestFailed {
        what: &'static str,
        message: String,
    },
    Error {
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingKind {
    Init,
    Hover,
    Definition,
    References,
    Rename,
    CodeAction,
    Signature,
}

impl PendingKind {
    fn label(self) -> &'static str {
        match self {
            PendingKind::Init => "initialize",
            PendingKind::Hover => "hover",
            PendingKind::Definition => "definition",
            PendingKind::References => "references",
            PendingKind::Rename => "rename",
            PendingKind::CodeAction => "quick fix",
            PendingKind::Signature => "signature help",
        }
    }
}

struct ServerConn {
    kind: ServerKind,
    client: Client,
    ready: bool,
    exited_logged: bool,
    pending: HashMap<i64, PendingKind>,
    diagnostics: HashMap<PathBuf, Vec<Diagnostic>>,
    raw_diagnostics: HashMap<PathBuf, Vec<Value>>,
}

impl ServerConn {
    fn request(&mut self, method: &str, params: Value, kind: PendingKind) -> Result<(), String> {
        if !self.ready {
            return Err(format!(
                "{} language server is still starting…",
                self.kind.label()
            ));
        }
        let id = self.client.send_request(method, params);
        self.pending.insert(id, kind);
        Ok(())
    }
}

struct DocState {
    language_id: &'static str,
    text: String,
    version: i32,
    opened: bool,
}

pub struct LspManager {
    root: Option<PathBuf>,
    servers: Vec<ServerConn>,
    docs: HashMap<PathBuf, DocState>,
}

impl Default for LspManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LspManager {
    pub fn new() -> Self {
        Self {
            root: None,
            servers: Vec::new(),
            docs: HashMap::new(),
        }
    }

    pub fn set_root(&mut self, root: &Path) {
        if self.root.as_deref() == Some(root) {
            return;
        }
        self.servers.clear();
        self.docs.clear();
        self.root = Some(root.to_path_buf());
    }

    pub fn is_running(&self, kind: ServerKind) -> bool {
        self.servers.iter().any(|s| s.kind == kind)
    }

    pub fn is_ready(&self, kind: ServerKind) -> bool {
        self.servers.iter().any(|s| s.kind == kind && s.ready)
    }

    /// Start the right language server for `path`, if it is installed.
    pub fn ensure(&mut self, root: &Path, path: &Path) -> Result<ServerKind, String> {
        self.set_root(root);
        let Some((_, kind)) = language_for_path(path) else {
            return Err(unsupported_message(path));
        };
        if self.is_running(kind) {
            return Ok(kind);
        }
        let Some(program) = find_on_path(kind.command()) else {
            crate::logging::warn(format!("LSP server not installed: {}", kind.command()));
            return Err(unavailable_message(kind));
        };
        let args: Vec<String> = kind.args().iter().map(|s| s.to_string()).collect();
        self.start_server(kind, &program, &args, root)?;
        Ok(kind)
    }

    /// Spawn a server executable and send `initialize`. `ensure` finds the
    /// program on PATH; tests pass a scripted stub here.
    pub fn start_server(
        &mut self,
        kind: ServerKind,
        program: &Path,
        args: &[String],
        root: &Path,
    ) -> Result<(), String> {
        self.set_root(root);
        self.servers.retain(|s| s.kind != kind);
        crate::logging::info(format!(
            "LSP server starting: {} ({})",
            kind.id(),
            program.display()
        ));
        let mut client = Client::spawn(program, args).map_err(|e| {
            let message = format!("Could not start {}: {e}", kind.command());
            crate::logging::warn(format!("LSP server failed to start: {message}"));
            message
        })?;
        let root_uri = path_to_uri(root);
        let root_name = root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "workspace".into());
        let params = json!({
            "processId": Value::Null,
            "clientInfo": { "name": "OxiCode", "version": crate::VERSION },
            "rootUri": root_uri,
            "rootPath": root.to_string_lossy(),
            "workspaceFolders": [{ "uri": root_uri, "name": root_name }],
            "capabilities": {
                "textDocument": {
                    "synchronization": {
                        "dynamicRegistration": false,
                        "willSave": false,
                        "didSave": true,
                        "willSaveWaitUntil": false
                    },
                    "hover": { "contentFormat": ["markdown", "plaintext"] },
                    "definition": { "linkSupport": false },
                    "references": { "dynamicRegistration": false },
                    "rename": { "prepareSupport": false },
                    "codeAction": {
                        "codeActionLiteralSupport": {
                            "codeActionKind": { "valueSet": ["quickfix", "refactor", "source"] }
                        }
                    },
                    "signatureHelp": {
                        "signatureInformation": {
                            "documentationFormat": ["markdown", "plaintext"]
                        }
                    },
                    "publishDiagnostics": { "relatedInformation": false }
                },
                "workspace": { "workspaceFolders": true, "applyEdit": false }
            }
        });
        let id = client.send_request("initialize", params);
        let mut pending = HashMap::new();
        pending.insert(id, PendingKind::Init);
        self.servers.push(ServerConn {
            kind,
            client,
            ready: false,
            exited_logged: false,
            pending,
            diagnostics: HashMap::new(),
            raw_diagnostics: HashMap::new(),
        });
        Ok(())
    }

    /// Keep the server's copy of a document in sync (full-text sync).
    pub fn sync(&mut self, path: &Path, text: &str) {
        let Some((language_id, kind)) = language_for_path(path) else {
            return;
        };
        if !self.is_running(kind) {
            return;
        }
        let uri = path_to_uri(path);
        let server = self.servers.iter_mut().find(|s| s.kind == kind);
        let Some(server) = server else {
            return;
        };
        let mut action = None;
        let fresh = !self.docs.contains_key(path);
        let doc = self
            .docs
            .entry(path.to_path_buf())
            .or_insert_with(|| DocState {
                language_id,
                text: String::new(),
                version: 0,
                opened: false,
            });
        if fresh || doc.text != text {
            doc.text = text.to_string();
            if !doc.opened {
                if server.ready {
                    doc.opened = true;
                    doc.version = 1;
                    action = Some(true);
                }
            } else if server.ready {
                doc.version += 1;
                action = Some(false);
            }
        }
        if let Some(open) = action {
            let text = self
                .docs
                .get(path)
                .map(|d| d.text.clone())
                .unwrap_or_default();
            let version = self.docs.get(path).map(|d| d.version).unwrap_or(1);
            if open {
                server.client.send_notify(
                    "textDocument/didOpen",
                    json!({
                        "textDocument": {
                            "uri": uri,
                            "languageId": language_id,
                            "version": version,
                            "text": text
                        }
                    }),
                );
            } else {
                server.client.send_notify(
                    "textDocument/didChange",
                    json!({
                        "textDocument": { "uri": uri, "version": version },
                        "contentChanges": [{ "text": text }]
                    }),
                );
            }
        }
    }

    pub fn close(&mut self, path: &Path) {
        let Some((_, kind)) = language_for_path(path) else {
            return;
        };
        if let Some(doc) = self.docs.remove(path) {
            if doc.opened {
                if let Some(server) = self.servers.iter_mut().find(|s| s.kind == kind) {
                    if server.ready {
                        server.client.send_notify(
                            "textDocument/didClose",
                            json!({"textDocument": {"uri": path_to_uri(path)}}),
                        );
                    }
                }
            }
        }
    }

    pub fn did_save(&mut self, path: &Path, text: &str) {
        let Some((_, kind)) = language_for_path(path) else {
            return;
        };
        self.sync(path, text);
        if let Some(server) = self.servers.iter_mut().find(|s| s.kind == kind && s.ready) {
            server.client.send_notify(
                "textDocument/didSave",
                json!({
                    "textDocument": { "uri": path_to_uri(path) },
                    "text": text
                }),
            );
        }
    }

    fn position_params(path: &Path, line: usize, character: u32) -> Value {
        json!({
            "textDocument": { "uri": path_to_uri(path) },
            "position": { "line": line, "character": character }
        })
    }

    fn prepare(&mut self, path: &Path) -> Result<&mut ServerConn, String> {
        let Some((_, kind)) = language_for_path(path) else {
            return Err(unsupported_message(path));
        };
        match self.servers.iter_mut().find(|s| s.kind == kind) {
            Some(server) => Ok(server),
            None => Err(unavailable_message(kind)),
        }
    }

    pub fn hover(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
        line_text: &str,
    ) -> Result<(), String> {
        let params = Self::position_params(path, line, utf16_col(line_text, col));
        self.prepare(path)?
            .request("textDocument/hover", params, PendingKind::Hover)
    }

    pub fn definition(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
        line_text: &str,
    ) -> Result<(), String> {
        let params = Self::position_params(path, line, utf16_col(line_text, col));
        self.prepare(path)?
            .request("textDocument/definition", params, PendingKind::Definition)
    }

    pub fn references(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
        line_text: &str,
    ) -> Result<(), String> {
        let mut params = Self::position_params(path, line, utf16_col(line_text, col));
        if let Some(obj) = params.as_object_mut() {
            obj.insert("context".into(), json!({ "includeDeclaration": true }));
        }
        self.prepare(path)?
            .request("textDocument/references", params, PendingKind::References)
    }

    pub fn rename(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
        line_text: &str,
        new_name: &str,
    ) -> Result<(), String> {
        let mut params = Self::position_params(path, line, utf16_col(line_text, col));
        if let Some(obj) = params.as_object_mut() {
            obj.insert("newName".into(), json!(new_name));
        }
        self.prepare(path)?
            .request("textDocument/rename", params, PendingKind::Rename)
    }

    pub fn code_actions(
        &mut self,
        path: &Path,
        line: usize,
        line_len: usize,
        line_text: &str,
    ) -> Result<(), String> {
        let uri = path_to_uri(path);
        let end_char = utf16_col(line_text, line_len);
        let range = json!({
            "start": { "line": line, "character": 0 },
            "end": { "line": line, "character": end_char }
        });
        let server = self.prepare(path)?;
        let diagnostics: Vec<Value> = server
            .raw_diagnostics
            .get(path)
            .map(|raw| {
                raw.iter()
                    .filter(|d| {
                        let start = d
                            .pointer("/range/start/line")
                            .and_then(|l| l.as_u64())
                            .unwrap_or(0) as usize;
                        let end = d
                            .pointer("/range/end/line")
                            .and_then(|l| l.as_u64())
                            .unwrap_or(0) as usize;
                        start <= line && line <= end
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let params = json!({
            "textDocument": { "uri": uri },
            "range": range,
            "context": { "diagnostics": diagnostics }
        });
        server.request("textDocument/codeAction", params, PendingKind::CodeAction)
    }

    pub fn signature_help(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
        line_text: &str,
    ) -> Result<(), String> {
        let params = Self::position_params(path, line, utf16_col(line_text, col));
        self.prepare(path)?
            .request("textDocument/signatureHelp", params, PendingKind::Signature)
    }

    /// Every diagnostic published by a running server.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        for server in &self.servers {
            for entries in server.diagnostics.values() {
                out.extend(entries.iter().cloned());
            }
        }
        out
    }

    /// Drain server messages and turn responses into events for the app.
    pub fn poll(&mut self) -> Vec<LspEvent> {
        let mut events = Vec::new();
        let Self {
            root: _,
            servers,
            docs,
        } = self;
        for server in servers.iter_mut() {
            if !server.exited_logged {
                if let Ok(Some(status)) = server.client.child.try_wait() {
                    server.exited_logged = true;
                    crate::logging::warn(format!(
                        "LSP server {} exited ({status})",
                        server.kind.id()
                    ));
                }
            }
            while let Some(message) = server.client.try_recv() {
                if let Some(method) = message
                    .get("method")
                    .and_then(|m| m.as_str())
                    .map(|m| m.to_string())
                {
                    if let Some(id) = message.get("id").cloned() {
                        let result = if method == "workspace/configuration" {
                            let n = message
                                .pointer("/params/items")
                                .and_then(|i| i.as_array())
                                .map(|a| a.len())
                                .unwrap_or(0);
                            Value::Array(vec![Value::Null; n])
                        } else {
                            Value::Null
                        };
                        server.client.send_response(id, result);
                        continue;
                    }
                    if method == "textDocument/publishDiagnostics" {
                        let uri = message
                            .pointer("/params/uri")
                            .and_then(|u| u.as_str())
                            .unwrap_or_default();
                        if let Some(path) = uri_to_path(uri) {
                            let raw: Vec<Value> = message
                                .pointer("/params/diagnostics")
                                .and_then(|d| d.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let text = docs
                                .get(&path)
                                .map(|d| d.text.clone())
                                .or_else(|| std::fs::read_to_string(&path).ok());
                            let diags = parse_diagnostics(&path, &raw, text.as_deref());
                            server.diagnostics.insert(path.clone(), diags.clone());
                            server.raw_diagnostics.insert(path.clone(), raw);
                            events.push(LspEvent::Diagnostics {
                                path,
                                diagnostics: diags,
                            });
                        }
                    }
                    continue;
                }
                let Some(id) = message.get("id").and_then(|i| i.as_i64()) else {
                    continue;
                };
                let Some(kind) = server.pending.remove(&id) else {
                    continue;
                };
                if let Some(error) = message.get("error") {
                    let text = error
                        .get("message")
                        .and_then(|m| m.as_str())
                        .unwrap_or("request failed")
                        .to_string();
                    if kind == PendingKind::Init {
                        crate::logging::warn(format!(
                            "LSP {} initialize failed: {text}",
                            server.kind.id()
                        ));
                        events.push(LspEvent::Error {
                            message: format!(
                                "{} language server failed to initialize: {text}",
                                server.kind.label()
                            ),
                        });
                    } else {
                        crate::logging::warn(format!(
                            "LSP {} {} failed: {text}",
                            server.kind.id(),
                            kind.label()
                        ));
                        events.push(LspEvent::RequestFailed {
                            what: kind.label(),
                            message: text,
                        });
                    }
                    continue;
                }
                let result = message.get("result").cloned().unwrap_or(Value::Null);
                match kind {
                    PendingKind::Init => {
                        server.ready = true;
                        server.client.send_notify("initialized", json!({}));
                        for (path, doc) in docs.iter_mut() {
                            if language_for_path(path).map(|(_, k)| k) != Some(server.kind) {
                                continue;
                            }
                            if doc.opened {
                                continue;
                            }
                            doc.opened = true;
                            doc.version = 1;
                            server.client.send_notify(
                                "textDocument/didOpen",
                                json!({
                                    "textDocument": {
                                        "uri": path_to_uri(path),
                                        "languageId": doc.language_id,
                                        "version": doc.version,
                                        "text": doc.text
                                    }
                                }),
                            );
                        }
                        events.push(LspEvent::Initialized { kind: server.kind });
                    }
                    PendingKind::Hover => {
                        if let Some(text) = hover_text(&result) {
                            events.push(LspEvent::Hover {
                                text,
                                range: result.get("range").and_then(parse_range),
                            });
                        }
                    }
                    PendingKind::Definition => {
                        events.push(LspEvent::Definition {
                            locations: parse_locations(&result),
                        });
                    }
                    PendingKind::References => {
                        events.push(LspEvent::References {
                            locations: parse_locations(&result),
                        });
                    }
                    PendingKind::Rename => {
                        events.push(LspEvent::Rename {
                            edit: WorkspaceEdit::from_json(&result),
                        });
                    }
                    PendingKind::CodeAction => {
                        events.push(LspEvent::CodeActions {
                            actions: parse_code_actions(&result),
                        });
                    }
                    PendingKind::Signature => {
                        if let Some(help) = parse_signature_help(&result) {
                            events.push(LspEvent::Signature { help });
                        }
                    }
                }
            }
        }
        events
    }

    pub fn shutdown(&mut self) {
        self.servers.clear();
        self.docs.clear();
    }
}

// ---------------------------------------------------------------------------
// Popup state and rendering
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct HoverUi {
    pub title: String,
    pub text: String,
    pub anchor: egui::Pos2,
}

#[derive(Clone, Debug)]
pub struct SignatureUi {
    pub title: String,
    pub help: SignatureHelp,
    pub anchor: egui::Pos2,
}

#[derive(Clone, Debug)]
pub struct QuickFixUi {
    pub actions: Vec<CodeAction>,
    pub selected: usize,
    pub anchor: egui::Pos2,
}

#[derive(Clone, Debug)]
pub struct RenamePreviewUi {
    pub word: String,
    pub new_name: String,
    pub files: Vec<FilePreview>,
    pub from_lsp: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenamePreviewAction {
    None,
    Apply,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickFixAction {
    None,
    Pick(usize),
    Cancel,
}

fn popup_frame(theme: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border_strong))
        .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
        .shadow(egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(80),
        })
        .inner_margin(Margin::same(10))
}

fn clamped_pos(anchor: egui::Pos2, screen: egui::Rect, size: egui::Vec2) -> egui::Pos2 {
    let x = anchor
        .x
        .min(screen.right() - size.x - 12.0)
        .max(screen.left() + 12.0);
    let y = anchor
        .y
        .min(screen.bottom() - size.y - 12.0)
        .max(screen.top() + 12.0);
    pos2(x, y)
}

/// Draw the hover popup. Returns true when the person dismissed it.
pub fn show_hover(ctx: &egui::Context, hover: &HoverUi, theme: &Theme) -> bool {
    let screen = ctx.content_rect();
    let width = 440.0f32.min(screen.width() - 40.0);
    let mut dismissed = false;
    let pos = clamped_pos(hover.anchor, screen, vec2(width, 220.0));
    egui::Area::new(Id::unique("lsp-hover-popup"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width(width - 20.0);
                ui.label(
                    RichText::new(&hover.title)
                        .font(theme::ui_medium(11.5))
                        .color(theme.text_dim),
                );
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("lsp-hover-scroll")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&hover.text)
                                    .font(theme::mono_font(12.0))
                                    .color(theme.text),
                            )
                            .wrap(),
                        );
                    });
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        dismissed = true;
    }
    dismissed
}

/// Draw the signature-help popup. Returns true when dismissed.
pub fn show_signature(ctx: &egui::Context, sig: &SignatureUi, theme: &Theme) -> bool {
    let help = &sig.help;
    let active = help
        .signatures
        .get(help.active_signature)
        .or_else(|| help.signatures.first());
    let screen = ctx.content_rect();
    let width = 480.0f32.min(screen.width() - 40.0);
    let mut dismissed = false;
    let pos = clamped_pos(sig.anchor, screen, vec2(width, 120.0));
    egui::Area::new(Id::unique("lsp-signature-popup"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width(width - 20.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} {}", sig.title, help.active_signature + 1))
                            .font(theme::ui_medium(11.5))
                            .color(theme.text_dim),
                    );
                    if help.signatures.len() > 1 {
                        ui.label(
                            RichText::new(format!("of {}", help.signatures.len()))
                                .size(10.5)
                                .color(theme.text_faint),
                        );
                    }
                });
                if let Some(sig_info) = active {
                    ui.add_space(3.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&sig_info.label)
                                .font(theme::mono_font(12.0))
                                .color(theme.text),
                        )
                        .wrap(),
                    );
                    if let Some(param) = sig_info.parameters.get(help.active_parameter) {
                        ui.label(
                            RichText::new(format!(
                                "parameter {}: {}",
                                help.active_parameter + 1,
                                param
                            ))
                            .size(10.5)
                            .color(theme.blue),
                        );
                    }
                    if let Some(doc) = &sig_info.documentation {
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(RichText::new(doc).size(11.0).color(theme.text_dim))
                                .wrap(),
                        );
                    }
                }
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        dismissed = true;
    }
    dismissed
}

/// Draw the quick-fix picker. Arrow keys move, Enter picks, Escape cancels.
pub fn show_quick_fix(
    ctx: &egui::Context,
    state: &mut QuickFixUi,
    theme: &Theme,
) -> QuickFixAction {
    let screen = ctx.content_rect();
    let width = 420.0f32.min(screen.width() - 40.0);
    let mut action = QuickFixAction::None;
    if state.selected >= state.actions.len() && !state.actions.is_empty() {
        state.selected = state.actions.len() - 1;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) && !state.actions.is_empty() {
        state.selected = (state.selected + 1) % state.actions.len();
    }
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) && !state.actions.is_empty() {
        state.selected = (state.selected + state.actions.len() - 1) % state.actions.len();
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) && !state.actions.is_empty() {
        action = QuickFixAction::Pick(state.selected);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        action = QuickFixAction::Cancel;
    }
    let pos = clamped_pos(state.anchor, screen, vec2(width, 160.0));
    egui::Area::new(Id::unique("lsp-quick-fix-popup"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width(width - 20.0);
                ui.label(
                    RichText::new("Quick Fixes")
                        .font(theme::ui_medium(11.5))
                        .color(theme.text_dim),
                );
                ui.add_space(4.0);
                if state.actions.is_empty() {
                    ui.label(
                        RichText::new("No quick fixes for this line")
                            .size(12.0)
                            .color(theme.text_faint),
                    );
                    return;
                }
                for (idx, item) in state.actions.iter().enumerate() {
                    let label = if item.preferred {
                        format!("{}  (preferred)", item.title)
                    } else {
                        item.title.clone()
                    };
                    let resp = ui.selectable_label(idx == state.selected, label);
                    if resp.clicked() {
                        action = QuickFixAction::Pick(idx);
                    }
                }
            });
        });
    action
}

/// Draw the rename preview: every affected file and its changed lines.
pub fn show_rename_preview(
    ctx: &egui::Context,
    preview: &RenamePreviewUi,
    theme: &Theme,
) -> RenamePreviewAction {
    let screen = ctx.content_rect();
    let width = 700.0f32.min(screen.width() - 60.0);
    let total_edits: usize = preview.files.iter().map(|f| f.edits).sum();
    let mut action = RenamePreviewAction::None;
    egui::Area::new(Id::unique("lsp-rename-scrim"))
        .order(Order::Foreground)
        .fixed_pos(screen.left_top())
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(120));
            if resp.clicked() {
                action = RenamePreviewAction::Cancel;
            }
        });
    egui::Area::new(Id::unique("lsp-rename-preview"))
        .order(Order::Foreground)
        .fixed_pos(pos2(
            screen.center().x - width / 2.0,
            (screen.top() + 60.0).max(screen.top() + 20.0),
        ))
        .show(ctx, |ui| {
            popup_frame(theme).show(ui, |ui| {
                ui.set_width(width - 20.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Rename '{}' to '{}'",
                            preview.word, preview.new_name
                        ))
                        .font(theme::ui_medium(13.0))
                        .color(theme.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(if preview.from_lsp { "LSP" } else { "fallback" })
                                .size(10.5)
                                .color(theme.text_faint),
                        );
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{} files · {} edits{}",
                        preview.files.len(),
                        total_edits,
                        if preview.from_lsp {
                            ""
                        } else {
                            " · project-wide regex"
                        }
                    ))
                    .size(11.0)
                    .color(theme.text_dim),
                );
                ui.add_space(6.0);
                let max_h = (screen.height() - 220.0).max(140.0);
                egui::ScrollArea::vertical()
                    .id_salt("lsp-rename-scroll")
                    .max_height(max_h)
                    .show(ui, |ui| {
                        for file in &preview.files {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("{}  ({} edits)", file.rel, file.edits))
                                    .font(theme::ui_medium(11.5))
                                    .color(theme.text),
                            );
                            for change in &file.changes {
                                if let Some(old) = &change.old {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{:>4} - {}", change.line, old))
                                                .font(theme::mono_font(11.5))
                                                .color(theme.red),
                                        )
                                        .wrap(),
                                    );
                                }
                                if let Some(new) = &change.new {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{:>4} + {}", change.line, new))
                                                .font(theme::mono_font(11.5))
                                                .color(theme.green),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                        }
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if crate::ui::primary_button(ui, "Apply Rename", None, theme).clicked() {
                        action = RenamePreviewAction::Apply;
                    }
                    if crate::ui::secondary_button(ui, "Cancel", theme).clicked() {
                        action = RenamePreviewAction::Cancel;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        action = RenamePreviewAction::Apply;
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        action = RenamePreviewAction::Cancel;
                    }
                });
            });
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}});
        let bytes = encode_message(&message);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.starts_with("Content-Length: "));
        assert!(text.contains("\r\n\r\n"));
        let mut reader = std::io::Cursor::new(bytes);
        let parsed = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(parsed, message);
    }

    #[test]
    fn frames_skip_stray_lines_and_read_several() {
        let mut bytes = b"noise line\n".to_vec();
        bytes.extend(encode_message(&json!({"id": 1})));
        bytes.extend(encode_message(&json!({"id": 2, "result": {"ok": true}})));
        let mut reader = std::io::Cursor::new(bytes);
        assert_eq!(
            read_message(&mut reader).unwrap().unwrap(),
            json!({"id": 1})
        );
        assert_eq!(
            read_message(&mut reader).unwrap().unwrap(),
            json!({"id": 2, "result": {"ok": true}})
        );
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn uri_round_trip() {
        let path = PathBuf::from("C:/Users/Test/my file.rs");
        let uri = path_to_uri(&path);
        assert!(uri.starts_with("file:///C:/Users/Test/my%20file.rs"));
        let back = uri_to_path(&uri).unwrap();
        #[cfg(windows)]
        assert_eq!(back, PathBuf::from(r"C:\Users\Test\my file.rs"));
        #[cfg(not(windows))]
        assert_eq!(back, path);
    }

    #[test]
    fn utf16_columns_map_to_chars() {
        let line = "let 😀 = 1;";
        assert_eq!(utf16_col(line, 4), 4);
        assert_eq!(utf16_col(line, 5), 6);
        assert_eq!(char_col_from_utf16(line, 6), 5);
    }

    #[test]
    fn text_edits_apply_in_reverse_order() {
        let text = "fn foo() {\n    foo();\n}\n";
        let edits = vec![
            TextEdit {
                range: Range {
                    start: Position {
                        line: 0,
                        character: 3,
                    },
                    end: Position {
                        line: 0,
                        character: 6,
                    },
                },
                new_text: "bar".into(),
            },
            TextEdit {
                range: Range {
                    start: Position {
                        line: 1,
                        character: 4,
                    },
                    end: Position {
                        line: 1,
                        character: 7,
                    },
                },
                new_text: "bar".into(),
            },
        ];
        assert_eq!(
            apply_text_edits(text, &edits),
            "fn bar() {\n    bar();\n}\n"
        );
    }

    #[test]
    fn workspace_edit_reads_both_change_shapes() {
        let value = json!({
            "changes": { "file:///C:/ws/a.rs": [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "x"}
            ]},
            "documentChanges": [
                {"textDocument": {"uri": "file:///C:/ws/b.rs", "version": 1}, "edits": [
                    {"range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 5}}, "newText": "y"}
                ]}
            ]
        });
        let edit = WorkspaceEdit::from_json(&value);
        assert_eq!(edit.files.len(), 2);
        assert_eq!(edit.edit_count(), 2);
    }

    #[test]
    fn preview_lists_changed_lines() {
        let edit = WorkspaceEdit {
            files: vec![(
                "file:///C:/ws/a.rs".into(),
                vec![TextEdit {
                    range: Range {
                        start: Position {
                            line: 1,
                            character: 4,
                        },
                        end: Position {
                            line: 1,
                            character: 7,
                        },
                    },
                    new_text: "bar".into(),
                }],
            )],
        };
        let files = preview_workspace_edit(&edit, None, &|_| {
            Some("fn main() {\n    foo();\n}\n".to_string())
        });
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].changes.len(), 1);
        assert_eq!(files[0].changes[0].old.as_deref(), Some("    foo();"));
        assert_eq!(files[0].changes[0].new.as_deref(), Some("    bar();"));
    }

    #[test]
    fn fallback_word_rename_respects_boundaries() {
        let (text, count) = rename_word_in_text("foo foobar bar_foo foo;", "foo", "baz");
        assert_eq!(count, 2);
        assert_eq!(text, "baz foobar bar_foo baz;");
    }

    #[test]
    fn hover_and_signature_and_actions_parse() {
        let hover = json!({"contents": {"kind": "markdown", "value": "```rust\nfn main()\n```"}});
        assert_eq!(hover_text(&hover).unwrap(), "```rust\nfn main()\n```");
        let sig = json!({
            "signatures": [{"label": "fn add(a: i32, b: i32) -> i32", "parameters": [{"label": "a: i32"}, {"label": "b: i32"}]}],
            "activeSignature": 0,
            "activeParameter": 1
        });
        let help = parse_signature_help(&sig).unwrap();
        assert_eq!(help.signatures[0].parameters.len(), 2);
        assert_eq!(help.active_parameter, 1);
        let actions = parse_code_actions(&json!([
            {"title": "Import foo", "kind": "quickfix", "isPreferred": true,
             "edit": {"changes": {"file:///C:/ws/a.rs": []}}},
            {"title": "No edit fix"}
        ]));
        assert_eq!(actions.len(), 2);
        assert!(actions[0].preferred);
        assert!(actions[0].edit.is_none());
    }

    #[test]
    fn diagnostics_become_problems_with_lsp_source() {
        let raw = vec![json!({
            "range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 7}},
            "severity": 1,
            "message": "cannot find value `x`"
        })];
        let diags = parse_diagnostics(
            Path::new("C:/ws/a.rs"),
            &raw,
            Some("fn main() {\n    x();\n}\n"),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!((diags[0].line, diags[0].col), (2, 5));
        assert!(diags[0].is_error());
        assert_eq!(diags[0].source.as_deref(), Some("LSP"));
    }

    #[test]
    fn language_detection_covers_the_four_servers() {
        assert_eq!(
            language_for_path(Path::new("a.rs")),
            Some(("rust", ServerKind::RustAnalyzer))
        );
        assert_eq!(
            language_for_path(Path::new("a.ts")),
            Some(("typescript", ServerKind::TypeScript))
        );
        assert_eq!(
            language_for_path(Path::new("a.js")),
            Some(("javascript", ServerKind::TypeScript))
        );
        assert_eq!(
            language_for_path(Path::new("a.py")),
            Some(("python", ServerKind::Pyright))
        );
        assert_eq!(
            language_for_path(Path::new("a.go")),
            Some(("go", ServerKind::Gopls))
        );
        assert!(language_for_path(Path::new("a.txt")).is_none());
        assert!(unsupported_message(Path::new("a.txt")).starts_with("No language server available"));
    }
}
