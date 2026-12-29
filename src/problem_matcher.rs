//! Parse task output into Problems: rustc/cargo, tsc, eslint, gcc/clang and
//! the generic `path:line:col: error: message` shape.

use crate::diagnostics::{Diagnostic, Severity};
use regex_lite::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanResult {
    pub diagnostics: Vec<Diagnostic>,
    pub errors: usize,
    pub warnings: usize,
}

/// The Problems source tag for a task: the tool that produced the output when
/// the label or command names one, else the task label itself.
pub fn tool_tag(label: &str, command: &str) -> String {
    let hay = format!("{label} {command}").to_ascii_lowercase();
    if hay.contains("eslint") {
        "eslint".to_string()
    } else if hay.contains("tsc") || hay.contains("typescript") {
        "tsc".to_string()
    } else if hay.contains("rustc") || hay.contains("cargo") || hay.contains("clippy") {
        "rustc".to_string()
    } else if hay.contains("g++") || hay.contains("gcc") {
        "gcc".to_string()
    } else if hay.contains("clang") {
        "clang".to_string()
    } else {
        label.to_string()
    }
}

/// Format the inline footer under a finished task's terminal output.
pub fn summary_line(exit_code: Option<i32>, errors: usize, warnings: usize) -> String {
    let exit = exit_code
        .map(|code| format!("exit {code}"))
        .unwrap_or_else(|| "exit unknown".to_string());
    let err_word = if errors == 1 { "error" } else { "errors" };
    let warn_word = if warnings == 1 { "warning" } else { "warnings" };
    format!("{exit} · {errors} {err_word} · {warnings} {warn_word}")
}

fn rust_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(error|warning)(?:\[[^\]]+\])?:\s*(.+)$").expect("rust header pattern")
    })
}

fn rust_arrow_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^-->\s*(.+):(\d+):(\d+)$").expect("rust arrow pattern"))
}

fn tsc_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(.*?)\((\d+),(\d+)\):\s+(error|warning)\s+(?:TS\d+:\s*)?(.*)$")
            .expect("tsc pattern")
    })
}

fn eslint_row_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s+(\d+):(\d+)\s+(error|warning)\s+(.+?)\s*$").expect("eslint row pattern")
    })
}

fn generic_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(.*?):(\d+):(\d+):\s+(fatal error|error|warning)(?:\[[^\]]+\])?:\s+(.*)$")
            .expect("generic diagnostic pattern")
    })
}

fn severity_of(word: &str) -> Severity {
    if word.starts_with("error") || word.starts_with("fatal") {
        Severity::Error
    } else {
        Severity::Warning
    }
}

fn resolve_path(path: &str, workspace: &Path) -> PathBuf {
    let candidate = Path::new(path);
    if candidate.is_absolute() || workspace.as_os_str().is_empty() {
        candidate.to_path_buf()
    } else {
        workspace.join(candidate)
    }
}

fn lint_rule_message(rest: &str) -> String {
    let trimmed = rest.trim();
    if let Some(idx) = trimmed.rfind("  ") {
        let head = trimmed[..idx].trim();
        let tail = trimmed[idx..].trim();
        let rule_like = !tail.is_empty()
            && !head.is_empty()
            && tail
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '@' | '.'));
        if rule_like {
            return format!("{head} ({tail})");
        }
    }
    trimmed.to_string()
}

fn looks_like_eslint_file(raw: &str) -> Option<String> {
    if raw.starts_with(char::is_whitespace) {
        return None;
    }
    let line = raw.trim();
    if line.is_empty() || line.contains(": ") || line.contains("  ") {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    let exts = [
        ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".vue", ".svelte", ".html", ".css", ".scss",
        ".json",
    ];
    if exts.iter().any(|ext| lower.ends_with(ext)) {
        Some(line.to_string())
    } else {
        None
    }
}

/// Scan all task output for diagnostics. Relative paths resolve against
/// `workspace`.
pub fn scan_output(text: &str, source: &str, workspace: &Path) -> ScanResult {
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut pending_rust: Option<(Severity, String)> = None;
    let mut eslint_file: Option<String> = None;

    let push = |diag: Diagnostic, out: &mut Vec<Diagnostic>| {
        if !out.contains(&diag) {
            out.push(diag);
        }
    };

    for raw in text.lines() {
        let trimmed = raw.trim();
        if let Some((sev, message)) = pending_rust.take() {
            if let Some(caps) = rust_arrow_re().captures(trimmed) {
                let path = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
                let line = caps
                    .get(2)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1);
                let col = caps
                    .get(3)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1);
                push(
                    Diagnostic {
                        path: resolve_path(path, workspace),
                        line,
                        col,
                        severity: sev,
                        message,
                        source: Some(source.to_string()),
                    },
                    &mut diagnostics,
                );
                continue;
            }
        }

        if let Some(caps) = rust_header_re().captures(trimmed) {
            let sev = severity_of(caps.get(1).map(|m| m.as_str()).unwrap_or_default());
            let message = caps
                .get(2)
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
            pending_rust = Some((sev, message));
            continue;
        }

        if let Some(caps) = tsc_re().captures(trimmed) {
            let path = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
            let line = caps
                .get(2)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1);
            let col = caps
                .get(3)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1);
            let sev = severity_of(caps.get(4).map(|m| m.as_str()).unwrap_or_default());
            let message = caps
                .get(5)
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
            eslint_file = None;
            push(
                Diagnostic {
                    path: resolve_path(path, workspace),
                    line,
                    col,
                    severity: sev,
                    message,
                    source: Some(source.to_string()),
                },
                &mut diagnostics,
            );
            continue;
        }

        if let Some(caps) = eslint_row_re().captures(raw) {
            if let Some(file) = eslint_file.clone() {
                let line = caps
                    .get(1)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1);
                let col = caps
                    .get(2)
                    .and_then(|m| m.as_str().parse::<usize>().ok())
                    .unwrap_or(1);
                let sev = severity_of(caps.get(3).map(|m| m.as_str()).unwrap_or_default());
                let rest = caps.get(4).map(|m| m.as_str()).unwrap_or_default();
                push(
                    Diagnostic {
                        path: resolve_path(&file, workspace),
                        line,
                        col,
                        severity: sev,
                        message: lint_rule_message(rest),
                        source: Some(source.to_string()),
                    },
                    &mut diagnostics,
                );
                continue;
            }
        }

        if let Some(file) = looks_like_eslint_file(raw) {
            eslint_file = Some(file);
            continue;
        }

        if trimmed.is_empty() {
            eslint_file = None;
            continue;
        }

        if let Some(caps) = generic_re().captures(trimmed) {
            let path = caps.get(1).map(|m| m.as_str()).unwrap_or_default();
            let line = caps
                .get(2)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1);
            let col = caps
                .get(3)
                .and_then(|m| m.as_str().parse::<usize>().ok())
                .unwrap_or(1);
            let sev = severity_of(caps.get(4).map(|m| m.as_str()).unwrap_or_default());
            let message = caps
                .get(5)
                .map(|m| m.as_str().trim().to_string())
                .unwrap_or_default();
            push(
                Diagnostic {
                    path: resolve_path(path, workspace),
                    line,
                    col,
                    severity: sev,
                    message,
                    source: Some(source.to_string()),
                },
                &mut diagnostics,
            );
            continue;
        }
    }

    let errors = diagnostics.iter().filter(|d| d.is_error()).count();
    let warnings = diagnostics.len() - errors;
    ScanResult {
        diagnostics,
        errors,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rustc_full_messages_become_problems() {
        let text = "\
   Compiling demo v0.1.0
error[E0425]: cannot find value `x` in this scope
 --> src/main.rs:12:5
  |
12 |     let y = x;
   |             ^ not found in this scope
warning: unused variable: `y`
 --> src/lib.rs:3:9
error: could not compile `demo` (bin \"demo\") due to 1 previous error
";
        let found = scan_output(text, "rustc", Path::new("/ws"));
        assert_eq!(found.diagnostics.len(), 2);
        assert_eq!(found.diagnostics[0].path, PathBuf::from("/ws/src/main.rs"));
        assert_eq!(
            (found.diagnostics[0].line, found.diagnostics[0].col),
            (12, 5)
        );
        assert_eq!(found.diagnostics[0].severity, Severity::Error);
        assert_eq!(
            found.diagnostics[0].message,
            "cannot find value `x` in this scope"
        );
        assert_eq!(found.diagnostics[0].source.as_deref(), Some("rustc"));
        assert_eq!(found.diagnostics[1].severity, Severity::Warning);
        assert_eq!(found.diagnostics[1].path, PathBuf::from("/ws/src/lib.rs"));
        assert_eq!(found.errors, 1);
        assert_eq!(found.warnings, 1);
    }

    #[test]
    fn tsc_lines_become_problems() {
        let text = "\
src/app.ts(7,3): error TS2322: Type 'string' is not assignable to type 'number'.
src/lib.ts(1,1): warning TS6133: 'x' is declared but its value is never read.
";
        let found = scan_output(text, "tsc", Path::new("/ws"));
        assert_eq!(found.diagnostics.len(), 2);
        assert_eq!(found.diagnostics[0].path, PathBuf::from("/ws/src/app.ts"));
        assert_eq!(
            (found.diagnostics[0].line, found.diagnostics[0].col),
            (7, 3)
        );
        assert_eq!(
            found.diagnostics[0].message,
            "Type 'string' is not assignable to type 'number'."
        );
        assert_eq!(found.diagnostics[1].severity, Severity::Warning);
        assert_eq!(found.errors, 1);
        assert_eq!(found.warnings, 1);
    }

    #[test]
    fn eslint_stylish_output_become_problems() {
        let text = "\
/ws/src/app.js
   1:10  error    'foo' is defined but never used  no-unused-vars
   4:5   warning  Unexpected console statement        no-console

/ws/src/util.js
   2:1   error  Parsing error: Unexpected token
";
        let found = scan_output(text, "eslint", Path::new("/ws"));
        assert_eq!(found.diagnostics.len(), 3);
        assert_eq!(found.diagnostics[0].path, PathBuf::from("/ws/src/app.js"));
        assert_eq!(
            (found.diagnostics[0].line, found.diagnostics[0].col),
            (1, 10)
        );
        assert_eq!(found.diagnostics[0].severity, Severity::Error);
        assert_eq!(
            found.diagnostics[0].message,
            "'foo' is defined but never used (no-unused-vars)"
        );
        assert_eq!(found.diagnostics[1].severity, Severity::Warning);
        assert_eq!(found.diagnostics[1].path, PathBuf::from("/ws/src/app.js"));
        assert_eq!(found.diagnostics[2].path, PathBuf::from("/ws/src/util.js"));
        assert_eq!(found.errors, 2);
        assert_eq!(found.warnings, 1);
    }

    #[test]
    fn eslint_relative_file_paths_resolve_against_workspace() {
        let text = "src/app.js\n  2:4  error  bad thing  no-bad\n";
        let found = scan_output(text, "eslint", Path::new("/ws"));
        assert_eq!(found.diagnostics.len(), 1);
        assert_eq!(found.diagnostics[0].path, PathBuf::from("/ws/src/app.js"));
    }

    #[test]
    fn generic_and_gcc_lines_become_problems() {
        let text = "\
src/main.rs:12:5: error[E0425]: cannot find value `x` in this scope
main.c:10:5: warning: unused variable 'x' [-Wunused-variable]
src/parse.c:3:1: fatal error: missing.h: No such file or directory
foo.rs:9:2: note: this is not a problem
";
        let found = scan_output(text, "gcc", Path::new("/ws"));
        assert_eq!(found.diagnostics.len(), 3);
        assert_eq!(found.diagnostics[0].path, PathBuf::from("/ws/src/main.rs"));
        assert_eq!(found.diagnostics[0].severity, Severity::Error);
        assert_eq!(found.diagnostics[1].severity, Severity::Warning);
        assert_eq!(found.diagnostics[1].path, PathBuf::from("/ws/main.c"));
        assert_eq!(
            found.diagnostics[1].message,
            "unused variable 'x' [-Wunused-variable]"
        );
        assert_eq!(found.diagnostics[2].severity, Severity::Error);
        assert!(found.diagnostics[2].message.contains("missing.h"));
        assert_eq!(found.errors, 2);
        assert_eq!(found.warnings, 1);
    }

    #[test]
    fn absolute_paths_are_kept_as_is() {
        let text = "/tmp/project/src/app.ts(1,2): error TS1005: ';' expected.\n";
        let found = scan_output(text, "tsc", Path::new("/ws"));
        assert_eq!(
            found.diagnostics[0].path,
            PathBuf::from("/tmp/project/src/app.ts")
        );
    }

    #[test]
    fn duplicate_lines_are_collapsed() {
        let text = "main.c:1:1: error: bad\nmain.c:1:1: error: bad\n";
        let found = scan_output(text, "gcc", Path::new("/ws"));
        assert_eq!(found.diagnostics.len(), 1);
        assert_eq!(found.errors, 1);
    }

    #[test]
    fn plain_output_produces_nothing() {
        let text = "Compiling...\nFinished test profile\nrunning 3 tests\ntest result: ok\n";
        let found = scan_output(text, "rustc", Path::new("/ws"));
        assert!(found.diagnostics.is_empty());
        assert_eq!((found.errors, found.warnings), (0, 0));
    }

    #[test]
    fn tool_tags_prefer_the_tool_over_the_task_label() {
        assert_eq!(tool_tag("npm run build", "tsc && vite build"), "tsc");
        assert_eq!(tool_tag("lint", "npm run lint && eslint src"), "eslint");
        assert_eq!(tool_tag("cargo test", "cargo test"), "rustc");
        assert_eq!(tool_tag("compiler", "g++ main.cpp"), "gcc");
        assert_eq!(tool_tag("cc", "clang main.c"), "clang");
        assert_eq!(tool_tag("Serve", "python -m http.server"), "Serve");
    }

    #[test]
    fn summary_line_formats_exit_and_counts() {
        assert_eq!(
            summary_line(Some(0), 0, 0),
            "exit 0 · 0 errors · 0 warnings"
        );
        assert_eq!(summary_line(Some(1), 1, 1), "exit 1 · 1 error · 1 warning");
        assert_eq!(
            summary_line(Some(101), 3, 2),
            "exit 101 · 3 errors · 2 warnings"
        );
        assert_eq!(
            summary_line(None, 0, 0),
            "exit unknown · 0 errors · 0 warnings"
        );
    }
}
