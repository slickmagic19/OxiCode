//! Tests for the extra formatters (selection formatting + per-language command
//! selection) and the workspace linter parsers.

use oxicode::app::{format_range, format_spec};
use oxicode::diagnostics::{merge_problems, Diagnostic, Severity};
use oxicode::lang::Lang;
use oxicode::lint;
use std::path::{Path, PathBuf};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oxicode-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn formatter_commands_are_chosen_per_language() {
    let py = format_spec(Lang::Python, "script.py").expect("python formatter");
    assert_eq!(py.program, "black");
    assert_eq!(py.args, vec!["-q".to_string(), "-".to_string()]);
    let (prog, args) = py.fallback.expect("ruff fallback");
    assert_eq!(prog, "ruff");
    assert_eq!(
        args,
        vec![
            "format".to_string(),
            "--stdin-filename".to_string(),
            "script.py".to_string(),
            "-".to_string()
        ]
    );

    let go = format_spec(Lang::Go, "main.go").expect("go formatter");
    assert_eq!(go.program, "gofmt");
    assert!(go.args.is_empty());

    let c = format_spec(Lang::C, "main.c").expect("c formatter");
    assert_eq!(c.program, "clang-format");
    assert_eq!(c.args, vec!["--assume-filename=main.c".to_string()]);

    let cpp = format_spec(Lang::Cpp, "lib.cpp").expect("c++ formatter");
    assert_eq!(cpp.program, "clang-format");
    assert_eq!(cpp.args, vec!["--assume-filename=lib.cpp".to_string()]);

    let rs = format_spec(Lang::Rust, "main.rs").expect("rust formatter");
    assert_eq!(rs.program, "rustfmt");
    assert!(rs.args.contains(&"--emit".to_string()));

    let js = format_spec(Lang::JavaScript, "index.js").expect("js formatter");
    assert!(js.program.starts_with("prettier"));
    assert_eq!(
        js.args,
        vec!["--stdin-filepath".to_string(), "index.js".to_string()]
    );

    assert!(format_spec(Lang::Plain, "notes.txt").is_none());
    assert!(format_spec(Lang::Toml, "Cargo.toml").is_none());
}

#[test]
fn format_range_only_touches_selected_lines() {
    let dir = temp_dir("fmt-range");
    let path = dir.join("sample.rs");
    let text = "fn main() {\n    let x = 1;   \n    let y = 2;\n}\n";
    let out = format_range(&path, text, 1, 1).expect("range formats");
    assert_eq!(out, "fn main() {\n    let x = 1;\n    let y = 2;\n}\n");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn format_range_full_selection_formats_whole_file() {
    let dir = temp_dir("fmt-range-all");
    let path = dir.join("messy.rs");
    let text = "fn main(){let x=1;println!(\"{x}\");}\n";
    let out = format_range(&path, text, 0, 0).expect("range formats");
    assert!(out.contains("fn main() {"));
    assert!(out.contains("    let x = 1;"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn clippy_json_is_parsed_with_source_tag() {
    let text = concat!(
        r#"{"reason":"compiler-message","message":{"level":"warning","message":"used `unwrap()` on a `Result` value","code":{"code":"clippy::unwrap_used"},"spans":[{"file_name":"src/main.rs","line_start":9,"column_start":5,"is_primary":true}]}}"#,
        "\n",
        r#"{"reason":"compiler-artifact","package_id":"oxicode 0.1.0"}"#,
        "\nnot json at all\n",
        r#"{"reason":"compiler-message","message":{"level":"error","message":"mismatched types","code":{"code":"E0308"},"spans":[{"file_name":"src/lib.rs","line_start":3,"column_start":1,"is_primary":true}]}}"#
    );
    let found = lint::parse_clippy(text, Path::new("/ws"));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].path, Path::new("/ws/src/main.rs"));
    assert_eq!((found[0].line, found[0].col), (9, 5));
    assert_eq!(found[0].severity, Severity::Warning);
    assert_eq!(found[0].source.as_deref(), Some("clippy"));
    assert!(found[0].message.contains("unwrap()"));
    assert!(found[0].message.contains("clippy::unwrap_used"));
    assert_eq!(found[1].severity, Severity::Error);
    assert_eq!(found[1].path, Path::new("/ws/src/lib.rs"));
}

#[test]
fn eslint_json_is_parsed_with_source_tag() {
    let text = r#"[{"filePath":"/ws/src/app.ts","messages":[{"ruleId":"no-unused-vars","severity":2,"message":"'x' is assigned a value but never used.","line":4,"column":7},{"ruleId":"eqeqeq","severity":1,"message":"Expected '===' and instead saw '=='.","line":12,"column":3}],"errorCount":1,"warningCount":1}]"#;
    let found = lint::parse_eslint(text, Path::new("/ws"));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].path, PathBuf::from("/ws/src/app.ts"));
    assert_eq!((found[0].line, found[0].col), (4, 7));
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(found[0].source.as_deref(), Some("eslint"));
    assert!(found[0].message.contains("no-unused-vars"));
    assert_eq!(found[1].severity, Severity::Warning);
    assert!(found[1].message.contains("eqeqeq"));
}

#[test]
fn ruff_json_and_flake8_text_are_parsed() {
    let json = r#"[{"code":"F401","message":"`os` imported but unused","filename":"/ws/app.py","location":{"row":1,"column":8}},{"code":"E501","message":"Line too long (100 > 88)","filename":"/ws/app.py","location":{"row":7,"column":89}}]"#;
    let found = lint::parse_ruff(json, Path::new("/ws"));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].path, PathBuf::from("/ws/app.py"));
    assert_eq!((found[0].line, found[0].col), (1, 8));
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(found[0].source.as_deref(), Some("ruff"));
    assert!(found[0].message.contains("F401"));
    assert_eq!(found[1].severity, Severity::Warning);
    assert_eq!((found[1].line, found[1].col), (7, 89));

    let text = "app.py:3:1: F401 'sys' imported but unused\napp.py:10:121: E501 line too long\nnoise line\n";
    let found = lint::parse_flake8(text, Path::new("/ws"));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].path, PathBuf::from("/ws/app.py"));
    assert_eq!((found[0].line, found[0].col), (3, 1));
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(found[0].source.as_deref(), Some("flake8"));
    assert!(found[0].message.contains("F401"));
    assert_eq!(found[1].severity, Severity::Warning);
    assert_eq!((found[1].line, found[1].col), (10, 121));
}

#[test]
fn go_vet_output_is_parsed() {
    let text = "# example.com/app\n./main.go:10:6: fmt.Printf format %d has arg x of wrong type string\n./util/helper.go:3:2: unreachable code\n";
    let found = lint::parse_go_vet(text, Path::new("/ws"));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].path, Path::new("/ws/./main.go"));
    assert_eq!((found[0].line, found[0].col), (10, 6));
    assert_eq!(found[0].severity, Severity::Warning);
    assert_eq!(found[0].source.as_deref(), Some("go vet"));
    assert!(found[0].message.contains("fmt.Printf format"));
    assert_eq!(found[1].path, Path::new("/ws/./util/helper.go"));
}

#[test]
fn lint_tools_are_detected_from_workspace_markers() {
    let dir = temp_dir("lint-tools");
    assert!(lint::tools_for(&dir).is_empty());
    std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
    assert_eq!(lint::tools_for(&dir), vec!["clippy"]);
    std::fs::write(dir.join("package.json"), "{}").unwrap();
    assert_eq!(lint::tools_for(&dir), vec!["clippy", "eslint"]);
    std::fs::write(dir.join("main.py"), "print(1)").unwrap();
    assert_eq!(lint::tools_for(&dir), vec!["clippy", "eslint", "ruff"]);
    std::fs::write(dir.join("go.mod"), "module app").unwrap();
    assert_eq!(
        lint::tools_for(&dir),
        vec!["clippy", "eslint", "ruff", "go vet"]
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tool_detection_scans_the_given_path() {
    let dir = temp_dir("lint-path");
    assert!(!lint::find_tool_in("fake-linter", dir.as_os_str()));
    let name = if cfg!(windows) {
        "fake-linter.exe"
    } else {
        "fake-linter"
    };
    std::fs::write(dir.join(name), "").unwrap();
    assert!(lint::find_tool_in("fake-linter", dir.as_os_str()));
    assert!(!lint::find_tool_in("other-linter", dir.as_os_str()));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn merged_problems_keep_source_tags_and_drop_duplicates() {
    let a = Diagnostic {
        path: PathBuf::from("/ws/src/main.rs"),
        line: 1,
        col: 1,
        severity: Severity::Warning,
        message: "unused".into(),
        source: Some("clippy".into()),
    };
    let b = Diagnostic {
        path: PathBuf::from("/ws/src/main.rs"),
        line: 2,
        col: 1,
        severity: Severity::Error,
        message: "bad".into(),
        source: Some("LSP".into()),
    };
    let merged = merge_problems([vec![a.clone(), b.clone()], vec![a.clone()], vec![]]);
    assert_eq!(merged, vec![a, b]);
}
