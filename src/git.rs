//! Minimal Git integration: status, stage-all, unstage-all and commit through
//! the installed `git` binary. No libgit2, no extra dependencies.

use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitEntry {
    pub path: String,
    pub index: char,
    pub work: char,
}

impl GitEntry {
    pub fn staged(&self) -> bool {
        self.index != ' ' && self.index != '?'
    }

    pub fn label(&self) -> &'static str {
        match (self.index, self.work) {
            ('?', '?') => "Untracked",
            ('A', _) => "Added",
            ('D', _) | (_, 'D') => "Deleted",
            ('R', _) => "Renamed",
            ('M', _) | (_, 'M') => "Modified",
            _ => "Changed",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GitStatus {
    pub branch: String,
    pub entries: Vec<GitEntry>,
    pub error: Option<String>,
    pub repo: bool,
}

pub fn status(root: &Path) -> GitStatus {
    let mut out = GitStatus::default();
    match run(root, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        Ok(text) => {
            out.repo = true;
            out.branch = text.trim().to_string();
        }
        Err(err) => {
            out.error = Some(err);
            return out;
        }
    }
    match run(root, &["status", "--porcelain=v1", "--untracked-files=all"]) {
        Ok(text) => out.entries = parse_porcelain(&text),
        Err(err) => out.error = Some(err),
    }
    out
}

pub fn stage_all(root: &Path) -> Result<(), String> {
    run(root, &["add", "-A"]).map(|_| ())
}

pub fn unstage_all(root: &Path) -> Result<(), String> {
    run(root, &["reset", "-q", "HEAD"]).map(|_| ())
}

pub fn stage_path(root: &Path, path: &str) -> Result<(), String> {
    run(root, &["add", "--", path]).map(|_| ())
}

pub fn unstage_path(root: &Path, path: &str) -> Result<(), String> {
    if run(root, &["reset", "-q", "HEAD", "--", path]).is_ok() {
        return Ok(());
    }
    run(root, &["rm", "--cached", "-q", "--", path]).map(|_| ())
}

pub fn commit(root: &Path, message: &str) -> Result<(), String> {
    if message.trim().is_empty() {
        return Err("Write a commit message first.".into());
    }
    let out = run(root, &["commit", "-m", message.trim()])?;
    let _ = out;
    Ok(())
}

/// Throws away local changes for one path: tracked files go back to HEAD,
/// untracked files are removed from disk.
pub fn discard(root: &Path, path: &str) -> Result<(), String> {
    let abs = root.join(path);
    if abs.exists() {
        let tracked = run(root, &["ls-files", "--error-unmatch", "--", path]).is_ok();
        if !tracked {
            return if abs.is_dir() {
                std::fs::remove_dir_all(&abs).map_err(|e| e.to_string())
            } else {
                std::fs::remove_file(&abs).map_err(|e| e.to_string())
            };
        }
    }
    match run(root, &["checkout", "HEAD", "--", path]) {
        Ok(_) => Ok(()),
        Err(_) => run(root, &["checkout", "--", path]).map(|_| ()),
    }
}

/// Unified diff for one path, preferring the unstaged view and falling back to
/// the staged one so a fully staged file still shows something.
pub fn diff(root: &Path, path: &str) -> Result<String, String> {
    let work = run(root, &["diff", "--no-color", "--", path])?;
    if !work.trim().is_empty() {
        return Ok(work);
    }
    let staged = run(root, &["diff", "--no-color", "--cached", "--", path])?;
    if !staged.trim().is_empty() {
        return Ok(staged);
    }
    if run(root, &["ls-files", "--error-unmatch", "--", path]).is_err() {
        let text = std::fs::read_to_string(root.join(path)).unwrap_or_default();
        let mut out = String::new();
        for line in text.lines().take(400) {
            out.push('+');
            out.push_str(line);
            out.push('\n');
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    Ok("No diff for this file.".into())
}

pub fn parse_porcelain(text: &str) -> Vec<GitEntry> {
    let mut entries = Vec::new();
    for line in text.lines() {
        if line.len() < 4 {
            continue;
        }
        let mut chars = line.chars();
        let index = chars.next().unwrap_or(' ');
        let work = chars.next().unwrap_or(' ');
        let rest: String = chars.collect();
        let path = rest.trim_start().to_string();
        if path.is_empty() {
            continue;
        }
        entries.push(GitEntry { path, index, work });
    }
    entries
}

fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("git is not available: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "git command failed".to_string()
        } else {
            stderr
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_entries() {
        let text = " M src/app.rs\nM  Cargo.toml\n?? notes.md\n D old.txt\n";
        let entries = parse_porcelain(text);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].path, "src/app.rs");
        assert!(!entries[0].staged());
        assert!(entries[1].staged());
        assert_eq!(entries[2].label(), "Untracked");
        assert_eq!(entries[3].label(), "Deleted");
    }
}
