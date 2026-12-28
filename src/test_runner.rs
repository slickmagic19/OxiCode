//! Test runner: detect the project's test framework, find the test function
//! under the caret, build the exact command, stream its output off the UI
//! thread and keep the gutter marks that go with each run.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framework {
    Cargo,
    Npm,
    Jest,
    Vitest,
    Go,
    Pytest,
}

impl Framework {
    pub fn label(self) -> &'static str {
        match self {
            Framework::Cargo => "cargo test",
            Framework::Npm => "npm test",
            Framework::Jest => "npx jest",
            Framework::Vitest => "npx vitest run",
            Framework::Go => "go test",
            Framework::Pytest => "pytest",
        }
    }
}

/// Which script a package.json should run: its own `test` script, or jest /
/// vitest picked from what the scripts and dependencies mention.
fn package_framework(json: &Value) -> Framework {
    let scripts = json.get("scripts").and_then(|s| s.as_object());
    if let Some(scripts) = scripts {
        let mut has_test = false;
        for (key, value) in scripts {
            let value = value.as_str().unwrap_or("");
            if value.contains("vitest") {
                return Framework::Vitest;
            }
            if value.contains("jest") {
                return Framework::Jest;
            }
            if key == "test" {
                has_test = true;
            }
        }
        if has_test {
            return Framework::Npm;
        }
    }
    for section in ["devDependencies", "dependencies"] {
        let Some(deps) = json.get(section).and_then(|d| d.as_object()) else {
            continue;
        };
        if deps.contains_key("vitest") {
            return Framework::Vitest;
        }
        if deps.contains_key("jest") {
            return Framework::Jest;
        }
    }
    Framework::Npm
}

/// Walk up from `file` to the nearest project manifest and read the runner it
/// implies.
pub fn detect_framework(file: &Path) -> Option<(PathBuf, Framework)> {
    let mut dir = file.parent()?;
    loop {
        if dir.join("Cargo.toml").is_file() {
            return Some((dir.to_path_buf(), Framework::Cargo));
        }
        if dir.join("package.json").is_file() {
            let text = std::fs::read_to_string(dir.join("package.json")).unwrap_or_default();
            let framework = serde_json::from_str::<Value>(&text)
                .map(|json| package_framework(&json))
                .unwrap_or(Framework::Npm);
            return Some((dir.to_path_buf(), framework));
        }
        if dir.join("go.mod").is_file() {
            return Some((dir.to_path_buf(), Framework::Go));
        }
        if ["pyproject.toml", "pytest.ini", "setup.py", "setup.cfg"]
            .iter()
            .any(|name| dir.join(name).is_file())
        {
            return Some((dir.to_path_buf(), Framework::Pytest));
        }
        dir = dir.parent()?;
    }
}

/// Runner for the active file: the nearest manifest, falling back to the
/// file's own extension when no manifest is in reach.
pub fn detect_for_file(file: &Path) -> Option<(PathBuf, Framework)> {
    if let Some(found) = detect_framework(file) {
        return Some(found);
    }
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let dir = file.parent()?.to_path_buf();
    let framework = match ext.as_str() {
        "rs" => Framework::Cargo,
        "go" => Framework::Go,
        "py" => Framework::Pytest,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" => Framework::Npm,
        _ => return None,
    };
    Some((dir, framework))
}

/// A test function found in a source file. `line` is the 0-based declaration
/// line, which is also the gutter row the play marker sits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestFn {
    pub name: String,
    pub line: usize,
}

fn is_test_attr(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("#[")
        && (t.starts_with("#[test")
            || t.contains("::test")
            || t.starts_with("#[rstest")
            || t.contains("test_case"))
}

fn rust_fn_name(line: &str) -> Option<String> {
    let line = line.trim_start();
    let trimmed = line.trim_end();
    let idx = trimmed.find("fn ")?;
    let before = trimmed[..idx].trim_end();
    if !before.is_empty() {
        let qualifiers_only = before.split_whitespace().all(|word| {
            matches!(word, "pub" | "async" | "unsafe" | "const" | "extern")
                || word.starts_with("pub(")
        });
        if !qualifiers_only {
            return None;
        }
    }
    let rest = trimmed[idx + 3..].trim_start();
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        return None;
    }
    let after = rest[name.len()..].trim_start();
    if after.starts_with('(') || after.starts_with('<') {
        Some(name)
    } else {
        None
    }
}

fn has_rust_test_attr(lines: &[&str], fn_line: usize) -> bool {
    let mut i = fn_line;
    let mut seen = 0;
    while i > 0 && seen < 6 {
        i -= 1;
        seen += 1;
        let t = lines[i].trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        if t.starts_with("#[") {
            if is_test_attr(t) {
                return true;
            }
            continue;
        }
        break;
    }
    false
}

fn go_test_name(line: &str) -> Option<String> {
    let line = line.trim_start();
    let rest = line.strip_prefix("func ")?;
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if !name.starts_with("Test") || name.len() <= 4 {
        return None;
    }
    let after = rest[name.len()..].trim_start();
    after.starts_with('(').then_some(name)
}

fn python_test_name(line: &str) -> Option<String> {
    let line = line.trim_start();
    let rest = line.strip_prefix("def ")?.trim_start();
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if !name.starts_with("test") {
        return None;
    }
    let after = rest[name.len()..].trim_start();
    after.starts_with('(').then_some(name)
}

fn js_test_name(line: &str) -> Option<String> {
    let bytes = line.as_bytes();
    for pat in ["it(", "test("] {
        let mut from = 0;
        while let Some(pos) = line[from..].find(pat) {
            let at = from + pos;
            let boundary = at == 0
                || !(bytes[at - 1].is_ascii_alphanumeric()
                    || bytes[at - 1] == b'_'
                    || bytes[at - 1] == b'.');
            if boundary {
                let rest = line[at + pat.len()..].trim_start();
                if let Some(quote) = rest
                    .chars()
                    .next()
                    .filter(|c| matches!(c, '\'' | '"' | '`'))
                {
                    let body = &rest[1..];
                    if let Some(end) = body.find(quote) {
                        let name = &body[..end];
                        if !name.trim().is_empty() {
                            return Some(name.to_string());
                        }
                    }
                }
            }
            from = at + pat.len();
        }
    }
    None
}

/// Every test function declared in a file, in line order.
pub fn test_functions(lines: &[&str]) -> Vec<TestFn> {
    let mut out = Vec::new();
    for (i, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(name) = rust_fn_name(trimmed) {
            if has_rust_test_attr(lines, i) {
                out.push(TestFn { name, line: i });
            }
            continue;
        }
        if let Some(name) = go_test_name(trimmed) {
            out.push(TestFn { name, line: i });
            continue;
        }
        if let Some(name) = python_test_name(trimmed) {
            out.push(TestFn { name, line: i });
            continue;
        }
        if let Some(name) = js_test_name(raw) {
            out.push(TestFn { name, line: i });
        }
    }
    out
}

/// One source file that declares tests, with its runner and test functions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestFile {
    pub path: PathBuf,
    pub rel: String,
    pub framework: Framework,
    pub tests: Vec<TestFn>,
}

/// Every test file discovered under a workspace root, sorted by relative path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestTree {
    pub root: PathBuf,
    pub files: Vec<TestFile>,
}

impl TestTree {
    pub fn framework(&self) -> Option<Framework> {
        self.files.first().map(|f| f.framework)
    }

    pub fn test_count(&self) -> usize {
        self.files.iter().map(|f| f.tests.len()).sum()
    }
}

const MAX_TREE_FILES: usize = 4000;
const MAX_TREE_FILE_BYTES: u64 = 512 * 1024;

fn is_test_source(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "go" | "py" | "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs"
    )
}

fn skip_test_dir(name: &str) -> bool {
    matches!(
        name,
        "target"
            | "node_modules"
            | ".git"
            | "dist"
            | "build"
            | "out"
            | "vendor"
            | ".venv"
            | "venv"
            | "__pycache__"
            | ".next"
            | ".nuxt"
            | "coverage"
            | ".tox"
            | ".mypy_cache"
            | ".pytest_cache"
            | ".idea"
            | ".vscode"
            | "bin"
            | "obj"
    )
}

/// Scan the workspace for source files that declare tests, using the same
/// detection as the gutter runner. Heavy build and dependency folders are
/// skipped and the walk stops at [`MAX_TREE_FILES`] files.
pub fn discover_tree(root: &Path) -> TestTree {
    let mut files = Vec::new();
    scan_tree(root, root, 0, &mut files);
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    TestTree {
        root: root.to_path_buf(),
        files,
    }
}

fn scan_tree(root: &Path, dir: &Path, depth: usize, out: &mut Vec<TestFile>) {
    if depth > 12 || out.len() >= MAX_TREE_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if out.len() >= MAX_TREE_FILES {
            break;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if !skip_test_dir(name) {
                scan_tree(root, &path, depth + 1, out);
            }
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !is_test_source(&ext) {
            continue;
        }
        if std::fs::metadata(&path)
            .map(|m| m.len())
            .unwrap_or(u64::MAX)
            > MAX_TREE_FILE_BYTES
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        let tests = test_functions(&lines);
        if tests.is_empty() {
            continue;
        }
        let Some((_, framework)) = detect_for_file(&path) else {
            continue;
        };
        out.push(TestFile {
            path: path.clone(),
            rel: relative_unix(root, &path),
            framework,
            tests,
        });
    }
}

/// Narrow a tree to files whose path or tests whose name contain `query`
/// (case-insensitive). A file whose path matches keeps all of its tests.
pub fn filter_tree(tree: &TestTree, query: &str) -> TestTree {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return tree.clone();
    }
    let mut files = Vec::new();
    for file in &tree.files {
        if file.rel.to_ascii_lowercase().contains(&q) {
            files.push(file.clone());
            continue;
        }
        let tests: Vec<TestFn> = file
            .tests
            .iter()
            .filter(|t| t.name.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();
        if !tests.is_empty() {
            files.push(TestFile {
                tests,
                ..file.clone()
            });
        }
    }
    TestTree {
        root: tree.root.clone(),
        files,
    }
}

/// Decides when watch mode should launch the next run: after the previous run
/// finishes, wait `delay`, then signal once. Polling while a run is active keeps
/// the timer cleared.
pub struct WatchController {
    due: Option<Instant>,
    pub delay: Duration,
}

impl Default for WatchController {
    fn default() -> Self {
        Self {
            due: None,
            delay: Duration::from_millis(700),
        }
    }
}

impl WatchController {
    pub fn clear(&mut self) {
        self.due = None;
    }

    pub fn waiting(&self) -> bool {
        self.due.is_some()
    }

    /// `active` is true while a run is in flight. Returns true on the frame
    /// the watched target should be launched again.
    pub fn poll(&mut self, now: Instant, active: bool) -> bool {
        if active {
            self.due = None;
            return false;
        }
        match self.due {
            None => {
                self.due = Some(now + self.delay);
                false
            }
            Some(due) if now >= due => {
                self.due = None;
                true
            }
            Some(_) => false,
        }
    }
}

fn line_indent(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Whether `caret` (0-based) sits in the body of the declaration at `start`.
fn inside_body(lines: &[&str], start: usize, caret: usize) -> bool {
    if caret < start {
        return false;
    }
    let decl = lines.get(start).copied().unwrap_or("");
    let python =
        decl.trim_start().starts_with("def ") || decl.trim_start().starts_with("async def ");
    if python {
        if caret == start {
            return true;
        }
        let base = line_indent(decl);
        for (i, line) in lines.iter().enumerate().take(caret + 1).skip(start + 1) {
            if line.trim().is_empty() {
                continue;
            }
            let indent = line_indent(line);
            if i == caret {
                return indent > base;
            }
            if indent <= base {
                return false;
            }
        }
        return false;
    }
    let mut depth = 0i32;
    let mut opened = false;
    for (i, line) in lines.iter().enumerate().take(caret + 1).skip(start) {
        for ch in line.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        if i == caret {
            if caret == start && !opened {
                return true;
            }
            return depth > 0 || (opened && !line.contains('{') && !line.contains('}'));
        }
        if opened && depth <= 0 {
            return false;
        }
    }
    false
}

/// The test function that contains the caret line, if there is one.
pub fn test_at(lines: &[&str], caret: usize) -> Option<TestFn> {
    let fns = test_functions(lines);
    let candidate = fns.iter().rev().find(|f| f.line <= caret)?;
    inside_body(lines, candidate.line, caret).then(|| candidate.clone())
}

/// A ready-to-spawn command and the folder it runs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl CommandSpec {
    pub fn display(&self) -> String {
        let mut out = self.program.clone();
        for arg in &self.args {
            out.push(' ');
            if arg.contains(' ') {
                out.push('"');
                out.push_str(arg);
                out.push('"');
            } else {
                out.push_str(arg);
            }
        }
        out
    }

    /// `std::process::Command` with piped output and no console window; npm
    /// and npx are `.cmd` shims on Windows, so they go through `cmd /C`.
    pub fn command(&self) -> Command {
        let mut cmd;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            if matches!(self.program.as_str(), "npm" | "npx") {
                cmd = Command::new("cmd");
                cmd.arg("/C").arg(&self.program).args(&self.args);
            } else {
                cmd = Command::new(&self.program);
                cmd.args(&self.args);
            }
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        {
            cmd = Command::new(&self.program);
            cmd.args(&self.args);
        }
        cmd.current_dir(&self.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
}

fn relative_unix(root: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(root).unwrap_or(file);
    let text = rel.to_string_lossy().replace('\\', "/");
    text.trim_start_matches("./").to_string()
}

/// The exact command for the framework. `test` names one test function, or
/// `None` runs the whole suite.
pub fn build_command(
    framework: Framework,
    root: &Path,
    file: Option<&Path>,
    test: Option<&str>,
) -> CommandSpec {
    let (program, args): (&str, Vec<String>) = match framework {
        Framework::Cargo => {
            let mut args = vec!["test".to_string()];
            if let Some(target) = file.and_then(|f| cargo_integration_target(root, f)) {
                args.push("--test".to_string());
                args.push(target);
            }
            if let Some(name) = test {
                args.push(name.to_string());
            }
            args.push("--".to_string());
            args.push("--nocapture".to_string());
            ("cargo", args)
        }
        Framework::Npm => {
            let mut args = vec!["test".to_string()];
            if let Some(name) = test {
                args.push("--".to_string());
                args.push(name.to_string());
            }
            ("npm", args)
        }
        Framework::Jest => {
            let mut args = vec!["jest".to_string()];
            if let Some(path) = file {
                args.push("--testPathPattern".to_string());
                args.push(relative_unix(root, path));
            }
            if let Some(name) = test {
                args.push("-t".to_string());
                args.push(name.to_string());
            }
            ("npx", args)
        }
        Framework::Vitest => {
            let mut args = vec!["vitest".to_string(), "run".to_string()];
            if let Some(path) = file {
                args.push("--testPathPattern".to_string());
                args.push(relative_unix(root, path));
            }
            if let Some(name) = test {
                args.push("-t".to_string());
                args.push(name.to_string());
            }
            ("npx", args)
        }
        Framework::Go => {
            let mut args = vec!["test".to_string()];
            let pkg = match file {
                Some(path) => go_package(root, path),
                None => "./...".to_string(),
            };
            match test {
                Some(name) => {
                    args.push("-run".to_string());
                    args.push(format!("^{name}$"));
                }
                None => {
                    args.push("-v".to_string());
                }
            }
            args.push(pkg);
            ("go", args)
        }
        Framework::Pytest => {
            let mut args = vec!["-m".to_string(), "pytest".to_string()];
            match (test, file) {
                (Some(name), Some(path)) => {
                    args.push(format!("{}::{name}", relative_unix(root, path)));
                    args.push("-s".to_string());
                }
                (Some(name), None) => {
                    args.push("-k".to_string());
                    args.push(name.to_string());
                }
                (None, _) => {}
            }
            ("python", args)
        }
    };
    CommandSpec {
        program: program.to_string(),
        args,
        cwd: root.to_path_buf(),
    }
}

/// Integration test target name (`tests/math.rs` -> `math`) for cargo.
fn cargo_integration_target(root: &Path, file: &Path) -> Option<String> {
    let rel = relative_unix(root, file);
    let rest = rel.strip_prefix("tests/")?;
    let stem = rest.strip_suffix(".rs")?;
    if stem.is_empty() || stem.contains('/') {
        return None;
    }
    Some(stem.to_string())
}

/// Best-effort module filter for a unit test inside `src/`.
fn cargo_module_filter(root: &Path, file: &Path) -> Option<String> {
    let rel = relative_unix(root, file);
    let rest = rel.strip_prefix("src/")?.strip_suffix(".rs")?;
    let mut parts: Vec<&str> = rest.split('/').collect();
    if matches!(parts.last().copied(), Some("mod")) {
        parts.pop();
    }
    if matches!(parts.as_slice(), [] | ["lib"] | ["main"]) {
        return None;
    }
    Some(format!("{}::", parts.join("::")))
}

/// Package argument for `go test`: the directory of the test file as a
/// pattern relative to the module root.
fn go_package(root: &Path, file: &Path) -> String {
    let rel = relative_unix(root, file);
    match rel.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() => format!("./{dir}"),
        _ => ".".to_string(),
    }
}

/// The runner implied by the manifests at the workspace root itself.
pub fn detect_root_framework(root: &Path) -> Option<Framework> {
    if root.join("Cargo.toml").is_file() {
        return Some(Framework::Cargo);
    }
    if root.join("package.json").is_file() {
        let text = std::fs::read_to_string(root.join("package.json")).unwrap_or_default();
        return Some(
            serde_json::from_str::<Value>(&text)
                .map(|json| package_framework(&json))
                .unwrap_or(Framework::Npm),
        );
    }
    if root.join("go.mod").is_file() {
        return Some(Framework::Go);
    }
    if ["pyproject.toml", "pytest.ini", "setup.py", "setup.cfg"]
        .iter()
        .any(|name| root.join(name).is_file())
    {
        return Some(Framework::Pytest);
    }
    None
}

/// Command that runs every test declared in one file.
pub fn build_file_command(framework: Framework, root: &Path, file: &Path) -> CommandSpec {
    let rel = relative_unix(root, file);
    let (program, args): (&str, Vec<String>) = match framework {
        Framework::Cargo => {
            let mut args = vec!["test".to_string()];
            if let Some(target) = cargo_integration_target(root, file) {
                args.push("--test".to_string());
                args.push(target);
            } else if let Some(module) = cargo_module_filter(root, file) {
                args.push(module);
            }
            args.push("--".to_string());
            args.push("--nocapture".to_string());
            ("cargo", args)
        }
        Framework::Npm => ("npm", vec!["test".to_string(), "--".to_string(), rel]),
        Framework::Jest => (
            "npx",
            vec!["jest".to_string(), "--testPathPattern".to_string(), rel],
        ),
        Framework::Vitest => (
            "npx",
            vec![
                "vitest".to_string(),
                "run".to_string(),
                "--testPathPattern".to_string(),
                rel,
            ],
        ),
        Framework::Go => (
            "go",
            vec!["test".to_string(), "-v".to_string(), go_package(root, file)],
        ),
        Framework::Pytest => (
            "python",
            vec![
                "-m".to_string(),
                "pytest".to_string(),
                rel,
                "-s".to_string(),
            ],
        ),
    };
    CommandSpec {
        program: program.to_string(),
        args,
        cwd: root.to_path_buf(),
    }
}

/// Command that runs the whole workspace test suite for a framework.
pub fn build_workspace_command(framework: Framework, root: &Path) -> CommandSpec {
    build_command(framework, root, None, None)
}

/// Pass/fail counts parsed from runner output.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
}

/// Add up every `<n> <word>` occurrence in a summary line.
fn count_before(text: &str, word: &str) -> usize {
    let mut total = 0;
    let mut rest = text;
    while let Some(pos) = rest.find(word) {
        let digits: String = rest[..pos]
            .trim_end()
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(n) = digits.parse::<usize>() {
            total += n;
        }
        rest = &rest[pos + word.len()..];
    }
    total
}

/// Per-test lines: Rust's `test name ... ok`, Go's `--- PASS: Name` and
/// pytest's `PASSED path::name`.
pub fn parse_results(lines: &[String]) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for line in lines {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("test ") {
            if let Some((name, tail)) = rest.split_once(" ... ") {
                let tail = tail.trim_start();
                if tail.starts_with("ok") {
                    out.push((name.trim().to_string(), true));
                } else if tail.starts_with("FAILED") {
                    out.push((name.trim().to_string(), false));
                }
            }
        } else if let Some(rest) = t.strip_prefix("--- PASS: ") {
            if let Some(name) = rest.split_whitespace().next() {
                out.push((name.to_string(), true));
            }
        } else if let Some(rest) = t.strip_prefix("--- FAIL: ") {
            if let Some(name) = rest.split_whitespace().next() {
                out.push((name.to_string(), false));
            }
        } else if let Some(rest) = t.strip_prefix("PASSED ") {
            out.push((rest.trim().to_string(), true));
        } else if let Some(rest) = t.strip_prefix("FAILED ") {
            let name = rest.split_whitespace().next().unwrap_or("").to_string();
            if !name.is_empty() {
                out.push((name, false));
            }
        } else if let Some(rest) = t.strip_prefix("FAIL ") {
            if let Some(name) = rest.split_whitespace().next() {
                if !name.contains('.') {
                    out.push((name.to_string(), false));
                }
            }
        }
    }
    out
}

/// Counts from any supported runner's output, falling back to counting
/// per-test result lines when the runner has no summary line.
pub fn parse_summary(lines: &[String]) -> Summary {
    let mut cargo = Summary::default();
    let mut cargo_seen = false;
    let mut jest = None;
    let mut pytest = None;
    for line in lines {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("test result:") {
            cargo_seen = true;
            cargo.passed += count_before(rest, "passed");
            cargo.failed += count_before(rest, "failed");
            cargo.ignored += count_before(rest, "ignored");
        } else if t.starts_with("Tests:") {
            jest = Some(Summary {
                passed: count_before(t, "passed"),
                failed: count_before(t, "failed"),
                ignored: count_before(t, "skipped") + count_before(t, "todo"),
            });
        } else if t.contains(" passed in")
            || t.contains(" failed in")
            || t.contains(" error in")
            || (t.starts_with('=') && (t.contains(" passed") || t.contains(" failed")))
        {
            let passed = count_before(t, "passed");
            let failed =
                count_before(t, "failed") + count_before(t, " error") + count_before(t, " errors");
            if passed > 0 || failed > 0 {
                pytest = Some(Summary {
                    passed,
                    failed,
                    ignored: count_before(t, "skipped") + count_before(t, "deselected"),
                });
            }
        }
    }
    if cargo_seen {
        return cargo;
    }
    if let Some(j) = jest {
        return j;
    }
    if let Some(p) = pytest {
        return p;
    }
    let mut summary = Summary::default();
    for (_, ok) in parse_results(lines) {
        if ok {
            summary.passed += 1;
        } else {
            summary.failed += 1;
        }
    }
    summary
}

/// Everything the panel needs to draw one run.
#[derive(Clone, Debug, Default)]
pub struct RunSnapshot {
    pub output: Vec<String>,
    pub done: bool,
    pub stopped: bool,
    pub success: Option<bool>,
    pub exit_code: Option<i32>,
    pub summary: Summary,
    pub results: Vec<(String, bool)>,
}

struct Shared {
    state: Mutex<RunSnapshot>,
    stopped: AtomicBool,
    pid: AtomicU32,
}

const MAX_OUTPUT_LINES: usize = 4000;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One test command running (or finished) on a worker thread. The UI polls
/// `snapshot()`; stopping kills the process tree.
pub struct TestRun {
    pub id: u64,
    pub command: String,
    pub label: String,
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    shared: Arc<Shared>,
}

impl TestRun {
    /// Spawn `spec` on a worker thread. Lines stream into the shared snapshot
    /// as they arrive; `repaint` wakes the UI whenever something changed.
    pub fn start(
        spec: CommandSpec,
        label: String,
        file: Option<PathBuf>,
        line: Option<usize>,
        repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> TestRun {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(Shared {
            state: Mutex::new(RunSnapshot::default()),
            stopped: AtomicBool::new(false),
            pid: AtomicU32::new(0),
        });
        let handle = shared.clone();
        let program = spec.program.clone();
        let command = spec.display();
        thread::spawn(move || {
            let mut cmd = spec.command();
            let mut child = match cmd.spawn() {
                Ok(child) => child,
                Err(err) => {
                    let mut st = handle.state.lock().unwrap();
                    st.output
                        .push(format!("failed to start `{program}`: {err}"));
                    st.done = true;
                    st.success = Some(false);
                    drop(st);
                    if let Some(repaint) = &repaint {
                        repaint();
                    }
                    return;
                }
            };
            handle.pid.store(child.id(), Ordering::Relaxed);
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let readers: Vec<_> = [
                stdout.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
                stderr.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            ]
            .into_iter()
            .flatten()
            .map(|stream| {
                let handle = handle.clone();
                let repaint = repaint.clone();
                thread::spawn(move || {
                    for line in BufReader::new(stream).lines() {
                        let Ok(line) = line else { break };
                        {
                            let mut st = handle.state.lock().unwrap();
                            st.output.push(line);
                            if st.output.len() > MAX_OUTPUT_LINES {
                                let excess = st.output.len() - MAX_OUTPUT_LINES;
                                st.output.drain(..excess);
                            }
                        }
                        if let Some(repaint) = &repaint {
                            repaint();
                        }
                    }
                })
            })
            .collect();
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => {
                        if handle.stopped.load(Ordering::Relaxed) {
                            let _ = child.kill();
                            let _ = child.wait();
                            break None;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break None,
                }
            };
            let stopped = handle.stopped.load(Ordering::Relaxed);
            {
                let mut st = handle.state.lock().unwrap();
                st.exit_code = status.and_then(|s| s.code());
                st.stopped = stopped;
                st.success = Some(status.map(|s| s.success()).unwrap_or(false) && !stopped);
                st.summary = parse_summary(&st.output);
                st.results = parse_results(&st.output);
                st.done = true;
            }
            if let Some(repaint) = &repaint {
                repaint();
            }
            // A stopped grandchild can hold the pipe open a moment longer; the
            // run is already reported as finished, so joining never blocks the UI.
            for reader in readers {
                let _ = reader.join();
            }
        });
        TestRun {
            id,
            command,
            label,
            file,
            line,
            shared,
        }
    }

    pub fn snapshot(&self) -> RunSnapshot {
        self.shared.state.lock().unwrap().clone()
    }

    pub fn is_done(&self) -> bool {
        self.shared.state.lock().unwrap().done
    }

    pub fn is_stopped(&self) -> bool {
        self.shared.stopped.load(Ordering::Relaxed)
    }

    /// Ask the worker to stop: flags it and, on Windows, kills the whole
    /// process tree so `cmd /C npm` does not leave its child alive.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Relaxed);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let pid = self.shared.pid.load(Ordering::Relaxed);
            if pid != 0 {
                let _ = Command::new("taskkill")
                    .args(["/F", "/T", "/PID", &pid.to_string()])
                    .creation_flags(0x0800_0000)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

// ---- gutter marks --------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkState {
    Running,
    Passed,
    Failed,
}

static MARKS: OnceLock<Mutex<HashMap<PathBuf, HashMap<usize, MarkState>>>> = OnceLock::new();

fn marks() -> &'static Mutex<HashMap<PathBuf, HashMap<usize, MarkState>>> {
    MARKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Record the state of the test declared on `line` (0-based) of `path`.
pub fn set_mark(path: &Path, line: usize, state: MarkState) {
    marks()
        .lock()
        .unwrap()
        .entry(path.to_path_buf())
        .or_default()
        .insert(line, state);
}

pub fn mark_for(path: &Path, line: usize) -> Option<MarkState> {
    marks()
        .lock()
        .unwrap()
        .get(path)
        .and_then(|file| file.get(&line).copied())
}

pub fn clear_marks(path: &Path) {
    marks().lock().unwrap().remove(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "oxicode-test-runner-{name}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_cargo_npm_jest_vitest_go_python() {
        let root = temp("detect");
        let rust_dir = root.join("rs/src");
        std::fs::create_dir_all(&rust_dir).unwrap();
        std::fs::write(root.join("rs/Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        let rust_file = rust_dir.join("lib.rs");
        std::fs::write(&rust_file, "fn x() {}\n").unwrap();
        let (found_root, fw) = detect_for_file(&rust_file).unwrap();
        assert_eq!(fw, Framework::Cargo);
        assert_eq!(found_root, root.join("rs"));

        let npm_dir = root.join("js-npm");
        std::fs::create_dir_all(&npm_dir).unwrap();
        std::fs::write(
            npm_dir.join("package.json"),
            r#"{"scripts":{"test":"node --test"}}"#,
        )
        .unwrap();
        let npm_file = npm_dir.join("index.js");
        std::fs::write(&npm_file, "").unwrap();
        assert_eq!(detect_for_file(&npm_file).unwrap().1, Framework::Npm);

        let jest_dir = root.join("js-jest");
        std::fs::create_dir_all(&jest_dir).unwrap();
        std::fs::write(
            jest_dir.join("package.json"),
            r#"{"scripts":{"test":"jest --watch"},"devDependencies":{"jest":"^29"}}"#,
        )
        .unwrap();
        let jest_file = jest_dir.join("a.test.ts");
        std::fs::write(&jest_file, "").unwrap();
        assert_eq!(detect_for_file(&jest_file).unwrap().1, Framework::Jest);

        let vitest_dir = root.join("js-vitest");
        std::fs::create_dir_all(&vitest_dir).unwrap();
        std::fs::write(
            vitest_dir.join("package.json"),
            r#"{"scripts":{"test":"vitest run"},"devDependencies":{"vitest":"^1"}}"#,
        )
        .unwrap();
        let vitest_file = vitest_dir.join("a.test.ts");
        std::fs::write(&vitest_file, "").unwrap();
        assert_eq!(detect_for_file(&vitest_file).unwrap().1, Framework::Vitest);

        let go_dir = root.join("go");
        std::fs::create_dir_all(&go_dir).unwrap();
        std::fs::write(go_dir.join("go.mod"), "module example.com/x\n").unwrap();
        let go_file = go_dir.join("x_test.go");
        std::fs::write(&go_file, "").unwrap();
        assert_eq!(detect_for_file(&go_file).unwrap().1, Framework::Go);

        let py_dir = root.join("py");
        std::fs::create_dir_all(&py_dir).unwrap();
        std::fs::write(py_dir.join("pyproject.toml"), "[tool.pytest.ini_options]\n").unwrap();
        let py_file = py_dir.join("test_x.py");
        std::fs::write(&py_file, "").unwrap();
        assert_eq!(detect_for_file(&py_file).unwrap().1, Framework::Pytest);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_rust_test_names_and_attrs() {
        let src = "\
fn helper() {}

#[test]
fn adds_two_numbers() {
    assert_eq!(1 + 1, 2);
}

#[tokio::test(flavor = \"multi_thread\")]
async fn streams_events() {
    let _ = 1;
}

#[test]
#[ignore]
fn skipped_for_now() {}
";
        let lines: Vec<&str> = src.lines().collect();
        let fns = test_functions(&lines);
        let names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["adds_two_numbers", "streams_events", "skipped_for_now"]
        );
    }

    #[test]
    fn extracts_go_python_and_js_names() {
        let go = "package x\n\nfunc TestAdd(t *testing.T) {\n}\n\nfunc helper() {}\n";
        let go_lines: Vec<&str> = go.lines().collect();
        let fns = test_functions(&go_lines);
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "TestAdd");
        assert_eq!(fns[0].line, 2);

        let py = "def helper():\n    pass\n\ndef test_parse():\n    assert True\n";
        let py_lines: Vec<&str> = py.lines().collect();
        let fns = test_functions(&py_lines);
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "test_parse");
        assert_eq!(fns[0].line, 3);

        let js = "describe(\"math\", () => {\n  it(\"adds\", () => { expect(1).toBe(1); });\n  test('subtracts', () => {});\n});\n";
        let js_lines: Vec<&str> = js.lines().collect();
        let fns = test_functions(&js_lines);
        let names: Vec<&str> = fns.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["adds", "subtracts"]);
    }

    #[test]
    fn finds_the_test_under_the_caret() {
        let src = "\
fn helper() {}

#[test]
fn first_test() {
    let a = 1;
    assert_eq!(a, 1);
}

fn other() {}

#[test]
fn second_test() {
    assert!(true);
}
";
        let lines: Vec<&str> = src.lines().collect();
        assert_eq!(
            test_at(&lines, 4).map(|t| t.name),
            Some("first_test".to_string())
        );
        assert_eq!(
            test_at(&lines, 5).map(|t| t.name),
            Some("first_test".to_string())
        );
        assert_eq!(test_at(&lines, 8), None);
        assert_eq!(
            test_at(&lines, 11).map(|t| t.name),
            Some("second_test".to_string())
        );
        assert_eq!(test_at(&lines, 0), None);

        let py = "def test_one():\n    assert 1\n\ndef helper():\n    pass\n";
        let py_lines: Vec<&str> = py.lines().collect();
        assert_eq!(
            test_at(&py_lines, 1).map(|t| t.name),
            Some("test_one".to_string())
        );
    }

    #[test]
    fn builds_the_exact_commands() {
        let root = Path::new("/proj");
        let cargo = build_command(Framework::Cargo, root, None, Some("adds_two"));
        assert_eq!(cargo.display(), "cargo test adds_two -- --nocapture");
        assert_eq!(cargo.cwd, root);

        let cargo_all = build_command(Framework::Cargo, root, None, None);
        assert_eq!(cargo_all.display(), "cargo test -- --nocapture");

        let npm = build_command(Framework::Npm, root, None, Some("math adds"));
        assert_eq!(npm.display(), "npm test -- \"math adds\"");

        let jest = build_command(Framework::Jest, root, None, Some("adds"));
        assert_eq!(jest.args, vec!["jest", "-t", "adds"]);

        let vitest = build_command(Framework::Vitest, root, None, None);
        assert_eq!(vitest.args, vec!["vitest", "run"]);

        let py = build_command(
            Framework::Pytest,
            root,
            Some(Path::new("/proj/tests/test_math.py")),
            Some("test_add"),
        );
        assert_eq!(
            py.display(),
            "python -m pytest tests/test_math.py::test_add -s"
        );

        let go = build_command(Framework::Go, root, None, Some("TestAdd"));
        assert_eq!(go.display(), "go test -run ^TestAdd$ ./...");
    }

    #[test]
    fn parses_cargo_jest_pytest_and_go_counts() {
        let cargo: Vec<String> = [
            "running 3 tests",
            "test a ... ok",
            "test b ... FAILED",
            "test c ... ignored",
            "test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            parse_summary(&cargo),
            Summary {
                passed: 1,
                failed: 1,
                ignored: 1
            }
        );

        let jest: Vec<String> = vec!["Tests:       1 failed, 2 passed, 3 total".to_string()];
        assert_eq!(
            parse_summary(&jest),
            Summary {
                passed: 2,
                failed: 1,
                ignored: 0
            }
        );

        let pytest: Vec<String> = vec!["=== 2 passed, 1 failed in 0.12s ===".to_string()];
        assert_eq!(
            parse_summary(&pytest),
            Summary {
                passed: 2,
                failed: 1,
                ignored: 0
            }
        );

        let go: Vec<String> = ["--- PASS: TestAdd (0.00s)", "--- FAIL: TestSub (0.00s)"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            parse_summary(&go),
            Summary {
                passed: 1,
                failed: 1,
                ignored: 0
            }
        );
    }

    #[test]
    fn parses_per_test_results() {
        let out: Vec<String> = [
            "test tests::first_test ... ok",
            "test tests::second_test ... FAILED",
            "--- PASS: TestGo (0.00s)",
            "--- FAIL: TestGoTwo (0.00s)",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let results = parse_results(&out);
        assert_eq!(
            results,
            vec![
                ("tests::first_test".to_string(), true),
                ("tests::second_test".to_string(), false),
                ("TestGo".to_string(), true),
                ("TestGoTwo".to_string(), false),
            ]
        );
    }

    fn wait_done(run: &TestRun, millis: u64) -> RunSnapshot {
        let deadline = std::time::Instant::now() + Duration::from_millis(millis);
        loop {
            let snap = run.snapshot();
            if snap.done {
                return snap;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "runner did not finish in {millis} ms"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(windows)]
    fn echo_spec(script: &str) -> CommandSpec {
        let dir = temp("stub-echo");
        let bat = dir.join("run.bat");
        let crlf = script.replace('\n', "\r\n");
        std::fs::write(&bat, format!("@echo off\r\n{crlf}\r\n")).unwrap();
        CommandSpec {
            program: "cmd".to_string(),
            args: vec!["/C".to_string(), bat.to_string_lossy().to_string()],
            cwd: dir,
        }
    }

    #[cfg(not(windows))]
    fn echo_spec(script: &str) -> CommandSpec {
        let dir = temp("stub-echo");
        let sh = dir.join("run.sh");
        std::fs::write(&sh, format!("#!/bin/sh\n{script}\n")).unwrap();
        CommandSpec {
            program: "sh".to_string(),
            args: vec![sh.to_string_lossy().to_string()],
            cwd: dir,
        }
    }

    #[test]
    fn stub_runner_streams_lines_and_parses_summary() {
        let spec = echo_spec(
            "echo test adds_one ... ok\necho test adds_two ... FAILED\necho test result: FAILED. 1 passed; 1 failed; 0 ignored\nexit /b 1",
        );
        let run = TestRun::start(spec, "stub".into(), None, None, None);
        let snap = wait_done(&run, 10_000);
        assert_eq!(snap.success, Some(false));
        assert_eq!(snap.exit_code, Some(1));
        assert!(snap
            .output
            .iter()
            .any(|l| l.contains("test adds_one ... ok")));
        assert_eq!(
            snap.summary,
            Summary {
                passed: 1,
                failed: 1,
                ignored: 0
            }
        );
        assert_eq!(
            snap.results,
            vec![
                ("adds_one".to_string(), true),
                ("adds_two".to_string(), false)
            ]
        );
    }

    #[test]
    fn stub_runner_reports_clean_exit_status() {
        let spec = echo_spec("echo ok\nexit /b 3");
        let run = TestRun::start(spec, "stub-exit".into(), None, None, None);
        let snap = wait_done(&run, 10_000);
        assert_eq!(snap.success, Some(false));
        assert_eq!(snap.exit_code, Some(3));
    }

    #[test]
    fn runner_stops_a_long_command() {
        #[cfg(windows)]
        let spec = CommandSpec {
            program: "cmd".to_string(),
            args: vec!["/C".to_string(), "ping -n 30 127.0.0.1 > nul".to_string()],
            cwd: std::env::temp_dir(),
        };
        #[cfg(not(windows))]
        let spec = CommandSpec {
            program: "sleep".to_string(),
            args: vec!["30".to_string()],
            cwd: std::env::temp_dir(),
        };
        let run = TestRun::start(spec, "stub-stop".into(), None, None, None);
        thread::sleep(Duration::from_millis(150));
        assert!(!run.is_done());
        run.stop();
        let snap = wait_done(&run, 10_000);
        assert_eq!(snap.success, Some(false));
        assert!(snap.stopped);
    }

    #[test]
    fn gutter_marks_round_trip() {
        let path = PathBuf::from("C:/tmp/oxicode-marks-sample.rs");
        clear_marks(&path);
        assert_eq!(mark_for(&path, 3), None);
        set_mark(&path, 3, MarkState::Running);
        assert_eq!(mark_for(&path, 3), Some(MarkState::Running));
        set_mark(&path, 3, MarkState::Passed);
        assert_eq!(mark_for(&path, 3), Some(MarkState::Passed));
        set_mark(&path, 7, MarkState::Failed);
        assert_eq!(mark_for(&path, 7), Some(MarkState::Failed));
        clear_marks(&path);
        assert_eq!(mark_for(&path, 3), None);
    }
}
