//! Compiler diagnostics without a language server: run the project's own
//! checker and turn its report into clickable problems.

use regex_lite::Regex;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub path: PathBuf,
    /// 1-based line.
    pub line: usize,
    /// 1-based column.
    pub col: usize,
    pub severity: Severity,
    pub message: String,
    /// Which tool reported the problem, when it is not the built-in checker
    /// (for example the `LSP` language server tag).
    pub source: Option<String>,
}

impl Diagnostic {
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// Combine problems from several tools (checker, LSP, linters) into one list,
/// keeping each entry's source tag and dropping exact duplicates.
pub fn merge_problems(
    groups: impl IntoIterator<Item = Vec<Diagnostic>>,
) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = Vec::new();
    for group in groups {
        for problem in group {
            if !out.contains(&problem) {
                out.push(problem);
            }
        }
    }
    out
}

/// Which checker a folder gets, when it has one.
pub fn checker_for(workspace: &Path) -> Option<&'static str> {
    if workspace.join("Cargo.toml").exists() {
        Some("cargo check")
    } else if workspace.join("tsconfig.json").exists() {
        Some("tsc --noEmit")
    } else {
        None
    }
}

/// Run the folder's checker and parse the report. Blocking: call it off the
/// UI thread.
pub fn run(workspace: &Path) -> Vec<Diagnostic> {
    if workspace.join("Cargo.toml").exists() {
        let text = capture(
            Command::new("cargo").args(["check", "--message-format=short"]),
            workspace,
        );
        parse_rust(&text, workspace)
    } else if workspace.join("tsconfig.json").exists() {
        let text = capture(
            Command::new("npx")
                .args(["tsc", "--noEmit", "--pretty", "false"])
                .arg("--no-color"),
            workspace,
        );
        parse_tsc(&text, workspace)
    } else {
        Vec::new()
    }
}

fn capture(cmd: &mut Command, cwd: &Path) -> String {
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(out) => format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(_) => String::new(),
    }
}

/// `src/main.rs:12:5: error[E0425]: cannot find value`
pub fn parse_rust(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let pattern =
        Regex::new(r"^(.*?):(\d+):(\d+): (error|warning)(\[[^\]]+\])?: (.*)$").expect("pattern");
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(caps) = pattern.captures(line) {
            let path = workspace.join(caps.get(1).map(|m| m.as_str()).unwrap_or_default());
            out.push(Diagnostic {
                path,
                line: caps
                    .get(2)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1),
                col: caps
                    .get(3)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1),
                severity: match caps.get(4).map(|m| m.as_str()) {
                    Some("error") => Severity::Error,
                    _ => Severity::Warning,
                },
                message: caps
                    .get(6)
                    .map(|m| m.as_str())
                    .unwrap_or_default()
                    .to_string(),
                source: None,
            });
        }
    }
    out
}

/// `src/app.ts(12,5): error TS2322: Type 'string' is not assignable…`
pub fn parse_tsc(text: &str, workspace: &Path) -> Vec<Diagnostic> {
    let pattern =
        Regex::new(r"^(.*?)\((\d+),(\d+)\): (error|warning) (?:TS\d+: )?(.*)$").expect("pattern");
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(caps) = pattern.captures(line) {
            let path = workspace.join(caps.get(1).map(|m| m.as_str()).unwrap_or_default());
            out.push(Diagnostic {
                path,
                line: caps
                    .get(2)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1),
                col: caps
                    .get(3)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1),
                severity: match caps.get(4).map(|m| m.as_str()) {
                    Some("error") => Severity::Error,
                    _ => Severity::Warning,
                },
                message: caps
                    .get(5)
                    .map(|m| m.as_str())
                    .unwrap_or_default()
                    .to_string(),
                source: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_short_messages_become_problems() {
        let text = "   Compiling oxicode v0.1.19
src/main.rs:12:5: error[E0425]: cannot find value `x` in this scope
src/ui/mod.rs:40:1: warning: unused import
error: could not compile `oxicode` (bin `oxicode`) due to 1 previous error
";
        let found = parse_rust(text, Path::new("/ws"));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, Path::new("/ws/src/main.rs"));
        assert_eq!((found[0].line, found[0].col), (12, 5));
        assert!(found[0].is_error());
        assert!(found[0].message.contains("cannot find value"));
        assert_eq!(found[1].severity, Severity::Warning);
    }

    #[test]
    fn tsc_lines_become_problems() {
        let text =
            "src/app.ts(7,3): error TS2322: Type 'string' is not assignable to type 'number'.
src/lib.ts(1,1): warning TS6133: 'x' is declared but its value is never read.";
        let found = parse_tsc(text, Path::new("/ws"));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, Path::new("/ws/src/app.ts"));
        assert_eq!((found[0].line, found[0].col), (7, 3));
        assert_eq!(
            found[0].message,
            "Type 'string' is not assignable to type 'number'."
        );
        assert_eq!(found[1].severity, Severity::Warning);
    }

    #[test]
    fn a_folder_without_a_checker_has_none() {
        let dir = std::env::temp_dir().join(format!("oxicode-diag-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert!(checker_for(&dir).is_none());
        std::fs::write(dir.join("tsconfig.json"), "{}").expect("write");
        assert_eq!(checker_for(&dir), Some("tsc --noEmit"));
        std::fs::write(dir.join("Cargo.toml"), "[package]").expect("write");
        assert_eq!(checker_for(&dir), Some("cargo check"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
