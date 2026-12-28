//! Minimal Git integration through the installed `git` binary: status,
//! stage/unstage, commit, branches, remote sync and recent history. No
//! libgit2, no extra dependencies.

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

fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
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
}
