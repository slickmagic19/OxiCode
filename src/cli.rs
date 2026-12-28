//! Command-line handling for the OxiCode executable.
//!
//! `oxicode .`, `oxicode <folder>` and `oxicode <file>[:line[:col]]` open a
//! workspace (and optionally a file inside it) directly from a shell, a
//! shortcut or a file association. `--help` and `--version` print and exit
//! before any window is created; `--new` ignores the restored session.

use std::path::{Component, Path, PathBuf};

/// What a positional argument asked OxiCode to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenTarget {
    Folder(PathBuf),
    File {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
}

impl OpenTarget {
    /// The folder that becomes the workspace when this target is opened.
    pub fn workspace_root(&self) -> Option<PathBuf> {
        match self {
            OpenTarget::Folder(dir) => Some(dir.clone()),
            OpenTarget::File { path, .. } => path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub new_window: bool,
    pub target: Option<OpenTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    Help,
    Version,
    Mcp,
    Editor(LaunchOptions),
}

/// Parse the process arguments (everything after argv[0]).
pub fn parse_args<I>(args: I) -> Launch
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    parse_in(&args, &cwd)
}

/// Pure parser with an explicit working directory, for tests and callers that
/// already know where relative paths should resolve.
pub fn parse_in(args: &[String], cwd: &Path) -> Launch {
    let mut new_window = false;
    let mut target: Option<OpenTarget> = None;
    for raw in args {
        let arg = unquote(raw);
        if arg.is_empty() {
            continue;
        }
        match arg.as_str() {
            "--help" | "-h" => return Launch::Help,
            "--version" | "-V" => return Launch::Version,
            "--new" | "-n" => {
                new_window = true;
                continue;
            }
            "mcp" => return Launch::Mcp,
            _ => {}
        }
        if arg.starts_with('-') || arg.starts_with('/') && arg.len() == 2 {
            continue;
        }
        if target.is_none() {
            target = resolve_target(&arg, cwd);
        }
    }
    Launch::Editor(LaunchOptions { new_window, target })
}

/// Strip one layer of matching quotes, which is what a shortcut or a
/// hand-typed shell often leaves around a path with spaces.
fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2 {
        let bytes = s.as_bytes();
        let first = bytes[0];
        let last = bytes[s.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return s[1..s.len() - 1].to_string();
        }
    }
    s.to_string()
}

/// Split a trailing `:line` or `:line:col` off an argument. Drive-letter
/// prefixes (`C:\...`) are never mistaken for a line number token.
pub fn split_line_col(spec: &str) -> (String, Option<usize>, Option<usize>) {
    let mut rest = spec;
    let mut nums: Vec<usize> = Vec::new();
    while nums.len() < 2 {
        let Some((head, tail)) = rest.rsplit_once(':') else {
            break;
        };
        if tail.is_empty() || !tail.chars().all(|c| c.is_ascii_digit()) {
            break;
        }
        if head.len() == 1 && head.chars().all(|c| c.is_ascii_alphabetic()) {
            break;
        }
        let Ok(n) = tail.parse::<usize>() else {
            break;
        };
        if n == 0 {
            break;
        }
        nums.push(n);
        rest = head;
    }
    match nums.len() {
        0 => (spec.to_string(), None, None),
        1 => (rest.to_string(), Some(nums[0]), None),
        _ => (rest.to_string(), Some(nums[1]), Some(nums[0])),
    }
}

/// Resolve one positional argument to a folder or file. Non-existent paths
/// and unknown arguments yield `None` so the app still starts cleanly.
pub fn resolve_target(arg: &str, cwd: &Path) -> Option<OpenTarget> {
    let (base, line, col) = split_line_col(arg);
    if base.is_empty() {
        return None;
    }
    let raw = Path::new(&base);
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        cwd.join(raw)
    };
    let path = clean(&joined);
    if path.is_dir() {
        return Some(OpenTarget::Folder(path));
    }
    if path.is_file() {
        return Some(OpenTarget::File { path, line, col });
    }
    None
}

/// Lexical `.`/`..` cleanup so `cwd/.` becomes the real folder without
/// requiring the path to exist (no canonicalize, no `\\?\` prefix).
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn version_text() -> String {
    format!("{} {}", crate::APP_NAME, crate::VERSION)
}

pub fn help_text() -> String {
    format!(
        "{name} {version} — a tiny, pure-Rust code editor with Kilo Code agents

USAGE:
    oxicode [OPTIONS] [PATH]

ARGS:
    PATH    A folder to open as the workspace, or a file to open in its
            parent folder. Append :LINE or :LINE:COL to a file path to jump
            to that position.

OPTIONS:
    -n, --new       Open a fresh window, ignoring the restored session
    -h, --help      Print this help and exit
    -V, --version   Print the version and exit

EXAMPLES:
    oxicode .
    oxicode C:\\Projects\\OxiCode
    oxicode src/main.rs:120:5
",
        name = crate::APP_NAME,
        version = crate::VERSION,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxicode-cli-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("project/src")).unwrap();
        fs::write(dir.join("project/src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join("project/Cargo.toml"), "[package]\n").unwrap();
        dir
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn dot_opens_current_folder() {
        let dir = setup("dot");
        let launch = parse_in(&args(&["."]), &dir);
        assert_eq!(
            launch,
            Launch::Editor(LaunchOptions {
                new_window: false,
                target: Some(OpenTarget::Folder(clean(&dir))),
            })
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_argument_opens_as_workspace() {
        let dir = setup("folder");
        let launch = parse_in(&args(&["project"]), &dir);
        assert_eq!(
            launch,
            Launch::Editor(LaunchOptions {
                new_window: false,
                target: Some(OpenTarget::Folder(clean(&dir.join("project")))),
            })
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_argument_with_line_and_col() {
        let dir = setup("fileline");
        let launch = parse_in(&args(&["project/src/main.rs:12:4"]), &dir);
        assert_eq!(
            launch,
            Launch::Editor(LaunchOptions {
                new_window: false,
                target: Some(OpenTarget::File {
                    path: clean(&dir.join("project/src/main.rs")),
                    line: Some(12),
                    col: Some(4),
                }),
            })
        );
        let launch = parse_in(&args(&["project/src/main.rs:7"]), &dir);
        match launch {
            Launch::Editor(opts) => match opts.target {
                Some(OpenTarget::File { line, col, .. }) => {
                    assert_eq!(line, Some(7));
                    assert_eq!(col, None);
                }
                other => panic!("expected file target, got {other:?}"),
            },
            other => panic!("expected editor launch, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_target_workspace_is_parent_folder() {
        let dir = setup("parent");
        let launch = parse_in(&args(&["project/Cargo.toml"]), &dir);
        let Launch::Editor(opts) = launch else {
            panic!("expected editor");
        };
        let target = opts.target.expect("file target");
        assert_eq!(target.workspace_root(), Some(clean(&dir.join("project"))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn help_and_version_win_over_everything() {
        let dir = setup("meta");
        assert_eq!(parse_in(&args(&["--help"]), &dir), Launch::Help);
        assert_eq!(parse_in(&args(&["-h"]), &dir), Launch::Help);
        assert_eq!(parse_in(&args(&["--version"]), &dir), Launch::Version);
        assert_eq!(parse_in(&args(&["-V"]), &dir), Launch::Version);
        assert_eq!(parse_in(&args(&["project", "--help"]), &dir), Launch::Help);
        assert_eq!(
            parse_in(&args(&["--version", "project"]), &dir),
            Launch::Version
        );
        assert!(help_text().contains("oxicode [OPTIONS] [PATH]"));
        assert!(version_text().contains(crate::VERSION));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_flag_forces_fresh_window() {
        let dir = setup("new");
        let Launch::Editor(opts) = parse_in(&args(&["--new"]), &dir) else {
            panic!("expected editor");
        };
        assert!(opts.new_window);
        assert!(opts.target.is_none());
        let Launch::Editor(opts) = parse_in(&args(&["--new", "project"]), &dir) else {
            panic!("expected editor");
        };
        assert!(opts.new_window);
        assert!(matches!(opts.target, Some(OpenTarget::Folder(_))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quoted_paths_with_spaces_are_accepted() {
        let dir = setup("quoted");
        let spaced = dir.join("My Project Folder");
        fs::create_dir_all(spaced.join("src")).unwrap();
        fs::write(spaced.join("src/lib.rs"), "pub fn x() {}\n").unwrap();
        let quoted = format!("\"{}\"", spaced.to_string_lossy());
        let launch = parse_in(&[quoted.clone()], &dir);
        assert_eq!(
            launch,
            Launch::Editor(LaunchOptions {
                new_window: false,
                target: Some(OpenTarget::Folder(clean(&spaced))),
            })
        );
        let quoted_file = format!("\"{}\"", spaced.join("src/lib.rs:3:2").to_string_lossy());
        let Launch::Editor(opts) = parse_in(&[quoted_file], &dir) else {
            panic!("expected editor");
        };
        assert_eq!(
            opts.target,
            Some(OpenTarget::File {
                path: clean(&spaced.join("src/lib.rs")),
                line: Some(3),
                col: Some(2),
            })
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_args_are_ignored_gracefully() {
        let dir = setup("unknown");
        let launch = parse_in(&args(&["--bogus", "-x", "definitely-not-here"]), &dir);
        assert_eq!(
            launch,
            Launch::Editor(LaunchOptions {
                new_window: false,
                target: None,
            })
        );
        let Launch::Editor(opts) = parse_in(&args(&["--bogus", "project", "--also-bogus"]), &dir)
        else {
            panic!("expected editor");
        };
        assert!(matches!(opts.target, Some(OpenTarget::Folder(_))));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_subcommand_is_preserved() {
        let dir = setup("mcp");
        assert_eq!(parse_in(&args(&["mcp"]), &dir), Launch::Mcp);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_drive_letters_are_not_line_numbers() {
        assert_eq!(
            split_line_col(r"C:\repo\src\main.rs"),
            (r"C:\repo\src\main.rs".to_string(), None, None)
        );
        assert_eq!(
            split_line_col(r"C:\My Folder\main.rs:42"),
            (r"C:\My Folder\main.rs".to_string(), Some(42), None)
        );
        assert_eq!(
            split_line_col(r"C:\My Folder\main.rs:42:7"),
            (r"C:\My Folder\main.rs".to_string(), Some(42), Some(7))
        );
        assert_eq!(
            split_line_col("src/main.rs"),
            ("src/main.rs".to_string(), None, None)
        );
        assert_eq!(
            split_line_col("src/main.rs:0"),
            ("src/main.rs:0".to_string(), None, None)
        );
    }
}
