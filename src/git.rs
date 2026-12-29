//! Minimal Git integration through the installed `git` binary: status,
//! stage/unstage, commit, branches, remote sync and recent history. No
//! libgit2, no extra dependencies.

use std::collections::HashSet;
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
    /// Parent hashes (full or abbreviated as git prints them), used to draw
    /// the commit graph lanes.
    pub parents: Vec<String>,
    /// Ref decorations from `git log --decorate` (`HEAD -> main`, `tag: v1`).
    pub refs: Vec<String>,
}

/// One stash entry from `git stash list`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StashEntry {
    /// Position in the stash stack; `0` is the most recent.
    pub index: usize,
    /// Full ref name, e.g. `stash@{0}`.
    pub selector: String,
    pub message: String,
    pub when: String,
}

impl StashEntry {
    pub fn display(&self) -> String {
        if self.message.is_empty() {
            self.selector.clone()
        } else {
            format!("{}: {}", self.selector, self.message)
        }
    }
}

/// One row of the commit graph: where the commit's node sits and which
/// neighbouring lanes carry lines through it or merge into it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphRow {
    /// Column of this commit's node.
    pub lane: usize,
    /// Total lane columns active in this row.
    pub lanes: usize,
    /// Other lanes with a vertical line passing through the row.
    pub lines: Vec<usize>,
    /// Lanes that join this commit (additional parents / branch edges).
    pub joins: Vec<usize>,
    /// Whether the node's own lane continues below it toward its first parent.
    pub continues: bool,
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
    pub stashes: Vec<StashEntry>,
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

/// Recent commits, newest first, with parents and ref decorations.
pub fn log(root: &Path, limit: usize) -> Result<Vec<GitCommit>, String> {
    let count = limit.max(1).to_string();
    let text = run(
        root,
        &[
            "log",
            "-n",
            &count,
            "--decorate=short",
            "--format=%h%x1f%p%x1f%an%x1f%cr%x1f%s%x1f%D%x1e",
        ],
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
        let parents_raw = parts.next().unwrap_or("").trim();
        let author = parts.next().unwrap_or("").trim();
        let when = parts.next().unwrap_or("").trim();
        let subject = parts.next().unwrap_or("").trim();
        let refs_raw = parts.next().unwrap_or("").trim();
        if hash.is_empty() {
            continue;
        }
        let parents = parents_raw.split_whitespace().map(str::to_string).collect();
        let refs = parse_decorations(refs_raw);
        commits.push(GitCommit {
            hash: hash.to_string(),
            subject: subject.to_string(),
            author: author.to_string(),
            when: when.to_string(),
            parents,
            refs,
        });
    }
    commits
}

/// Splits git's `%D` decoration list ("HEAD -> main, tag: v1.0, origin/main")
/// into individual badges.
pub fn parse_decorations(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Assigns each commit a graph lane, following first-parent chains and
/// opening lanes for merge parents. Input order must be the log order
/// (children before parents), which is what `git log` prints.
pub fn graph_rows(commits: &[GitCommit]) -> Vec<GraphRow> {
    let mut rows = Vec::with_capacity(commits.len());
    let mut active: Vec<Option<String>> = Vec::new();
    for (idx, commit) in commits.iter().enumerate() {
        let future: HashSet<&str> = commits[idx..].iter().map(|c| c.hash.as_str()).collect();
        // A commit is expected in the lane its child reserved; otherwise take
        // the first free lane (or open a new one).
        let lane = match active
            .iter()
            .position(|slot| slot.as_deref() == Some(commit.hash.as_str()))
        {
            Some(i) => i,
            None => match active.iter().position(|slot| slot.is_none()) {
                Some(i) => i,
                None => {
                    active.push(None);
                    active.len() - 1
                }
            },
        };
        let mut lines: Vec<usize> = Vec::new();
        for (i, slot) in active.iter().enumerate() {
            if i == lane {
                continue;
            }
            if slot.as_deref().is_some_and(|h| future.contains(h)) {
                lines.push(i);
            }
        }
        let first_parent = commit.parents.first().cloned();
        let mut continues = first_parent.as_deref().is_some_and(|p| future.contains(p));
        let mut joins = Vec::new();
        // A branch commit whose first parent already has a lane joins that
        // lane instead of opening a second reservation for the same commit.
        if continues {
            if let Some(existing) = active
                .iter()
                .enumerate()
                .position(|(i, slot)| i != lane && slot.as_deref() == first_parent.as_deref())
            {
                if !joins.contains(&existing) {
                    joins.push(existing);
                }
                if !lines.contains(&existing) {
                    lines.push(existing);
                }
                continues = false;
            }
        }
        active[lane] = if continues {
            first_parent.clone()
        } else {
            None
        };
        for parent in commit.parents.iter().skip(1) {
            if !future.contains(parent.as_str()) {
                continue;
            }
            let target = match active
                .iter()
                .position(|slot| slot.as_deref() == Some(parent.as_str()))
            {
                Some(i) => i,
                None => {
                    let i = active
                        .iter()
                        .position(|slot| slot.is_none())
                        .unwrap_or_else(|| {
                            active.push(None);
                            active.len() - 1
                        });
                    active[i] = Some(parent.clone());
                    i
                }
            };
            if target != lane {
                if !joins.contains(&target) {
                    joins.push(target);
                }
                if !lines.contains(&target) {
                    lines.push(target);
                }
            }
        }
        // Drop reservations whose commit is not in this slice of history so
        // lanes get reused instead of growing without bound, and fold lanes
        // that converged on this commit.
        for slot in active.iter_mut() {
            if slot
                .as_deref()
                .is_some_and(|h| !future.contains(h) || h == commit.hash.as_str())
            {
                *slot = None;
            }
        }
        let lanes = active
            .iter()
            .enumerate()
            .filter(|(i, s)| s.is_some() || *i == lane)
            .map(|(i, _)| i + 1)
            .max()
            .unwrap_or(lane + 1)
            .max(lane + 1);
        rows.push(GraphRow {
            lane,
            lanes,
            lines,
            joins,
            continues,
        });
    }
    rows
}

/// Parses `git stash list --format=%gd%x1f%gs%x1f%cr%x1e`, also accepting the
/// plain one-line `stash@{0}: WIP on main: ...` form.
pub fn parse_stash_list(text: &str) -> Vec<StashEntry> {
    let mut out = Vec::new();
    for record in text.split('\x1e') {
        for record in record.lines() {
            let record = record.trim();
            if record.is_empty() {
                continue;
            }
            if record.contains('\x1f') {
                let mut parts = record.split('\x1f');
                let selector = parts.next().unwrap_or("").trim().to_string();
                let message = parts.next().unwrap_or("").trim().to_string();
                let when = parts.next().unwrap_or("").trim().to_string();
                if selector.is_empty() {
                    continue;
                }
                out.push(StashEntry {
                    index: stash_index_of(&selector).unwrap_or(out.len()),
                    selector,
                    message,
                    when,
                });
            } else {
                let Some((selector, message)) = record.split_once(':') else {
                    continue;
                };
                let selector = selector.trim();
                if !selector.starts_with("stash@{") {
                    continue;
                }
                out.push(StashEntry {
                    index: stash_index_of(selector).unwrap_or(out.len()),
                    selector: selector.to_string(),
                    message: message.trim().to_string(),
                    when: String::new(),
                });
            }
        }
    }
    out
}

fn stash_index_of(selector: &str) -> Option<usize> {
    let inner = selector.strip_prefix("stash@{")?.strip_suffix('}')?;
    inner.trim().parse().ok()
}

/// Entries on the stash stack, newest first.
pub fn stash_list(root: &Path) -> Result<Vec<StashEntry>, String> {
    let text = run(root, &["stash", "list", "--format=%gd%x1f%gs%x1f%cr%x1e"])?;
    Ok(parse_stash_list(&text))
}

/// Saves the working tree's tracked changes to a new stash entry.
pub fn stash_push(root: &Path, message: &str) -> Result<(), String> {
    let st = status(root);
    if st.entries.iter().all(|e| e.label() == "Untracked") {
        return Err("No tracked changes to stash.".into());
    }
    let message = if message.trim().is_empty() {
        "WIP"
    } else {
        message.trim()
    };
    run(root, &["stash", "push", "-m", message])
        .map(|_| ())
        .map_err(|err| stash_error(&err))
}

pub fn stash_apply(root: &Path, index: usize) -> Result<(), String> {
    let selector = format!("stash@{{{index}}}");
    run(root, &["stash", "apply", &selector])
        .map(|_| ())
        .map_err(|err| stash_error(&err))
}

pub fn stash_pop(root: &Path, index: usize) -> Result<(), String> {
    let selector = format!("stash@{{{index}}}");
    run(root, &["stash", "pop", &selector])
        .map(|_| ())
        .map_err(|err| stash_error(&err))
}

pub fn stash_drop(root: &Path, index: usize) -> Result<(), String> {
    let selector = format!("stash@{{{index}}}");
    run(root, &["stash", "drop", &selector])
        .map(|_| ())
        .map_err(|err| stash_error(&err))
}

fn stash_error(err: &str) -> String {
    let lower = err.to_lowercase();
    if lower.contains("conflict") {
        return "The stash was applied with conflicts. Resolve them in the Changes list."
            .to_string();
    }
    if lower.contains("no stash entries found") || lower.contains("is not a valid reference") {
        return "That stash no longer exists. Refresh and try again.".to_string();
    }
    friendly_git_error(err)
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
    out.stashes = stash_list(root).unwrap_or_default();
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

/// Zero-context working-tree diff against HEAD, the input for inline editor
/// change markers. Untracked files have no HEAD version, so they degrade to
/// an empty diff.
pub fn working_diff(root: &Path, path: &str) -> Result<ParsedDiff, String> {
    if !is_tracked(root, path) {
        return Ok(ParsedDiff::default());
    }
    let text = run(
        root,
        &["diff", "--no-color", "--unified=0", "HEAD", "--", path],
    )?;
    Ok(parse_diff(&text, false))
}

/// Whether an inline-marked line is a brand-new line or an edit of an
/// existing one (a change block that also deletes lines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    Added,
    Modified,
}

/// One working-tree line (0-based) that differs from HEAD.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMark {
    pub line: usize,
    pub kind: MarkKind,
    /// Index of the hunk in the parsed diff, so one change can be reverted.
    pub hunk: usize,
}

/// Maps each hunk of a unified diff to the 0-based lines in the new file that
/// were added (green) or modified (amber). Deletion-only hunks mark the line
/// where the removed text used to start.
pub fn line_marks(diff: &ParsedDiff) -> Vec<LineMark> {
    let mut marks: Vec<LineMark> = Vec::new();
    for (hi, hunk) in diff.hunks.iter().enumerate() {
        let mut new_line = if hunk.new_start == 0 {
            1
        } else {
            hunk.new_start
        };
        let mut added: Vec<usize> = Vec::new();
        let mut removed = false;
        let flush =
            |added: &mut Vec<usize>, removed: &mut bool, next: usize, marks: &mut Vec<LineMark>| {
                if !added.is_empty() {
                    let kind = if *removed {
                        MarkKind::Modified
                    } else {
                        MarkKind::Added
                    };
                    for ln in added.iter() {
                        marks.push(LineMark {
                            line: ln.saturating_sub(1),
                            kind,
                            hunk: hi,
                        });
                    }
                } else if *removed {
                    marks.push(LineMark {
                        line: next.saturating_sub(1),
                        kind: MarkKind::Modified,
                        hunk: hi,
                    });
                }
                added.clear();
                *removed = false;
            };
        for raw in &hunk.lines {
            match raw.chars().next() {
                Some('+') => {
                    added.push(new_line);
                    new_line += 1;
                }
                Some('-') => removed = true,
                Some(' ') | None => {
                    flush(&mut added, &mut removed, new_line, &mut marks);
                    new_line += 1;
                }
                Some('\\') | Some(_) => {}
            }
        }
        flush(&mut added, &mut removed, new_line, &mut marks);
    }
    marks.sort_by_key(|m| m.line);
    marks.dedup_by_key(|m| m.line);
    marks
}

/// Builds the forward patch that undoes one hunk: `---`/`+++` swapped, hunk
/// range reversed, and `+`/`-` body lines exchanged. Pair it with
/// `git apply --unidiff-zero` because inline diffs carry no context.
pub fn reverse_hunk_patch(hunk: &Hunk) -> String {
    let mut out = String::new();
    let mut header: Vec<String> = hunk.file_header.lines().map(|l| l.to_string()).collect();
    let minus = header.iter().position(|l| l.starts_with("--- "));
    let plus = header.iter().position(|l| l.starts_with("+++ "));
    if let (Some(m), Some(p)) = (minus, plus) {
        let m_line = header[m].clone();
        let p_line = header[p].clone();
        header[m] = format!("--- {}", p_line[4..].trim_end());
        header[p] = format!("+++ {}", m_line[4..].trim_end());
    }
    for line in &header {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&format!(
        "@@ -{},{} +{},{} @@",
        hunk.new_start, hunk.new_len, hunk.old_start, hunk.old_len
    ));
    if !hunk.heading.is_empty() {
        out.push(' ');
        out.push_str(&hunk.heading);
    }
    out.push('\n');
    for line in &hunk.lines {
        match line.chars().next() {
            Some('+') => {
                out.push('-');
                out.push_str(&line[1..]);
                out.push('\n');
            }
            Some('-') => {
                out.push('+');
                out.push_str(&line[1..]);
                out.push('\n');
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// Reverts one zero-context working-tree hunk by applying its reverse patch.
pub fn revert_working_hunk(root: &Path, _path: &str, hunk: &Hunk) -> Result<(), String> {
    let patch = reverse_hunk_patch(hunk);
    apply_patch(root, &patch, &["--unidiff-zero"]).map_err(|e| translate_apply_error(e, hunk))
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

// ---------------------------------------------------------------------------
// AI commit messages and GitHub pull requests through the `gh` CLI.
// ---------------------------------------------------------------------------

/// Longest diff handed to the model when drafting a commit message or PR.
pub const PROMPT_DIFF_BUDGET: usize = 12_000;

/// Shown when the GitHub CLI is not installed or not on `PATH`.
pub const GH_MISSING_HELP: &str = "GitHub CLI (gh) is not installed. Install it from https://cli.github.com, run `gh auth login`, then try again.";

/// Cut a diff down to roughly `budget` characters on a line boundary and say
/// how much was left out, so a huge change still gets a useful prompt.
pub fn truncate_for_prompt(diff: &str, budget: usize) -> String {
    let lines: Vec<&str> = diff.lines().collect();
    let total_chars: usize = diff.chars().count();
    if total_chars <= budget {
        return diff.to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    let mut shown = 0usize;
    for line in &lines {
        let len = line.chars().count() + 1;
        if used + len > budget {
            break;
        }
        out.push_str(line);
        out.push('\n');
        used += len;
        shown += 1;
    }
    if shown == 0 && !lines.is_empty() {
        let head: String = lines[0].chars().take(budget).collect();
        out.push_str(&head);
        out.push('\n');
        shown = 1;
    }
    out.push_str(&format!(
        "… ({shown} of {} diff lines shown, truncated to fit the prompt)\n",
        lines.len()
    ));
    out
}

/// Prompt asking the model for a conventional-commit message from a diff.
pub fn build_commit_prompt(branch: &str, files: &[String], diff: &str) -> String {
    let list = if files.is_empty() {
        "(no files listed)".to_string()
    } else {
        files
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    };
    let diff = truncate_for_prompt(diff, PROMPT_DIFF_BUDGET);
    format!(
        "Write a Git commit message for the changes below.\n\n\
         Rules:\n\
         - First line: a conventional commit subject like `type(scope): summary` (type is one of feat, fix, docs, refactor, perf, test, build, chore, style, ci).\n\
         - Keep the subject under 72 characters, imperative mood, no trailing period.\n\
         - If the change needs explanation add one blank line and a short body wrapped at 72 columns; skip the body for small changes.\n\
         - Reply with the commit message only: no markdown fences, no preamble, no commentary.\n\n\
         Branch: {branch}\n\
         Changed files:\n{list}\n\n\
         Diff:\n{diff}"
    )
}

fn is_fence(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("```") || t.starts_with("~~~")
}

fn strip_label(line: &str) -> &str {
    let mut t = line.trim();
    loop {
        let before = t;
        t = t
            .trim_start_matches(['*', '#', '>', ' '])
            .trim_end_matches(['*', ' ']);
        if t == before {
            break;
        }
    }
    t
}

fn unquote(text: &str) -> String {
    let t = text.trim();
    for quote in ['"', '\'', '`'] {
        if t.len() >= 2 && t.starts_with(quote) && t.ends_with(quote) {
            return t[1..t.len() - 1].trim().to_string();
        }
    }
    t.to_string()
}

/// Tidy a model reply into a commit message: drop fences and labels, collapse
/// blank runs, keep the subject on one line and bound the total length.
pub fn clean_commit_message(raw: &str) -> String {
    let mut lines: Vec<String> = raw
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| !is_fence(l))
        .map(|l| l.trim_end().to_string())
        .collect();
    while let Some(first) = lines.first() {
        let t = strip_label(first);
        if t.is_empty() {
            lines.remove(0);
            continue;
        }
        let lower = t.to_lowercase();
        if (lower.starts_with("commit message")
            || lower.starts_with("here is")
            || lower.starts_with("suggested commit"))
            && t.ends_with(':')
        {
            lines.remove(0);
            continue;
        }
        break;
    }
    let mut cleaned: Vec<String> = Vec::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            if cleaned.last().is_some_and(|l| !l.is_empty()) {
                cleaned.push(String::new());
            }
            continue;
        }
        cleaned.push(t.to_string());
    }
    while cleaned.last().is_some_and(|l| l.is_empty()) {
        cleaned.pop();
    }
    if let Some(subject) = cleaned.first_mut() {
        let plain = unquote(strip_label(subject));
        let plain = plain.trim_start_matches("- ").to_string();
        *subject = plain;
    }
    if cleaned.first().is_some_and(|l| l.is_empty()) {
        cleaned.remove(0);
    }
    let mut text = cleaned.join("\n");
    if text.chars().count() > 2000 {
        text = text
            .chars()
            .take(2000)
            .collect::<String>()
            .trim_end()
            .to_string();
    }
    text
}

/// Title and description drafted for a pull request.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrDraft {
    pub title: String,
    pub body: String,
}

fn collapse_blank_runs(lines: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let t = line.trim_end();
        if t.trim().is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
            continue;
        }
        out.push(t.to_string());
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// Parse a model reply that should hold `TITLE: …` and `BODY:` (or a first
/// line title followed by the description). Tolerates fences and markdown
/// emphasis around the labels.
pub fn parse_pr_draft(raw: &str) -> PrDraft {
    let lines: Vec<String> = raw
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| !is_fence(l))
        .map(|l| l.to_string())
        .collect();
    let mut title = String::new();
    let mut body_lines: Vec<String> = Vec::new();
    let mut saw_body_label = false;
    for line in &lines {
        let t = strip_label(line);
        let lower = t.to_lowercase();
        let is_body_label = lower.starts_with("body:")
            || lower.starts_with("description:")
            || lower.starts_with("summary:");
        let body_label_rest = |t: &str| {
            t.split_once(':')
                .map(|(_, r)| r.trim().to_string())
                .unwrap_or_default()
        };
        if title.is_empty() && !saw_body_label {
            if lower.starts_with("title:") {
                let rest = t.split_once(':').map(|(_, r)| r).unwrap_or("");
                title = unquote(strip_label(rest));
                continue;
            }
            if is_body_label {
                saw_body_label = true;
                let rest = body_label_rest(t);
                if !rest.is_empty() {
                    body_lines.push(rest);
                }
                continue;
            }
            if t.trim().is_empty() {
                continue;
            }
            title = unquote(t.trim_start_matches('#').trim());
            continue;
        }
        if t.trim().is_empty() {
            if body_lines.last().is_some_and(|l| !l.is_empty()) {
                body_lines.push(String::new());
            }
            continue;
        }
        if !saw_body_label && body_lines.is_empty() && is_body_label {
            saw_body_label = true;
            let rest = body_label_rest(t);
            if !rest.is_empty() {
                body_lines.push(rest);
            }
            continue;
        }
        body_lines.push(line.clone());
    }
    let body = collapse_blank_runs(&body_lines);
    let body = if body.chars().count() > 4000 {
        body.chars()
            .take(4000)
            .collect::<String>()
            .trim_end()
            .to_string()
    } else {
        body
    };
    PrDraft {
        title: title.trim().to_string(),
        body,
    }
}

/// Turn `feature/add-ai-commit` into `Add ai commit`.
pub fn humanize_branch(branch: &str) -> String {
    let tail = branch.rsplit('/').next().unwrap_or(branch);
    let words: Vec<String> = tail
        .split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect();
    if words.is_empty() {
        return "Update branch".to_string();
    }
    let mut out = words.join(" ");
    let mut chars = out.chars();
    if let Some(first) = chars.next() {
        out = format!("{}{}", first.to_uppercase(), chars.as_str());
    }
    out
}

/// A sensible PR draft when the model is not available: title from the branch
/// name and a bullet list of the branch's commits.
pub fn fallback_pr_draft(branch: &str, commits: &[String]) -> PrDraft {
    let title = humanize_branch(branch);
    let mut body = String::from("## Summary\n\n");
    if commits.is_empty() {
        body.push_str(&format!("Updates from `{branch}`.\n"));
    } else {
        for subject in commits.iter().take(12) {
            body.push_str(&format!("- {subject}\n"));
        }
        if commits.len() > 12 {
            body.push_str(&format!("- … and {} more commits\n", commits.len() - 12));
        }
    }
    PrDraft { title, body }
}

/// Prompt asking the model for a PR title and description for the branch.
pub fn build_pr_prompt(branch: &str, base: &str, commits: &[String], diff: &str) -> String {
    let list = if commits.is_empty() {
        "(no commits)".to_string()
    } else {
        commits
            .iter()
            .take(30)
            .map(|c| format!("- {c}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let diff = truncate_for_prompt(diff, PROMPT_DIFF_BUDGET);
    format!(
        "Write a pull request title and description for branch `{branch}` targeting `{base}`.\n\n\
         Rules:\n\
         - Title: a concise summary of the whole change, under 72 characters, no trailing period.\n\
         - Description: GitHub-flavored markdown with a short `## Summary` section and a `## Changes` bullet list. Mention behaviour changes, not every file. Do not invent testing that did not happen.\n\
         - Reply in exactly this format:\n\
         TITLE: <title>\n\
         BODY:\n\
         <markdown description>\n\n\
         Commits:\n{list}\n\n\
         Diff:\n{diff}"
    )
}

/// Base branch to preselect for a PR: `main`, else `master`, else `main`.
pub fn pr_base_default(branches: &[String]) -> String {
    if branches.iter().any(|b| b == "main") {
        "main".to_string()
    } else if branches.iter().any(|b| b == "master") {
        "master".to_string()
    } else {
        "main".to_string()
    }
}

/// The diff for the pending commit: staged changes when there are any,
/// otherwise the whole working-tree diff against HEAD, otherwise a preview of
/// untracked files.
pub fn commit_diff_text(root: &Path) -> Result<String, String> {
    let staged = run(root, &["diff", "--cached"]).unwrap_or_default();
    if !staged.trim().is_empty() {
        return Ok(staged);
    }
    let working = run(root, &["diff", "HEAD"]).unwrap_or_default();
    if !working.trim().is_empty() {
        return Ok(working);
    }
    let mut text = String::new();
    for entry in status(root).entries {
        if entry.index != '?' || entry.work != '?' {
            continue;
        }
        let abs = root.join(&entry.path);
        let Ok(bytes) = std::fs::read(&abs) else {
            continue;
        };
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().take(80).collect();
        text.push_str(&format!(
            "diff --git a/{0} b/{0}\nnew file mode 100644\n--- /dev/null\n+++ b/{0}\n@@ -0,0 +1,{1} @@\n",
            entry.path,
            lines.len()
        ));
        for line in lines {
            text.push('+');
            text.push_str(line);
            text.push('\n');
        }
    }
    if text.trim().is_empty() {
        Err("No changes to describe. Stage or edit something first.".into())
    } else {
        Ok(text)
    }
}

/// Commit subjects on HEAD that are not on `base`.
pub fn branch_commits(root: &Path, base: &str) -> Result<Vec<String>, String> {
    let range = format!("{base}..HEAD");
    let text = run(root, &["log", "--format=%s", &range])?;
    Ok(text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Diff of HEAD against the merge base with `base`.
pub fn branch_diff_text(root: &Path, base: &str) -> Result<String, String> {
    let three = format!("{base}...HEAD");
    run(root, &["diff", &three]).or_else(|_| {
        let two = format!("{base}..HEAD");
        run(root, &["diff", &two])
    })
}

// --- GitHub CLI (`gh`) -----------------------------------------------------

fn gh_command() -> Command {
    let mut cmd = Command::new("gh");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Whether the `gh` CLI is installed and runnable.
pub fn gh_available() -> bool {
    gh_command()
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Runs a program and returns its stdout; on failure returns stderr.
pub type ProgramRunner<'a> = dyn Fn(&str, &[String], &Path) -> Result<String, String> + 'a;

fn default_program_runner(program: &str, args: &[String], cwd: &Path) -> Result<String, String> {
    let mut cmd = if program == "gh" {
        gh_command()
    } else {
        Command::new(program)
    };
    cmd.current_dir(cwd).args(args);
    let output = cmd
        .output()
        .map_err(|e| format!("{program} is not available: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        let err = stderr.trim();
        Err(if err.is_empty() {
            format!("{program} command failed")
        } else {
            err.to_string()
        })
    }
}

/// Translate the common `gh` failures into one clear sentence.
pub fn friendly_gh_error(err: &str) -> String {
    let lower = err.to_lowercase();
    if lower.contains("is not available") || lower.contains("program not found") {
        return GH_MISSING_HELP.to_string();
    }
    if lower.contains("gh auth login")
        || lower.contains("not logged")
        || lower.contains("authentication")
        || lower.contains("http 401")
        || lower.contains("bad credentials")
        || lower.contains("requires authentication")
    {
        return "GitHub CLI is not signed in. Run `gh auth login` in a terminal, then try again."
            .to_string();
    }
    if lower.contains("not a git repository") {
        return "Open a folder inside a GitHub repository first.".to_string();
    }
    if lower.contains("already exists") {
        return "A pull request for this branch already exists.".to_string();
    }
    if lower.contains("no commits between") {
        return "The base branch already contains every commit on this branch.".to_string();
    }
    if lower.contains("no pull requests found")
        || lower.contains("no open pull requests")
        || lower.contains("could not resolve to a pullrequest")
    {
        return "No pull request exists for this branch yet.".to_string();
    }
    if lower.contains("not a github") || lower.contains("none of the git remotes") {
        return "This repository has no GitHub remote. Add one with `git remote add origin <url>`."
            .to_string();
    }
    let text = err.trim();
    if text.is_empty() {
        "gh command failed".to_string()
    } else {
        text.to_string()
    }
}

/// Arguments for `gh pr create`, in order.
pub fn gh_pr_create_args(base: &str, title: &str, body: &str, head: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "pr".to_string(),
        "create".to_string(),
        "--base".to_string(),
        base.trim().to_string(),
    ];
    if let Some(head) = head.map(str::trim).filter(|h| !h.is_empty()) {
        args.push("--head".to_string());
        args.push(head.to_string());
    }
    args.push("--title".to_string());
    args.push(title.trim().lines().collect::<Vec<_>>().join(" "));
    args.push("--body".to_string());
    args.push(body.to_string());
    args
}

/// Arguments for reading the pull request of the current branch as JSON.
pub fn gh_pr_view_args(branch: Option<&str>) -> Vec<String> {
    let mut args = vec!["pr".to_string(), "view".to_string()];
    if let Some(branch) = branch.map(str::trim).filter(|b| !b.is_empty()) {
        args.push(branch.to_string());
    }
    args.push("--json".to_string());
    args.push("number,url,state,baseRefName,headRefName,title".to_string());
    args
}

/// Arguments for opening the current branch's pull request in the browser.
pub fn gh_pr_web_args(branch: Option<&str>) -> Vec<String> {
    let mut args = vec!["pr".to_string(), "view".to_string()];
    if let Some(branch) = branch.map(str::trim).filter(|b| !b.is_empty()) {
        args.push(branch.to_string());
    }
    args.push("--web".to_string());
    args
}

/// Pull request metadata reported by `gh pr view --json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GhPrInfo {
    pub number: u64,
    pub url: String,
    pub state: String,
    pub base: String,
    pub head: String,
    pub title: String,
}

/// Parse the JSON printed by `gh pr view --json number,url,state,baseRefName,headRefName,title`.
pub fn parse_gh_pr_json(text: &str) -> Option<GhPrInfo> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    let url = value
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if url.is_empty() {
        return None;
    }
    let field = |key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    };
    Some(GhPrInfo {
        number: value.get("number").and_then(|v| v.as_u64()).unwrap_or(0),
        url,
        state: field("state"),
        base: field("baseRefName"),
        head: field("headRefName"),
        title: field("title"),
    })
}

/// Find the pull request URL in `gh pr create` output.
pub fn parse_pr_url(output: &str) -> Option<String> {
    for token in output.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '[' | ']' | '<' | '>' | ',' | '.' | ';' | '"' | '\''
            )
        });
        if trimmed.starts_with("https://")
            && trimmed.contains("/pull/")
            && trimmed
                .rsplit('/')
                .next()
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Create a pull request through an injected runner and return its URL.
pub fn gh_pr_create_with(
    runner: &ProgramRunner<'_>,
    root: &Path,
    base: &str,
    title: &str,
    body: &str,
    head: Option<&str>,
) -> Result<String, String> {
    if base.trim().is_empty() {
        return Err("Pick a base branch first.".into());
    }
    if title.trim().is_empty() {
        return Err("Write a pull request title first.".into());
    }
    let args = gh_pr_create_args(base, title, body, head);
    let out = runner("gh", &args, root).map_err(|err| friendly_gh_error(&err))?;
    parse_pr_url(&out).ok_or_else(|| format!("gh did not print a pull request URL: {}", out.trim()))
}

/// Read the open pull request for a branch (the current branch when `branch`
/// is `None`); `Ok(None)` means the branch has none yet.
pub fn gh_pr_for_branch_with(
    runner: &ProgramRunner<'_>,
    root: &Path,
    branch: Option<&str>,
) -> Result<Option<GhPrInfo>, String> {
    let args = gh_pr_view_args(branch);
    match runner("gh", &args, root) {
        Ok(out) => Ok(parse_gh_pr_json(&out)),
        Err(err) => {
            let lower = err.to_lowercase();
            if lower.contains("no pull requests found") || lower.contains("no open pull requests") {
                Ok(None)
            } else {
                Err(friendly_gh_error(&err))
            }
        }
    }
}

/// Create a pull request for the current branch with the installed `gh`.
pub fn gh_pr_create(
    root: &Path,
    base: &str,
    title: &str,
    body: &str,
    head: Option<&str>,
) -> Result<String, String> {
    if !gh_available() {
        return Err(GH_MISSING_HELP.into());
    }
    gh_pr_create_with(&default_program_runner, root, base, title, body, head)
}

/// Look up the pull request of a branch (`None` for the current branch).
pub fn gh_pr_for_branch(root: &Path, branch: Option<&str>) -> Result<Option<GhPrInfo>, String> {
    if !gh_available() {
        return Err(GH_MISSING_HELP.into());
    }
    gh_pr_for_branch_with(&default_program_runner, root, branch)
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
        let text = "a1b2c3d\x1f9f8e7d6\x1fAda Lovelace\x1f2 hours ago\x1fAdd branch switcher\x1fHEAD -> main, tag: v0.1.26\x1e\n\
                    f9e8d7c\x1f\x1fGrace Hopper\x1f3 days ago\x1fInitial import\x1f\x1e\n";
        let commits = parse_log(text);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].hash, "a1b2c3d");
        assert_eq!(commits[0].author, "Ada Lovelace");
        assert_eq!(commits[0].when, "2 hours ago");
        assert_eq!(commits[0].subject, "Add branch switcher");
        assert_eq!(commits[0].parents, vec!["9f8e7d6"]);
        assert_eq!(
            commits[0].refs,
            vec!["HEAD -> main".to_string(), "tag: v0.1.26".to_string()]
        );
        assert_eq!(commits[1].hash, "f9e8d7c");
        assert_eq!(commits[1].subject, "Initial import");
        assert!(commits[1].parents.is_empty());
        assert!(commits[1].refs.is_empty());
        assert!(parse_log("").is_empty());
        assert!(parse_log("\n").is_empty());
        assert_eq!(
            parse_decorations("HEAD, origin/main, , tag: v1"),
            vec![
                "HEAD".to_string(),
                "origin/main".to_string(),
                "tag: v1".to_string()
            ]
        );
    }

    #[test]
    fn graphs_linear_and_merged_commits_into_lanes() {
        let commits = vec![
            GitCommit {
                hash: "c1".into(),
                parents: vec!["c2".into()],
                ..Default::default()
            },
            GitCommit {
                hash: "c2".into(),
                parents: vec!["c3".into()],
                ..Default::default()
            },
            GitCommit {
                hash: "c3".into(),
                parents: vec![],
                ..Default::default()
            },
        ];
        let rows = graph_rows(&commits);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.lane == 0 && r.lanes == 1));
        assert!(rows[0].continues && rows[1].continues && !rows[2].continues);
        assert!(rows[0].lines.is_empty());

        // A merge commit opens a second lane for its other parent, and the
        // branch parent later lands in that second lane.
        let merged = vec![
            GitCommit {
                hash: "m".into(),
                parents: vec!["a".into(), "b".into()],
                ..Default::default()
            },
            GitCommit {
                hash: "a".into(),
                parents: vec!["base".into()],
                ..Default::default()
            },
            GitCommit {
                hash: "b".into(),
                parents: vec!["base".into()],
                ..Default::default()
            },
            GitCommit {
                hash: "base".into(),
                parents: vec![],
                ..Default::default()
            },
        ];
        let rows = graph_rows(&merged);
        assert_eq!(rows[0].lane, 0);
        assert_eq!(rows[0].lanes, 2);
        assert!(rows[0].joins.contains(&1), "{:?}", rows[0]);
        assert_eq!(rows[1].lane, 0);
        assert_eq!(rows[2].lane, 1, "branch parent keeps the second lane");
        assert_eq!(rows[3].lane, 0);
        assert!(rows.iter().all(|r| r.lane < r.lanes || r.lanes >= 1));
    }

    #[test]
    fn parses_stash_list_entries() {
        let text = "stash@{0}\x1fWIP on main: a1b2c3d tidy diff\x1f2 minutes ago\x1e\n\
                    stash@{1}\x1fOn feature: experiment\x1f3 days ago\x1e\n";
        let list = parse_stash_list(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].index, 0);
        assert_eq!(list[0].selector, "stash@{0}");
        assert_eq!(list[0].message, "WIP on main: a1b2c3d tidy diff");
        assert_eq!(list[0].when, "2 minutes ago");
        assert_eq!(list[1].index, 1);
        assert_eq!(list[1].display(), "stash@{1}: On feature: experiment");
        // Plain one-line git output still parses.
        let plain = parse_stash_list(
            "stash@{0}: WIP on main: abc123 msg\nstash@{1}: WIP on dev: def456 more\n",
        );
        assert_eq!(plain.len(), 2);
        assert_eq!(plain[0].index, 0);
        assert_eq!(plain[0].message, "WIP on main: abc123 msg");
        assert_eq!(plain[1].index, 1);
        assert!(parse_stash_list("").is_empty());
    }

    #[test]
    fn maps_unified_diff_hunks_to_inline_marks() {
        let diff = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -1,0 +1,2 @@\n",
            "+first new\n",
            "+second new\n",
            "@@ -5,1 +7,1 @@\n",
            "-old five\n",
            "+new five\n",
            "@@ -10,1 +12,2 @@\n",
            "-remove ten\n",
            "+replace ten\n",
            "+added eleven\n",
            "@@ -20,1 +23,0 @@\n",
            "-deleted twenty\n",
        );
        let parsed = parse_diff(diff, false);
        let marks = line_marks(&parsed);
        assert_eq!(marks.len(), 6, "{marks:?}");
        assert_eq!(marks[0].line, 0);
        assert_eq!(marks[0].kind, MarkKind::Added);
        assert_eq!(marks[0].hunk, 0);
        assert_eq!(marks[1].line, 1);
        assert_eq!(marks[1].kind, MarkKind::Added);
        assert_eq!(marks[2].line, 6);
        assert_eq!(marks[2].kind, MarkKind::Modified);
        assert_eq!(marks[2].hunk, 1);
        assert_eq!(marks[3].line, 11);
        assert_eq!(marks[3].kind, MarkKind::Modified);
        assert_eq!(marks[4].line, 12);
        assert_eq!(marks[4].kind, MarkKind::Modified);
        assert_eq!(marks[5].line, 22, "deletion marks the gap in the new file");
        assert_eq!(marks[5].kind, MarkKind::Modified);
        assert_eq!(marks[5].hunk, 3);
    }

    #[test]
    fn builds_reverse_patch_for_one_hunk() {
        let diff = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "index 1111111..2222222 100644\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -5,1 +5,2 @@ fn five() {\n",
            "-old line\n",
            "+new line\n",
            "+extra line\n",
        );
        let parsed = parse_diff(diff, false);
        let patch = reverse_hunk_patch(&parsed.hunks[0]);
        assert!(patch.contains("--- b/src/lib.rs"), "{patch}");
        assert!(patch.contains("+++ a/src/lib.rs"), "{patch}");
        assert!(patch.contains("@@ -5,2 +5,1 @@ fn five() {"), "{patch}");
        assert!(
            patch.contains("+old line\n-new line\n-extra line\n"),
            "{patch}"
        );
        assert!(!patch.contains("\n+new line"));
    }

    #[test]
    fn stashes_lists_applies_pops_and_drops_in_temp_repo() {
        let dir = temp_repo("stash");
        commit_file(&dir, "a.txt", "one\ntwo\n", "Initial commit");
        std::fs::write(dir.join("a.txt"), "one\nstashed change\n").unwrap();
        stash_push(&dir, "first attempt").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\ntwo\n"
        );
        let list = stash_list(&dir).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].index, 0);
        assert!(
            list[0].message.contains("first attempt"),
            "{}",
            list[0].message
        );
        assert!(!list[0].when.is_empty());

        // Apply keeps the entry; pop removes it.
        stash_apply(&dir, 0).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\nstashed change\n"
        );
        assert_eq!(stash_list(&dir).unwrap().len(), 1);
        git_cli(&dir, &["checkout", "--", "a.txt"]);
        stash_pop(&dir, 0).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "one\nstashed change\n"
        );
        assert!(stash_list(&dir).unwrap().is_empty());
        git_cli(&dir, &["checkout", "--", "a.txt"]);

        // Nothing to stash is reported instead of silently doing nothing.
        assert!(stash_push(&dir, "empty")
            .unwrap_err()
            .contains("No tracked changes"));
        // Dropping a missing stash has a clear message.
        let err = stash_drop(&dir, 4).unwrap_err();
        assert!(err.to_lowercase().contains("stash"), "{err}");

        std::fs::write(dir.join("a.txt"), "one\nsecond stash\n").unwrap();
        stash_push(&dir, "second").unwrap();
        stash_drop(&dir, 0).unwrap();
        assert!(stash_list(&dir).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn working_diff_marks_and_reverts_one_inline_hunk_in_temp_repo() {
        let dir = temp_repo("inline");
        let base: String = (1..=12).map(|n| format!("line {n}\n")).collect();
        commit_file(&dir, "big.txt", &base, "Initial commit");
        commit_file(&dir, "other.txt", "other\n", "Other");
        std::fs::write(dir.join("untracked.txt"), "fresh\n").unwrap();
        // Unchanged and untracked files degrade to no marks.
        assert!(line_marks(&working_diff(&dir, "other.txt").unwrap()).is_empty());
        assert!(line_marks(&working_diff(&dir, "untracked.txt").unwrap()).is_empty());

        let edited: String = (1..=12)
            .map(|n| match n {
                3 => "line 3 changed\n".to_string(),
                10 => "line 10 changed\n".to_string(),
                _ => format!("line {n}\n"),
            })
            .collect();
        std::fs::write(dir.join("big.txt"), &edited).unwrap();
        let diff = working_diff(&dir, "big.txt").unwrap();
        assert_eq!(diff.hunks.len(), 2);
        let marks = line_marks(&diff);
        assert_eq!(marks.iter().map(|m| m.line).collect::<Vec<_>>(), vec![2, 9]);
        assert!(marks.iter().all(|m| m.kind == MarkKind::Modified));

        // Revert only the second hunk via its reverse patch.
        let hunk = diff.hunks[1].clone();
        revert_working_hunk(&dir, "big.txt", &hunk).unwrap();
        let now = std::fs::read_to_string(dir.join("big.txt")).unwrap();
        assert!(now.contains("line 10\n"));
        assert!(!now.contains("line 10 changed"));
        assert!(now.contains("line 3 changed"));
        let remaining = line_marks(&working_diff(&dir, "big.txt").unwrap());
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].line, 2);
        let _ = std::fs::remove_dir_all(&dir);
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
