//! Minimal Git integration through the installed `git` binary: status,
//! stage/unstage, commit, branches, remote sync and recent history. No
//! libgit2, no extra dependencies.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::editor::{Buffer, Pos};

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitCommit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub when: String,
}

/// Tracking state of the checked-out branch against its upstream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitRemote {
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
}

/// Everything the Source Control view shows besides the working-tree status:
/// local branches, recent commits and how far HEAD is from its upstream.
#[derive(Clone, Debug, Default)]
pub struct GitInfo {
    pub branches: Vec<String>,
    pub commits: Vec<GitCommit>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub error: Option<String>,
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

pub fn current_branch(root: &Path) -> Result<String, String> {
    run(root, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|text| text.trim().to_string())
}

/// Local branches, most recently committed first.
pub fn branches(root: &Path) -> Result<Vec<String>, String> {
    let text = run(
        root,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "--sort=-committerdate",
            "refs/heads",
        ],
    )?;
    Ok(parse_branches(&text))
}

pub fn parse_branches(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Recent commits, newest first.
pub fn log(root: &Path, limit: usize) -> Result<Vec<GitCommit>, String> {
    let count = limit.max(1).to_string();
    let text = run(
        root,
        &["log", "-n", &count, "--format=%h%x1f%an%x1f%cr%x1f%s%x1e"],
    )?;
    Ok(parse_log(&text))
}

pub fn parse_log(text: &str) -> Vec<GitCommit> {
    let mut commits = Vec::new();
    for record in text.split('\x1e') {
        let record = record.trim_matches(|c| c == '\n' || c == '\r');
        if record.is_empty() {
            continue;
        }
        let mut parts = record.split('\x1f');
        let hash = parts.next().unwrap_or("").trim();
        let author = parts.next().unwrap_or("").trim();
        let when = parts.next().unwrap_or("").trim();
        let subject = parts.next().unwrap_or("").trim();
        if hash.is_empty() {
            continue;
        }
        commits.push(GitCommit {
            hash: hash.to_string(),
            subject: subject.to_string(),
            author: author.to_string(),
            when: when.to_string(),
        });
    }
    commits
}

/// Upstream tracking state for one local branch, or `None` when it has no
/// upstream configured.
pub fn tracking(root: &Path, branch: &str) -> Option<GitRemote> {
    let spec = format!("{branch}@{{upstream}}");
    let name = run(
        root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", &spec],
    )
    .ok()?;
    let upstream = name.trim().to_string();
    if upstream.is_empty() {
        return None;
    }
    let range = format!("{upstream}...HEAD");
    let counts = run(root, &["rev-list", "--left-right", "--count", &range]).ok()?;
    let (ahead, behind) = parse_ahead_behind(&counts);
    Some(GitRemote {
        upstream: Some(upstream),
        ahead,
        behind,
    })
}

/// Parses `git rev-list --left-right --count upstream...HEAD` ("behind<TAB>ahead")
/// into `(ahead, behind)`.
pub fn parse_ahead_behind(text: &str) -> (usize, usize) {
    let mut parts = text.split_whitespace();
    let behind = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let ahead = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    (ahead, behind)
}

pub fn info(root: &Path) -> GitInfo {
    let mut out = GitInfo::default();
    match branches(root) {
        Ok(list) => out.branches = list,
        Err(err) => {
            out.error = Some(err);
            return out;
        }
    }
    out.commits = log(root, 30).unwrap_or_default();
    if let Ok(branch) = current_branch(root) {
        if branch != "HEAD" {
            if let Some(remote) = tracking(root, &branch) {
                out.upstream = remote.upstream;
                out.ahead = remote.ahead;
                out.behind = remote.behind;
            }
        }
    }
    out
}

pub fn checkout_branch(root: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Pick a branch to switch to.".into());
    }
    let exists = branches(root).is_ok_and(|list| list.iter().any(|b| b == name));
    if !exists {
        return Err(format!("Branch '{name}' does not exist."));
    }
    run(root, &["checkout", name])
        .map(|_| ())
        .map_err(|err| friendly_git_error(&err))
}

pub fn create_branch(root: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Write a branch name first.".into());
    }
    if run(root, &["check-ref-format", "--branch", name]).is_err() {
        return Err(format!("'{name}' is not a valid branch name."));
    }
    if branches(root).is_ok_and(|list| list.iter().any(|b| b == name)) {
        return Err(format!("Branch '{name}' already exists."));
    }
    run(root, &["checkout", "-b", name])
        .map(|_| ())
        .map_err(|err| friendly_git_error(&err))
}

pub fn pull(root: &Path) -> Result<String, String> {
    if !has_remote(root)? {
        return Err("No remote configured. Add one with `git remote add origin <url>`.".into());
    }
    let branch = current_branch(root)?;
    if branch == "HEAD" {
        return Err("Cannot pull on a detached HEAD. Check out a branch first.".into());
    }
    let result = if tracking(root, &branch).is_some() {
        run(root, &["pull"])
    } else {
        run(root, &["pull", "origin", &branch])
    };
    result.map_err(|err| friendly_git_error(&err))
}

pub fn push(root: &Path) -> Result<String, String> {
    if !has_remote(root)? {
        return Err("No remote configured. Add one with `git remote add origin <url>`.".into());
    }
    let branch = current_branch(root)?;
    if branch == "HEAD" {
        return Err("Cannot push a detached HEAD. Check out a branch first.".into());
    }
    let result = if tracking(root, &branch).is_some() {
        run(root, &["push"])
    } else {
        run(root, &["push", "-u", "origin", &branch])
    };
    result
        .map(|_| format!("Pushed {branch}"))
        .map_err(|err| friendly_git_error(&err))
}

fn has_remote(root: &Path) -> Result<bool, String> {
    run(root, &["remote"]).map(|text| !text.trim().is_empty())
}

/// Turns the common git stderr messages into a single clear sentence, keeping
/// the raw text for anything unrecognised.
pub fn friendly_git_error(err: &str) -> String {
    let text = err.trim();
    let lower = text.to_lowercase();
    if lower.contains("would be overwritten") || lower.contains("commit your changes or stash") {
        return "Your local changes would be overwritten. Commit or stash them first.".into();
    }
    if lower.contains("did not match any file(s) known to git")
        || lower.contains("pathspec")
        || lower.contains("invalid reference")
    {
        return "That branch does not exist. Refresh and try again.".into();
    }
    if lower.contains("failed to push some refs") || lower.contains("non-fast-forward") {
        return "Push rejected: pull first to integrate remote changes, then push again.".into();
    }
    if lower.contains("couldn't find remote ref") || lower.contains("no such remote") {
        return "The remote has no matching branch.".into();
    }
    if lower.contains("not possible to fast-forward") || lower.contains("diverging branches") {
        return "Branches have diverged. Pull with merge or rebase first.".into();
    }
    if text.is_empty() {
        "git command failed".into()
    } else {
        text.to_string()
    }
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

fn git_command(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root);
    // Never wait on a terminal prompt (credentials, merge message editors,
    // interactive password entry): these commands run from a GUI.
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_MERGE_AUTOEDIT", "no");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = git_command(root);
    cmd.args(args);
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

// ---------------------------------------------------------------------------
// Hunk-level diffs: parse unified diff output and stage, unstage or revert
// individual hunks by piping a single-hunk patch into `git apply`.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    /// Full `@@ -a,b +c,d @@ heading` line.
    pub header: String,
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    pub heading: String,
    /// Raw hunk body lines including their leading ` `, `+`, `-` or `\` marker.
    pub lines: Vec<String>,
    /// File-level patch header (`diff --git …`, `--- …`, `+++ …`).
    pub file_header: String,
    /// True when the hunk came from `git diff --cached`.
    pub staged: bool,
}

impl Hunk {
    pub fn label(&self) -> String {
        if self.heading.is_empty() {
            self.header.clone()
        } else {
            format!("{}  {}", self.header, self.heading)
        }
    }

    pub fn added(&self) -> usize {
        self.lines.iter().filter(|l| l.starts_with('+')).count()
    }

    pub fn removed(&self) -> usize {
        self.lines.iter().filter(|l| l.starts_with('-')).count()
    }

    /// A standalone patch git apply can read: the file header plus this hunk.
    pub fn patch(&self) -> String {
        let mut out = String::new();
        if !self.file_header.is_empty() {
            out.push_str(&self.file_header);
            out.push('\n');
        }
        out.push_str(&self.header);
        out.push('\n');
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    pub fn targets_deleted_file(&self) -> bool {
        self.file_header.contains("deleted file mode")
    }

    pub fn targets_new_file(&self) -> bool {
        self.file_header.contains("new file mode")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParsedDiff {
    pub staged: bool,
    pub binary: bool,
    pub header: String,
    pub hunks: Vec<Hunk>,
}

fn parse_range(text: &str) -> Option<(usize, usize)> {
    match text.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize, usize, usize, String)> {
    let rest = line.strip_prefix("@@ ")?;
    let end = rest.find(" @@")?;
    let ranges = &rest[..end];
    let heading = rest[end + 3..].trim().to_string();
    let mut parts = ranges.split_whitespace();
    let old = parts.next()?;
    let new = parts.next()?;
    let (old_start, old_len) = parse_range(old.strip_prefix('-')?)?;
    let (new_start, new_len) = parse_range(new.strip_prefix('+')?)?;
    Some((old_start, old_len, new_start, new_len, heading))
}

/// Parses the unified diff output of `git diff` for one file. A hunk patch is
/// rebuilt from the raw lines git printed, so context and `\ No newline`
/// markers survive unchanged.
pub fn parse_diff(diff: &str, staged: bool) -> ParsedDiff {
    let mut out = ParsedDiff {
        staged,
        ..Default::default()
    };
    let raw: Vec<&str> = diff
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut header: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < raw.len() {
        let line = raw[i];
        if line.starts_with("@@") {
            if let Some((old_start, old_len, new_start, new_len, heading)) = parse_hunk_header(line)
            {
                let file_header = header.join("\n");
                if out.header.is_empty() {
                    out.header = file_header.clone();
                }
                let mut old_seen = 0usize;
                let mut new_seen = 0usize;
                let mut body: Vec<String> = Vec::new();
                i += 1;
                while i < raw.len() {
                    let l = raw[i];
                    if old_seen >= old_len && new_seen >= new_len {
                        if l.starts_with('\\') {
                            body.push(l.to_string());
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    if l.starts_with("diff --git ") || l.starts_with("@@") {
                        break;
                    }
                    match l.chars().next() {
                        Some(' ') | None => {
                            old_seen += 1;
                            new_seen += 1;
                        }
                        Some('-') => old_seen += 1,
                        Some('+') => new_seen += 1,
                        Some('\\') => {
                            body.push(l.to_string());
                            i += 1;
                            continue;
                        }
                        _ => break,
                    }
                    body.push(l.to_string());
                    i += 1;
                }
                out.hunks.push(Hunk {
                    header: line.to_string(),
                    old_start,
                    old_len,
                    new_start,
                    new_len,
                    heading,
                    lines: body,
                    file_header,
                    staged,
                });
                continue;
            }
        }
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            out.binary = true;
            if out.header.is_empty() {
                out.header = header.join("\n");
            }
            i += 1;
            while i < raw.len() && !raw[i].starts_with("diff --git ") {
                i += 1;
            }
            header.clear();
            continue;
        }
        if line.starts_with("diff --git ") {
            header.clear();
        }
        header.push(line.to_string());
        i += 1;
    }
    if out.header.is_empty() {
        out.header = header.join("\n").trim_end().to_string();
    }
    out
}

/// Builds the same shape of diff git prints for an untracked file, so its
/// lines can be staged as a hunk without touching the index first.
pub fn untracked_diff(root: &Path, path: &str) -> Result<ParsedDiff, String> {
    let abs = root.join(path);
    let bytes = std::fs::read(&abs).map_err(|e| format!("Could not read {path}: {e}"))?;
    let text = match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => text,
        _ => {
            return Ok(ParsedDiff {
                binary: true,
                header: format!("Binary file {path}"),
                ..Default::default()
            })
        }
    };
    if text.is_empty() {
        return Ok(ParsedDiff::default());
    }
    let ends_with_newline = text.ends_with('\n');
    let mut lines: Vec<&str> = text.split('\n').collect();
    if ends_with_newline {
        lines.pop();
    }
    if lines.is_empty() {
        return Ok(ParsedDiff::default());
    }
    let header =
        format!("diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}");
    let hunk_header = format!("@@ -0,0 +1,{} @@", lines.len());
    let mut body: Vec<String> = lines.iter().map(|l| format!("+{l}")).collect();
    if !ends_with_newline {
        body.push("\\ No newline at end of file".to_string());
    }
    Ok(ParsedDiff {
        staged: false,
        binary: false,
        header: header.clone(),
        hunks: vec![Hunk {
            header: hunk_header,
            old_start: 0,
            old_len: 0,
            new_start: 1,
            new_len: lines.len(),
            heading: String::new(),
            lines: body,
            file_header: header,
            staged: false,
        }],
    })
}

fn is_tracked(root: &Path, path: &str) -> bool {
    run(root, &["ls-files", "--error-unmatch", "--", path]).is_ok()
}

/// Unstaged (working tree vs index) diff for one path, synthesised for
/// untracked files.
pub fn unstaged_diff(root: &Path, path: &str) -> Result<ParsedDiff, String> {
    if !is_tracked(root, path) {
        return untracked_diff(root, path);
    }
    let text = run(root, &["diff", "--no-color", "--", path])?;
    Ok(parse_diff(&text, false))
}

/// Staged (index vs HEAD) diff for one path.
pub fn staged_diff(root: &Path, path: &str) -> Result<ParsedDiff, String> {
    let text = run(root, &["diff", "--no-color", "--cached", "--", path])?;
    Ok(parse_diff(&text, true))
}

/// Raw unstaged plus staged diff text, used as a cheap refresh token.
pub fn combined_diff(root: &Path, path: &str) -> Result<String, String> {
    let mut out = String::new();
    if is_tracked(root, path) {
        out.push_str(&run(root, &["diff", "--no-color", "--", path])?);
    }
    out.push_str(&run(root, &["diff", "--no-color", "--cached", "--", path])?);
    Ok(out)
}

fn run_stdin(root: &Path, args: &[&str], input: &str) -> Result<String, String> {
    let mut cmd = git_command(root);
    cmd.args(args).stdin(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("git is not available: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| format!("Could not send the patch to git: {e}"))?;
    }
    let output = child
        .wait_with_output()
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

fn apply_patch(root: &Path, patch: &str, extra: &[&str]) -> Result<(), String> {
    let mut args: Vec<&str> = vec!["apply", "--whitespace=nowarn"];
    args.extend_from_slice(extra);
    args.push("-");
    run_stdin(root, &args, patch).map(|_| ())
}

fn translate_apply_error(err: String, hunk: &Hunk) -> String {
    let lower = err.to_lowercase();
    if hunk.targets_deleted_file()
        && (lower.contains("patch does not apply") || lower.contains("patch failed"))
    {
        return "This file is deleted: stage or discard the whole deletion from the Changes list."
            .into();
    }
    if lower.contains("patch does not apply")
        || lower.contains("corrupt patch")
        || lower.contains("patch failed")
    {
        return "The file changed since this diff was loaded. Reopen the diff and try again."
            .into();
    }
    friendly_git_error(&err)
}

/// Stages one unstaged hunk into the index (`git apply --cached`).
pub fn stage_hunk(root: &Path, path: &str, hunk: &Hunk) -> Result<(), String> {
    if hunk.targets_new_file() && !is_tracked(root, path) {
        return apply_patch(root, &hunk.patch(), &["--cached"])
            .map_err(|e| translate_apply_error(e, hunk));
    }
    apply_patch(root, &hunk.patch(), &["--cached"]).map_err(|e| translate_apply_error(e, hunk))
}

/// Unstages one staged hunk (`git apply --cached --reverse`).
pub fn unstage_hunk(root: &Path, path: &str, hunk: &Hunk) -> Result<(), String> {
    let _ = path;
    apply_patch(root, &hunk.patch(), &["--cached", "--reverse"])
        .map_err(|e| translate_apply_error(e, hunk))
}

/// Reverts one unstaged hunk in the working tree (`git apply --reverse`).
pub fn revert_hunk(root: &Path, path: &str, hunk: &Hunk) -> Result<(), String> {
    let _ = path;
    apply_patch(root, &hunk.patch(), &["--reverse"]).map_err(|e| translate_apply_error(e, hunk))
}

// ---------------------------------------------------------------------------
// Inline blame
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlameLine {
    pub hash: String,
    pub author: String,
    /// Relative age, e.g. "2 days ago"; empty for uncommitted lines.
    pub when: String,
    pub subject: String,
    /// 1-based line number the blame refers to.
    pub line: usize,
    pub uncommitted: bool,
}

impl BlameLine {
    pub fn short_hash(&self) -> String {
        self.hash.chars().take(7).collect()
    }

    pub fn summary(&self) -> String {
        if self.uncommitted {
            return "Uncommitted changes".to_string();
        }
        let author = if self.author.is_empty() {
            "Unknown"
        } else {
            self.author.as_str()
        };
        if self.when.is_empty() {
            format!("{author} · {}", self.subject)
        } else {
            format!("{author} · {} · {}", self.when, self.subject)
        }
    }

    pub fn tooltip(&self) -> String {
        if self.uncommitted {
            return "This line has uncommitted changes".to_string();
        }
        format!(
            "{} · {} · {}\n{}",
            self.author,
            self.when,
            self.short_hash(),
            self.subject
        )
    }
}

/// Human relative age from a count of seconds in the past.
pub fn relative_time(seconds: i64) -> String {
    let s = seconds.max(0);
    if s < 60 {
        "just now".to_string()
    } else if s < 3600 {
        let n = s / 60;
        format!("{n} minute{} ago", if n == 1 { "" } else { "s" })
    } else if s < 86_400 {
        let n = s / 3600;
        format!("{n} hour{} ago", if n == 1 { "" } else { "s" })
    } else if s < 86_400 * 30 {
        let n = s / 86_400;
        format!("{n} day{} ago", if n == 1 { "" } else { "s" })
    } else if s < 86_400 * 365 {
        let n = s / (86_400 * 30);
        format!("{n} month{} ago", if n == 1 { "" } else { "s" })
    } else {
        let n = s / (86_400 * 365);
        format!("{n} year{} ago", if n == 1 { "" } else { "s" })
    }
}

/// Parses the single-line `git blame -L n,n --porcelain` record into a
/// concise annotation.
pub fn parse_blame_porcelain(text: &str, now_secs: u64) -> Option<BlameLine> {
    let mut lines = text.lines();
    let first = lines.next()?;
    let mut head = first.split_whitespace();
    let hash = head.next()?.to_string();
    let _orig = head.next()?;
    let line: usize = head.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut author = String::new();
    let mut time: Option<u64> = None;
    let mut subject = String::new();
    for l in lines {
        if l.starts_with('\t') {
            break;
        }
        if let Some(v) = l.strip_prefix("author ") {
            author = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("author-time ") {
            time = v.trim().parse().ok();
        } else if let Some(v) = l.strip_prefix("summary ") {
            subject = v.trim().to_string();
        }
    }
    let uncommitted = !hash.is_empty() && hash.chars().all(|c| c == '0');
    let when = if uncommitted {
        String::new()
    } else {
        time.map(|t| relative_time(now_secs.saturating_sub(t) as i64))
            .unwrap_or_default()
    };
    if uncommitted {
        author = "You".into();
        subject = "Uncommitted changes".into();
    }
    Some(BlameLine {
        hash,
        author,
        when,
        subject,
        line,
        uncommitted,
    })
}

/// Blame for one 1-based line of a tracked file.
pub fn blame_line(root: &Path, path: &str, line: usize) -> Result<BlameLine, String> {
    if line == 0 {
        return Err("Line numbers start at 1.".into());
    }
    let range = format!("{line},{line}");
    let text = run(root, &["blame", "-L", &range, "--porcelain", "--", path])?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    parse_blame_porcelain(&text, now).ok_or_else(|| "Could not read blame for this line.".into())
}

// ---------------------------------------------------------------------------
// Merge-conflict helper
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct ConflictBlock {
    /// 0-based line index of `<<<<<<<`.
    pub start: usize,
    /// 0-based line index of `=======`.
    pub separator: usize,
    /// 0-based line index of `>>>>>>>`.
    pub end: usize,
    /// 0-based line index of `|||||||` when the diff3 style is present.
    pub base_start: Option<usize>,
    pub ours_label: String,
    pub theirs_label: String,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    Current,
    Incoming,
    Both,
}

fn is_conflict_separator(line: &str) -> bool {
    line.starts_with("=======") && line.chars().all(|c| c == '=')
}

/// Finds every `<<<<<<<` … `=======` … `>>>>>>>` block in a buffer's lines.
pub fn detect_conflicts(lines: &[String]) -> Vec<ConflictBlock> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        if lines[i].starts_with("<<<<<<<") {
            let start = i;
            let ours_label = lines[start].trim_start_matches('<').trim().to_string();
            let mut j = i + 1;
            let mut separator: Option<usize> = None;
            let mut base_start: Option<usize> = None;
            while j < lines.len() && !lines[j].starts_with(">>>>>>>") {
                if base_start.is_none() && separator.is_none() && lines[j].starts_with("|||||||") {
                    base_start = Some(j);
                } else if separator.is_none() && is_conflict_separator(&lines[j]) {
                    separator = Some(j);
                }
                j += 1;
            }
            if j < lines.len() {
                if let Some(sep) = separator {
                    let end = j;
                    let theirs_label = lines[end].trim_start_matches('>').trim().to_string();
                    out.push(ConflictBlock {
                        start,
                        separator: sep,
                        end,
                        base_start,
                        ours_label,
                        theirs_label,
                        ours: lines[start + 1..sep].to_vec(),
                        theirs: lines[sep + 1..end].to_vec(),
                    });
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// Resolves one conflict block in the buffer, leaving the change undoable.
pub fn resolve_conflict(
    buffer: &mut Buffer,
    block: &ConflictBlock,
    choice: ConflictChoice,
) -> bool {
    if block.start > block.separator
        || block.separator >= block.end
        || block.end >= buffer.line_count()
    {
        return false;
    }
    let mut lines: Vec<String> = match choice {
        ConflictChoice::Current => block.ours.clone(),
        ConflictChoice::Incoming => block.theirs.clone(),
        ConflictChoice::Both => {
            let mut both = block.ours.clone();
            both.extend(block.theirs.iter().cloned());
            both
        }
    };
    // Drop duplicate blank lines at the seam when ours and theirs were both
    // empty.
    if choice == ConflictChoice::Both && block.ours.is_empty() && block.theirs.is_empty() {
        lines.clear();
    }
    let replacement = lines.join("\n");
    let start = Pos::new(block.start, 0);
    let end = Pos::new(block.end, buffer.len_of_line(block.end));
    buffer.set_cursor(start, false);
    buffer.set_cursor(end, true);
    if replacement.is_empty() {
        buffer.delete_selection();
    } else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        buffer.insert_text_at(&replacement, now);
    }
    true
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

    #[test]
    fn parses_branches_output() {
        let text = "feature/login\nmain\nrelease-0.2\n\n";
        assert_eq!(
            parse_branches(text),
            vec!["feature/login", "main", "release-0.2"]
        );
        assert!(parse_branches("").is_empty());
    }

    #[test]
    fn parses_log_output() {
        let text = "a1b2c3d\x1fAda Lovelace\x1f2 hours ago\x1fAdd branch switcher\x1e\n\
                    f9e8d7c\x1fGrace Hopper\x1f3 days ago\x1fInitial import\x1e\n";
        let commits = parse_log(text);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].hash, "a1b2c3d");
        assert_eq!(commits[0].author, "Ada Lovelace");
        assert_eq!(commits[0].when, "2 hours ago");
        assert_eq!(commits[0].subject, "Add branch switcher");
        assert_eq!(commits[1].hash, "f9e8d7c");
        assert_eq!(commits[1].subject, "Initial import");
        assert!(parse_log("").is_empty());
        assert!(parse_log("\n").is_empty());
    }

    #[test]
    fn parses_ahead_behind_counts() {
        // rev-list --left-right --count upstream...HEAD prints behind then ahead.
        assert_eq!(parse_ahead_behind("2\t3\n"), (3, 2));
        assert_eq!(parse_ahead_behind("0 0"), (0, 0));
        assert_eq!(parse_ahead_behind(""), (0, 0));
    }

    #[test]
    fn maps_common_git_errors_to_clear_messages() {
        let dirty = "error: Your local changes to the following files would be overwritten by checkout:\n\ta.txt\nPlease commit your changes or stash them before you switch branches.";
        assert!(friendly_git_error(dirty).contains("Commit or stash"));
        let missing = "error: pathspec 'nope' did not match any file(s) known to git";
        assert!(friendly_git_error(missing).contains("does not exist"));
        let rejected = "error: failed to push some refs to 'origin'\nhint: Updates were rejected";
        assert!(friendly_git_error(rejected).contains("Push rejected"));
        assert_eq!(friendly_git_error("something odd"), "something odd");
        assert_eq!(friendly_git_error("  "), "git command failed");
    }

    fn git_cli(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    fn temp_repo(tag: &str) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("oxicode-git-{tag}-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp repo");
        git_cli(&dir, &["init", "-b", "main"]);
        git_cli(&dir, &["config", "user.name", "Test User"]);
        git_cli(&dir, &["config", "user.email", "test@example.com"]);
        git_cli(&dir, &["config", "commit.gpgsign", "false"]);
        git_cli(&dir, &["config", "core.autocrlf", "false"]);
        dir
    }

    fn commit_file(dir: &Path, name: &str, body: &str, message: &str) {
        std::fs::write(dir.join(name), body).expect("write file");
        git_cli(dir, &["add", "-A"]);
        git_cli(dir, &["commit", "-m", message]);
    }

    #[test]
    fn creates_switches_branches_and_reads_log_in_temp_repo() {
        let dir = temp_repo("branches");
        commit_file(&dir, "a.txt", "one\n", "First commit");
        commit_file(&dir, "a.txt", "two\n", "Second commit");

        assert_eq!(current_branch(&dir).unwrap(), "main");
        let commits = log(&dir, 30).unwrap();
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].subject, "Second commit");
        assert_eq!(commits[1].subject, "First commit");
        assert_eq!(commits[0].author, "Test User");
        assert!(!commits[0].when.is_empty());
        assert!(commits[0].hash.len() <= 12);

        create_branch(&dir, "feature/login").unwrap();
        assert_eq!(current_branch(&dir).unwrap(), "feature/login");
        assert_eq!(status(&dir).branch, "feature/login");
        assert!(create_branch(&dir, "feature/login")
            .unwrap_err()
            .contains("already exists"));
        assert!(create_branch(&dir, "bad name").is_err());
        assert!(create_branch(&dir, "   ").is_err());

        commit_file(&dir, "a.txt", "feature edit\n", "Feature work");
        let snapshot = info(&dir);
        assert!(snapshot.branches.contains(&"main".to_string()));
        assert!(snapshot.branches.contains(&"feature/login".to_string()));
        assert_eq!(snapshot.commits.len(), 3);
        assert_eq!(snapshot.commits[0].subject, "Feature work");
        assert_eq!(snapshot.ahead, 0);
        assert!(snapshot.upstream.is_none());

        checkout_branch(&dir, "main").unwrap();
        assert_eq!(current_branch(&dir).unwrap(), "main");
        assert!(checkout_branch(&dir, "nope")
            .unwrap_err()
            .contains("does not exist"));

        // A dirty working tree whose file differs between branches gives a
        // clear message instead of a raw git error.
        std::fs::write(dir.join("a.txt"), "local edit\n").unwrap();
        let err = checkout_branch(&dir, "feature/login").unwrap_err();
        assert!(err.to_lowercase().contains("local changes"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn push_sets_upstream_and_reports_ahead_behind_in_temp_repo() {
        let base = temp_repo("remote");
        let bare = base.join("origin.git");
        git_cli(
            &base,
            &["init", "--bare", "-b", "main", bare.to_str().unwrap()],
        );
        let bare_url = bare.to_string_lossy().replace('\\', "/");
        git_cli(&base, &["remote", "add", "origin", &bare_url]);
        commit_file(&base, "README.md", "hello\n", "Initial commit");

        let pushed = push(&base).unwrap();
        assert_eq!(pushed, "Pushed main");
        let remote = tracking(&base, "main").expect("upstream set after first push");
        assert_eq!(remote.upstream.as_deref(), Some("origin/main"));
        assert_eq!((remote.ahead, remote.behind), (0, 0));

        commit_file(&base, "README.md", "hello again\n", "Local change");
        let remote = tracking(&base, "main").unwrap();
        assert_eq!(remote.ahead, 1);
        assert_eq!(remote.behind, 0);
        push(&base).unwrap();
        assert_eq!(tracking(&base, "main").unwrap().ahead, 0);

        // A second clone pushes a commit; the first repo pulls it in.
        let other = base.join("other");
        git_cli(&base, &["clone", &bare_url, other.to_str().unwrap()]);
        git_cli(&other, &["config", "user.name", "Test User"]);
        git_cli(&other, &["config", "user.email", "test@example.com"]);
        git_cli(&other, &["config", "commit.gpgsign", "false"]);
        commit_file(&other, "other.txt", "from other\n", "Remote commit");
        git_cli(&other, &["push"]);

        pull(&base).unwrap();
        let snapshot = info(&base);
        assert_eq!(snapshot.commits[0].subject, "Remote commit");
        assert_eq!((snapshot.ahead, snapshot.behind), (0, 0));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn remote_actions_error_without_a_remote() {
        let dir = temp_repo("noremote");
        commit_file(&dir, "a.txt", "x\n", "Initial commit");
        let push_err = push(&dir).unwrap_err();
        assert!(push_err.contains("No remote"), "{push_err}");
        let pull_err = pull(&dir).unwrap_err();
        assert!(pull_err.contains("No remote"), "{pull_err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_unified_diff_into_hunks_with_patch_headers() {
        let diff = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "index 1111111..2222222 100644\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -1,4 +1,5 @@ fn one() {\n",
            " line a\n",
            "-old b\n",
            "+new b\n",
            "+added c\n",
            " line d\n",
            " line e\n",
            "@@ -20,2 +21,2 @@ fn two() {\n",
            "-remove me\n",
            "+replace me\n",
            " tail\n",
        );
        let parsed = parse_diff(diff, false);
        assert!(!parsed.binary);
        assert_eq!(parsed.hunks.len(), 2);
        let first = &parsed.hunks[0];
        assert_eq!(first.old_start, 1);
        assert_eq!(first.old_len, 4);
        assert_eq!(first.new_start, 1);
        assert_eq!(first.new_len, 5);
        assert_eq!(first.heading, "fn one() {");
        assert_eq!(first.added(), 2);
        assert_eq!(first.removed(), 1);
        assert!(first
            .file_header
            .contains("diff --git a/src/lib.rs b/src/lib.rs"));
        assert!(first.file_header.contains("--- a/src/lib.rs"));
        assert!(first
            .patch()
            .starts_with("diff --git a/src/lib.rs b/src/lib.rs\n"));
        assert!(first
            .patch()
            .contains("@@ -1,4 +1,5 @@ fn one() {\n line a\n-old b\n"));
        assert_eq!(
            first
                .patch()
                .lines()
                .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
                .count(),
            2
        );
        let second = &parsed.hunks[1];
        assert_eq!(second.old_start, 20);
        assert_eq!(second.new_start, 21);
        assert_eq!(second.old_len, 2);
        assert_eq!(second.new_len, 2);
        assert_eq!(second.heading, "fn two() {");
    }

    #[test]
    fn parses_binary_and_new_file_diffs() {
        let binary = "diff --git a/logo.png b/logo.png\n\
index 1111111..2222222 100644\n\
Binary files a/logo.png and b/logo.png differ\n";
        let parsed = parse_diff(binary, false);
        assert!(parsed.binary);
        assert!(parsed.hunks.is_empty());
        assert!(parsed.header.contains("logo.png"));

        let new_file = concat!(
            "diff --git a/new.txt b/new.txt\n",
            "new file mode 100644\n",
            "--- /dev/null\n",
            "+++ b/new.txt\n",
            "@@ -0,0 +1,2 @@\n",
            "+first\n",
            "+second\n",
        );
        let parsed = parse_diff(&new_file, true);
        assert!(parsed.staged);
        assert_eq!(parsed.hunks.len(), 1);
        let hunk = &parsed.hunks[0];
        assert!(hunk.targets_new_file());
        assert_eq!(hunk.old_len, 0);
        assert_eq!(hunk.new_len, 2);
        assert_eq!(hunk.added(), 2);
        assert!(hunk.patch().contains("--- /dev/null"));
    }

    #[test]
    fn parses_no_newline_marker_inside_hunk() {
        let diff = concat!(
            "diff --git a/a.txt b/a.txt\n",
            "--- a/a.txt\n",
            "+++ b/a.txt\n",
            "@@ -1 +1 @@\n",
            "-old\n",
            "\\ No newline at end of file\n",
            "+new\n",
            "\\ No newline at end of file\n",
        );
        let parsed = parse_diff(diff, false);
        assert_eq!(parsed.hunks.len(), 1);
        let hunk = &parsed.hunks[0];
        assert_eq!(hunk.lines.len(), 4);
        assert!(hunk
            .patch()
            .contains("\\ No newline at end of file\n+new\n"));
    }

    #[test]
    fn stages_unstages_and_reverts_hunks_in_temp_repo() {
        let dir = temp_repo("hunks");
        let base: String = (1..=24).map(|n| format!("line {n}\n")).collect();
        commit_file(&dir, "big.txt", &base, "Initial commit");
        let mut edited: String = (1..=24)
            .map(|n| match n {
                2 => "line 2 changed\n".to_string(),
                22 => "line 22 changed\n".to_string(),
                _ => format!("line {n}\n"),
            })
            .collect();
        std::fs::write(dir.join("big.txt"), &edited).unwrap();

        let diff = unstaged_diff(&dir, "big.txt").unwrap();
        assert_eq!(diff.hunks.len(), 2, "two distant edits make two hunks");
        let first = diff.hunks[0].clone();

        // Stage only the first hunk.
        stage_hunk(&dir, "big.txt", &first).unwrap();
        let staged = staged_diff(&dir, "big.txt").unwrap();
        assert_eq!(staged.hunks.len(), 1);
        assert!(staged.hunks[0].patch().contains("line 2 changed"));
        assert!(!staged.hunks[0].patch().contains("line 22 changed"));
        let remaining = unstaged_diff(&dir, "big.txt").unwrap();
        assert_eq!(remaining.hunks.len(), 1);
        assert!(remaining.hunks[0].patch().contains("line 22 changed"));
        let status_text = run(&dir, &["status", "--porcelain"]).unwrap();
        assert!(status_text.contains("MM big.txt"), "{status_text}");

        // Unstage the staged hunk again.
        let staged_hunk = staged.hunks[0].clone();
        unstage_hunk(&dir, "big.txt", &staged_hunk).unwrap();
        let status_text = run(&dir, &["status", "--porcelain"]).unwrap();
        assert!(status_text.contains(" M big.txt"), "{status_text}");
        assert!(staged_diff(&dir, "big.txt").unwrap().hunks.is_empty());

        // Revert the second hunk in the working tree.
        let after = unstaged_diff(&dir, "big.txt").unwrap();
        assert_eq!(after.hunks.len(), 2);
        let second = after.hunks[1].clone();
        revert_hunk(&dir, "big.txt", &second).unwrap();
        edited = std::fs::read_to_string(dir.join("big.txt")).unwrap();
        assert!(edited.contains("line 22\n"));
        assert!(!edited.contains("line 22 changed"));
        assert!(edited.contains("line 2 changed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stages_untracked_file_as_hunk_in_temp_repo() {
        let dir = temp_repo("untracked");
        commit_file(&dir, "keep.txt", "keep\n", "Initial commit");
        std::fs::write(dir.join("fresh file.txt"), "alpha\nbeta\n").unwrap();

        let diff = unstaged_diff(&dir, "fresh file.txt").unwrap();
        assert_eq!(diff.hunks.len(), 1);
        let hunk = diff.hunks[0].clone();
        assert!(hunk.targets_new_file());
        assert_eq!(hunk.added(), 2);

        stage_hunk(&dir, "fresh file.txt", &hunk).unwrap();
        let status_text = run(&dir, &["status", "--porcelain"]).unwrap();
        assert!(
            status_text.contains("A  \"fresh file.txt\""),
            "{status_text}"
        );
        let staged = staged_diff(&dir, "fresh file.txt").unwrap();
        assert_eq!(staged.hunks.len(), 1);
        assert!(staged.hunks[0].patch().contains("+alpha"));

        // Unstaging puts it back to untracked.
        unstage_hunk(&dir, "fresh file.txt", &staged.hunks[0]).unwrap();
        let status_text = run(&dir, &["status", "--porcelain"]).unwrap();
        assert!(
            status_text.contains("?? \"fresh file.txt\""),
            "{status_text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_and_deleted_files_report_clear_edges() {
        let dir = temp_repo("edges");
        commit_file(
            &dir,
            "gone.txt",
            "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n",
            "Initial commit",
        );
        std::fs::write(dir.join("blob.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
        let binary = unstaged_diff(&dir, "blob.bin").unwrap();
        assert!(binary.binary);
        assert!(binary.hunks.is_empty());
        assert!(binary.header.contains("blob.bin"));

        std::fs::remove_file(dir.join("gone.txt")).unwrap();
        let deleted = unstaged_diff(&dir, "gone.txt").unwrap();
        assert_eq!(deleted.hunks.len(), 1);
        assert!(deleted.hunks[0].targets_deleted_file());
        // The full deletion hunk stages cleanly.
        stage_hunk(&dir, "gone.txt", &deleted.hunks[0]).unwrap();
        let status_text = run(&dir, &["status", "--porcelain"]).unwrap();
        assert!(status_text.contains("D  gone.txt"), "{status_text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_blame_porcelain_into_annotation() {
        let text = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0 12 12 1\n\
author Ada Lovelace\n\
author-mail <ada@example.com>\n\
author-time 1700000000\n\
author-tz +0000\n\
committer Grace Hopper\n\
committer-time 1700000100\n\
summary Add hunk staging\n\
filename src/git.rs\n\
\tlet x = 1;\n";
        let now = 1_700_000_000 + 2 * 86_400 + 3 * 3600;
        let blame = parse_blame_porcelain(text, now).unwrap();
        assert_eq!(blame.hash, "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0");
        assert_eq!(blame.short_hash(), "a1b2c3d");
        assert_eq!(blame.author, "Ada Lovelace");
        assert_eq!(blame.subject, "Add hunk staging");
        assert_eq!(blame.line, 12);
        assert!(!blame.uncommitted);
        assert_eq!(blame.when, "2 days ago");
        assert_eq!(
            blame.summary(),
            "Ada Lovelace · 2 days ago · Add hunk staging"
        );

        let uncommitted = "0000000000000000000000000000000000000000 3 3 1\n\
author Not Committed Yet\n\
author-time 1700000500\n\
summary Version of file\n\
filename src/git.rs\n\
\tchanged\n";
        let blame = parse_blame_porcelain(uncommitted, 1_700_000_600).unwrap();
        assert!(blame.uncommitted);
        assert_eq!(blame.summary(), "Uncommitted changes");
        assert_eq!(blame.when, "");
        assert_eq!(relative_time(5), "just now");
        assert_eq!(relative_time(60), "1 minute ago");
        assert_eq!(relative_time(7200), "2 hours ago");
        assert_eq!(relative_time(2 * 86_400 * 31), "2 months ago");
        assert_eq!(relative_time(86_400 * 365 + 5), "1 year ago");
    }

    #[test]
    fn reads_blame_for_a_real_line_in_temp_repo() {
        let dir = temp_repo("blame");
        commit_file(&dir, "a.txt", "first\nsecond\nthird\n", "Initial commit");
        let blame = blame_line(&dir, "a.txt", 2).unwrap();
        assert_eq!(blame.author, "Test User");
        assert_eq!(blame.subject, "Initial commit");
        assert_eq!(blame.line, 2);
        assert!(!blame.uncommitted);
        assert!(!blame.when.is_empty());
        assert!(blame_line(&dir, "a.txt", 99).is_err());

        std::fs::write(dir.join("a.txt"), "first\nsecond edited\nthird\n").unwrap();
        let blame = blame_line(&dir, "a.txt", 2).unwrap();
        assert!(blame.uncommitted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn buffer_with(text: &str) -> Buffer {
        Buffer::from_text(Some(std::path::PathBuf::from("conflict.txt")), text)
    }

    #[test]
    fn detects_conflict_blocks_including_diff3_and_multiple() {
        let text = "top\n\
<<<<<<< HEAD\n\
ours one\n\
ours two\n\
=======\n\
theirs one\n\
>>>>>>> feature\n\
middle\n\
<<<<<<< ours label\n\
base version\n\
||||||| base\n\
base line\n\
=======\n\
their line\n\
>>>>>>> other\n";
        let buf = buffer_with(text);
        let blocks = detect_conflicts(&buf.lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].start, 1);
        assert_eq!(blocks[0].separator, 4);
        assert_eq!(blocks[0].end, 6);
        assert_eq!(blocks[0].ours, vec!["ours one", "ours two"]);
        assert_eq!(blocks[0].theirs, vec!["theirs one"]);
        assert_eq!(blocks[0].ours_label, "HEAD");
        assert_eq!(blocks[0].theirs_label, "feature");
        assert!(blocks[0].base_start.is_none());
        assert_eq!(blocks[1].start, 8);
        assert_eq!(blocks[1].base_start, Some(10));
        assert_eq!(blocks[1].separator, 12);
        assert_eq!(blocks[1].end, 14);
        assert_eq!(blocks[1].ours_label, "ours label");
        assert_eq!(blocks[1].theirs_label, "other");

        let clean = buffer_with("no\nmarkers\n<<<<<<< without end\n");
        assert!(detect_conflicts(&clean.lines).is_empty());
    }

    #[test]
    fn resolves_conflicts_with_current_incoming_and_both_undoably() {
        let text = "before\n\
<<<<<<< HEAD\n\
ours\n\
=======\n\
theirs\n\
>>>>>>> incoming\n\
after\n";
        let block = detect_conflicts(&buffer_with(text).lines).remove(0);

        let mut buf = buffer_with(text);
        assert!(resolve_conflict(&mut buf, &block, ConflictChoice::Current));
        assert_eq!(buf.text(), "before\nours\nafter\n");
        assert!(buf.dirty);
        assert!(buf.undo());
        assert_eq!(buf.text(), text);

        let mut buf = buffer_with(text);
        assert!(resolve_conflict(&mut buf, &block, ConflictChoice::Incoming));
        assert_eq!(buf.text(), "before\ntheirs\nafter\n");
        assert!(buf.dirty);

        let mut buf = buffer_with(text);
        assert!(resolve_conflict(&mut buf, &block, ConflictChoice::Both));
        assert_eq!(buf.text(), "before\nours\ntheirs\nafter\n");
        assert!(buf.undo());
        assert_eq!(buf.text(), text);
        assert!(!buf.dirty);

        // A later block keeps the same shape once the first one is resolved.
        let two = format!("{text}{text}");
        let mut buf = buffer_with(&two);
        let blocks = detect_conflicts(&buf.lines);
        assert_eq!(blocks.len(), 2);
        assert!(resolve_conflict(
            &mut buf,
            &blocks[0],
            ConflictChoice::Current
        ));
        let remaining = detect_conflicts(&buf.lines);
        assert_eq!(remaining.len(), 1);
        assert!(resolve_conflict(
            &mut buf,
            &remaining[0],
            ConflictChoice::Incoming
        ));
        assert_eq!(buf.text(), "before\nours\nafter\nbefore\ntheirs\nafter\n");
    }
}
