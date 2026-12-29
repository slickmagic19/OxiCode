use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::agent::client::{auth_from_env, KiloClient};

#[derive(Clone, Debug)]
pub struct KiloBinary {
    pub path: PathBuf,
    pub direct: bool,
}

pub fn platform_dir() -> String {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = std::env::consts::ARCH;
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "kilo.exe"
    } else {
        "kilo"
    }
}

fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Locate a runnable Kilo Code CLI. An explicit path wins, then bundled
/// binaries, then the npm global install, then PATH.
pub fn find_kilo(explicit: Option<&str>) -> Option<KiloBinary> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut explicit_name: Option<String> = None;

    for raw in [
        explicit,
        std::env::var("OXICODE_KILO_BIN").ok().as_deref(),
        std::env::var("KILO_BIN").ok().as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if raw.trim().is_empty() {
            continue;
        }
        let path = PathBuf::from(raw);
        if is_file(&path) {
            return Some(KiloBinary { direct: true, path });
        }
        if !raw.contains(['/', '\\']) {
            explicit_name = Some(raw.to_string());
        }
    }

    let plat = platform_dir();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name()));
            candidates.push(dir.join("vendor").join("kilo").join(&plat).join(exe_name()));
            candidates.push(dir.join("kilo").join(exe_name()));
            candidates.push(
                dir.join("..")
                    .join("vendor")
                    .join("kilo")
                    .join(&plat)
                    .join(exe_name()),
            );
            candidates.push(
                dir.join("resources")
                    .join("vendor")
                    .join("kilo")
                    .join(&plat)
                    .join(exe_name()),
            );
        }
    }

    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for dir in path_dirs {
        let name =
            explicit_name
                .as_deref()
                .unwrap_or(if cfg!(windows) { "kilo.exe" } else { "kilo" });
        candidates.push(dir.join(name));
        if cfg!(windows) {
            candidates.push(dir.join("kilo.cmd"));
        }
    }

    if let Some(appdata) = std::env::var_os("APPDATA") {
        let nm = PathBuf::from(&appdata).join("npm").join("node_modules");
        let base = nm.join("@kilocode").join("cli");
        candidates.push(
            base.join("node_modules")
                .join("@kilocode")
                .join(format!("cli-{plat}"))
                .join("bin")
                .join(exe_name()),
        );
        candidates.push(
            nm.join("@kilocode")
                .join(format!("cli-{plat}"))
                .join("bin")
                .join(exe_name()),
        );
        candidates.push(PathBuf::from(&appdata).join("npm").join("kilo.cmd"));
        candidates.push(PathBuf::from(&appdata).join("npm").join("kilo.exe"));
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        candidates.push(local.join("npm").join("kilo.cmd"));
        candidates.push(local.join("npm").join("kilo.exe"));
        candidates.push(local.join("pnpm").join(exe_name()));
        candidates.push(local.join("pnpm").join("kilo.cmd"));
        candidates.push(local.join("Programs").join("kilo").join(exe_name()));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join("nodejs").join("kilo.cmd"));
    }

    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        candidates.push(home.join(".kilo").join("bin").join(exe_name()));
        candidates.push(home.join(".bun").join("bin").join(exe_name()));
        candidates.push(home.join(".local").join("bin").join(exe_name()));
        candidates.push(
            home.join(".config")
                .join("kilo")
                .join("bin")
                .join(exe_name()),
        );
        candidates.push(home.join(".opencode").join("bin").join(if cfg!(windows) {
            "opencode.exe"
        } else {
            "opencode"
        }));
    }

    for path in candidates {
        if is_file(&path) {
            let direct = path
                .extension()
                .map(|e| e.eq_ignore_ascii_case("exe"))
                .unwrap_or(false)
                || !cfg!(windows);
            return Some(KiloBinary { path, direct });
        }
    }
    None
}

/// What `kilo account status` says about the account right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountCheck {
    SignedIn,
    NotSignedIn,
    /// The CLI could not answer: it is missing, errored, or another Kilo
    /// process (for example the login that is just exiting) holds the lock.
    Unavailable,
}

/// Interpret `kilo account status` output. The real CLI prints
/// `Not signed in to the Kilo personal account` with exit code 1 when signed
/// out, and a signed-in line with exit code 0 when signed in.
pub fn parse_account_status(success: bool, text: &str) -> AccountCheck {
    let lower = text.to_lowercase();
    if lower.contains("another kilo account operation")
        || lower.contains("account lock")
        || lower.contains("lock is held")
        || lower.contains("busy")
    {
        return AccountCheck::Unavailable;
    }
    if lower.contains("not signed in")
        || lower.contains("no active account")
        || lower.contains("signed out")
    {
        return AccountCheck::NotSignedIn;
    }
    if !success {
        return AccountCheck::Unavailable;
    }
    AccountCheck::SignedIn
}

/// Run `kilo account status` once and classify the result.
pub fn probe_account_status(bin: &Path) -> AccountCheck {
    let mut cmd = Command::new(bin);
    cmd.args(["account", "status"]).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(out) = cmd.output() else {
        return AccountCheck::Unavailable;
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    parse_account_status(out.status.success(), &text)
}

/// Ask the CLI for the account state after a login attempt, retrying a few
/// times with short backoff while the account store is still locked. A
/// definite answer (signed in or signed out) is returned immediately.
pub fn verify_account_status(bin: &Path, attempts: usize) -> AccountCheck {
    let mut delay = Duration::from_millis(250);
    for attempt in 0..attempts.max(1) {
        match probe_account_status(bin) {
            AccountCheck::SignedIn => return AccountCheck::SignedIn,
            AccountCheck::NotSignedIn => return AccountCheck::NotSignedIn,
            AccountCheck::Unavailable => {
                if attempt + 1 < attempts {
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(Duration::from_secs(1));
                }
            }
        }
    }
    AccountCheck::Unavailable
}

/// Read `kilo account status`. Returns `(signed_in, message)`.
pub fn account_status(bin: &Path) -> Option<(bool, String)> {
    let mut cmd = Command::new(bin);
    cmd.args(["account", "status"]).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    match parse_account_status(out.status.success(), &text) {
        AccountCheck::SignedIn => Some((true, text.trim().to_string())),
        AccountCheck::NotSignedIn => Some((false, text.trim().to_string())),
        AccountCheck::Unavailable => None,
    }
}

/// `kilo account login --device` arguments, shared by the worker and tests.
pub const LOGIN_ARGS: [&str; 3] = ["account", "login", "--device"];
/// `kilo account logout` arguments, the force sign-out fallback.
pub const LOGOUT_ARGS: [&str; 2] = ["account", "logout"];

/// Sign out with the Kilo CLI itself, used when the server's HTTP sign-out
/// fails. Returns the CLI's output on success, or the concrete error.
pub fn account_logout(bin: &Path) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(LOGOUT_ARGS).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Could not run `kilo account logout`: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = text.trim().to_string();
    if out.status.success() {
        Ok(text)
    } else if text.is_empty() {
        Err(format!("`kilo account logout` failed ({})", out.status))
    } else {
        Err(format!(
            "`kilo account logout` failed ({}): {text}",
            out.status
        ))
    }
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(4096)
}

pub struct KiloServer {
    pub base: String,
    pub port: u16,
    pub version: String,
    pub cli_version: String,
    child: Child,
}

impl KiloServer {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for KiloServer {
    fn drop(&mut self) {
        stop_child(&mut self.child);
        forget_pid(self.child.id());
    }
}

pub fn stop_child(child: &mut Child) {
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }
    #[cfg(windows)]
    kill_tree(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Kills a process and its children without flashing a console window.
#[cfg(windows)]
fn kill_tree(pid: u32) {
    let _ = hidden_command("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .status();
}

/// Starts a console program with no window and no inherited handles, so
/// cleanup during exit never paints a console over the desktop.
#[cfg(windows)]
fn hidden_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Where the pids of the servers we spawn are remembered across runs.
fn registry_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("OxiCode").join("servers.txt")
}

/// Remembers a server PID so a crashed session's server can be found later.
fn record_pid(pid: u32) {
    let path = registry_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut text = std::fs::read_to_string(&path).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&pid.to_string());
    text.push('\n');
    let _ = std::fs::write(&path, text);
}

fn forget_pid(pid: u32) {
    let path = registry_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| l.trim() != pid.to_string())
        .collect();
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = std::fs::write(&path, out);
}

/// Best-effort sweep of Kilo/bun servers left behind by a previous run of this
/// workspace (whose parent process has already exited). Runs in the background
/// at startup so a crash or a force-close never leaks a server heap.
pub fn cleanup_stale_servers(root: &Path) {
    let root = root.to_string_lossy().to_string();
    std::thread::spawn(move || sweep_servers(&root));
}

/// Pids of the servers this app has started and not yet closed, including any
/// a previous run left behind.
pub fn recorded_pids() -> Vec<u32> {
    let Ok(text) = std::fs::read_to_string(registry_path()) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .collect()
}

/// True while any server we started is still running.
pub fn recorded_running() -> bool {
    recorded_pids().into_iter().any(pid_alive)
}

/// Kill the servers we know by pid. `taskkill` is a small native process, so
/// this never stalls the exit the way a PowerShell sweep can.
pub fn kill_recorded_servers() {
    let pids = recorded_pids();
    let _ = std::fs::write(registry_path(), "");
    for pid in pids {
        kill_pid(pid);
    }
}

/// Image name and creation time (seconds since the Unix epoch) of a live pid,
/// so a recycled pid is never mistaken for a Kilo server we started.
#[cfg(windows)]
fn process_created(pid: u32) -> Option<(String, u64)> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn GetProcessTimes(
            process: *mut c_void,
            creation: *mut u64,
            exit: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    // 1601-01-01 to 1970-01-01, in 100 ns ticks.
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;

    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut name = [0u16; 512];
    let mut len = name.len() as u32;
    let mut creation = 0u64;
    let (mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64);
    let named = unsafe { QueryFullProcessImageNameW(handle, 0, name.as_mut_ptr(), &mut len) } != 0;
    let timed =
        unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } != 0;
    unsafe { CloseHandle(handle) };
    if !named || !timed {
        return None;
    }
    let path = String::from_utf16_lossy(&name[..len as usize]);
    let file = path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&path)
        .to_ascii_lowercase();
    Some((file, creation.saturating_sub(EPOCH_DIFF) / 10_000_000))
}

#[cfg(not(windows))]
fn process_created(_pid: u32) -> Option<(String, u64)> {
    None
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    kill_tree(pid);
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

/// Kill Kilo/bun processes still rooted at `root` whose parent is gone.
fn sweep_servers(root: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = exit_sweep_script(Some(Path::new(root)), None);
        let path = std::env::temp_dir().join(format!("oxicode-sweep-{}.ps1", std::process::id()));
        if std::fs::write(&path, &script).is_err() {
            return;
        }
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&path)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = std::fs::remove_file(&path);
    }
    #[cfg(not(windows))]
    {
        let _ = root;
    }
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    unsafe { CloseHandle(handle) };
    true
}

#[cfg(not(windows))]
fn pid_alive(_pid: u32) -> bool {
    false
}

/// The PowerShell an exit sweep runs: kill Kilo/bun servers still rooted at
/// our folder whose parent is gone, then clear the pid registry.
///
/// Deliberately not age-based: after an update the helper relaunches this app
/// within seconds, and its brand-new server has to survive the sweep.
pub fn exit_sweep_script(root: Option<&Path>, script_path: Option<&Path>) -> String {
    let mut body = String::new();
    if let Some(root) = root {
        let root = root.display().to_string().replace('\'', "''");
        body.push_str(&format!(
            "Get-CimInstance Win32_Process | Where-Object {{                $_.Name -in @('kilo.exe','bun.exe') -and $_.CommandLine -and                $_.CommandLine.Contains('{root}') -and                -not (Get-Process -Id $_.ParentProcessId -ErrorAction SilentlyContinue)              }} | ForEach-Object {{ taskkill /F /T /PID $_.ProcessId 2>$null }}; "
        ));
    }
    let registry = registry_path().display().to_string().replace('\'', "''");
    body.push_str(&format!(
        "Remove-Item -LiteralPath '{registry}' -Force -ErrorAction SilentlyContinue; "
    ));
    if let Some(path) = script_path {
        let own = path.display().to_string().replace('\'', "''");
        body.push_str(&format!(
            "Remove-Item -LiteralPath '{own}' -Force -ErrorAction SilentlyContinue; "
        ));
    }
    body
}

/// One last sweep for anything Kilo detached from our process tree, run by the
/// service host so it survives this process exiting.
pub fn spawn_exit_sweep(root: Option<PathBuf>) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let path = std::env::temp_dir().join(format!("oxicode-sweep-{}.ps1", std::process::id()));
        let script = exit_sweep_script(root.as_deref(), Some(&path));
        if std::fs::write(&path, script).is_err() {
            return;
        }
        // Spawned directly instead of through WMI: a Win32_Process.Create child
        // gets no creation flags, so its window was painted before PowerShell
        // could hide it — the console flash seen when closing the app. Its own
        // hidden console is what lets the sweep outlive this process.
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&path)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = root;
    }
}

/// Kills servers recorded by previous runs (crash or force-close). Only a
/// process that is still a kilo/bun older than a minute can be one of those:
/// pids get recycled, and a fresh server of our own must never be the target.
pub fn cleanup_recorded_servers() {
    let pids = recorded_pids();
    let _ = std::fs::write(registry_path(), "");
    let now = now_secs();
    for pid in pids {
        let Some((name, created)) = process_created(pid) else {
            continue;
        };
        let leftover = name == "kilo.exe" || name == "bun.exe" || name == "kilo";
        if leftover && now.saturating_sub(created) > 60 {
            kill_pid(pid);
        }
    }
}

/// Windows Job Object with KILL_ON_JOB_CLOSE. Every Kilo server we spawn is
/// assigned to it, so the OS tears the whole tree down when OxiCode exits —
/// including a crash or a force-kill, where no cleanup code runs.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_ops: u64,
        write_ops: u64,
        other_ops: u64,
        read_bytes: u64,
        write_bytes: u64,
        other_bytes: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimit {
        per_process_user_time: i64,
        per_job_user_time: i64,
        limit_flags: u32,
        minimum_working_set: usize,
        maximum_working_set: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimit {
        basic: BasicLimit,
        io: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(
            attrs: *mut core::ffi::c_void,
            name: *const u16,
        ) -> *mut core::ffi::c_void;
        fn SetInformationJobObject(
            job: *mut core::ffi::c_void,
            class: u32,
            info: *const core::ffi::c_void,
            len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(
            job: *mut core::ffi::c_void,
            process: *mut core::ffi::c_void,
        ) -> i32;
    }

    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;

    fn handle() -> usize {
        static JOB: OnceLock<usize> = OnceLock::new();
        *JOB.get_or_init(|| unsafe {
            let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info = ExtendedLimit::default();
            info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<ExtendedLimit>() as u32,
            );
            if ok == 0 {
                return 0;
            }
            job as usize
        })
    }

    pub fn assign(child: &std::process::Child) {
        let job = handle();
        if job == 0 {
            return;
        }
        unsafe {
            AssignProcessToJobObject(
                job as *mut core::ffi::c_void,
                child.as_raw_handle() as *mut _,
            );
        }
    }
}

/// The Kilo CLI's own config file, where its MCP servers are listed.
fn kilo_config() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("kilo").join("kilo.jsonc"));
        }
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("kilo")
            .join("kilo.jsonc"),
    )
}

/// Drop `//` and `/* */` comments so a `kilo.jsonc` can be round-tripped.
fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = ' ';
                for c in chars.by_ref() {
                    if prev == '*' && c == '/' {
                        break;
                    }
                    prev = c;
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Register this build as an MCP server in Kilo's config so the agent can
/// drive the API client (`OxiCode mcp`). Only the one entry is touched.
pub fn register_api_mcp() {
    let Some(config) = kilo_config() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe = exe.to_string_lossy().to_string();
    let text = std::fs::read_to_string(&config).unwrap_or_else(|_| "{}".to_string());
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&strip_jsonc(&text)) else {
        return;
    };
    let Some(root) = value.as_object_mut() else {
        return;
    };
    let entry = root.entry("mcp").or_insert_with(|| serde_json::json!({}));
    let Some(mcp) = entry.as_object_mut() else {
        return;
    };
    let command = serde_json::json!([exe, "mcp"]);
    let current = mcp
        .get("oxicode-api")
        .and_then(|v| v.get("command"))
        .cloned();
    if current.as_ref() == Some(&command) {
        return;
    }
    mcp.insert(
        "oxicode-api".into(),
        serde_json::json!({ "type": "local", "command": command }),
    );
    if let Some(parent) = config.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&value) {
        let _ = std::fs::write(&config, text);
    }
}

/// Spawn `kilo serve --port <free> --hostname 127.0.0.1` rooted at `cwd`.
pub fn start_server(
    bin: &KiloBinary,
    cwd: &Path,
    log: Sender<String>,
) -> Result<KiloServer, String> {
    register_api_mcp();
    let port = free_port();
    let mut cmd = Command::new(&bin.path);
    cmd.args([
        "serve",
        "--port",
        &port.to_string(),
        "--hostname",
        "127.0.0.1",
    ])
    .current_dir(cwd)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", bin.path.display()))?;
    #[cfg(windows)]
    job::assign(&child);

    if let Some(stdout) = child.stdout.take() {
        let log = log.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                let _ = log.send(format!("[kilo] {line}"));
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let log = log.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                let _ = log.send(format!("[kilo] {line}"));
            }
        });
    }

    let base = format!("http://127.0.0.1:{port}");
    let client = KiloClient::new(base.clone(), auth_from_env());
    match wait_ready(&mut child, &client, Duration::from_secs(60)) {
        Ok(version) => {
            record_pid(child.id());
            Ok(KiloServer {
                base,
                port,
                version,
                cli_version: String::new(),
                child,
            })
        }
        Err(e) => {
            stop_child(&mut child);
            Err(e)
        }
    }
}

fn wait_ready(child: &mut Child, client: &KiloClient, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let mut last = String::from("no response");
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("kilo serve exited early ({status})"));
        }
        match client.health() {
            Ok(version) => return Ok(version),
            Err(e) => last = e,
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(format!("timed out waiting for kilo serve: {last}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_status_classifies_real_cli_output() {
        // Captured verbatim from `kilo account status` on Windows (exit code 1).
        assert_eq!(
            parse_account_status(false, "Not signed in to the Kilo personal account\n"),
            AccountCheck::NotSignedIn
        );
        assert_eq!(
            parse_account_status(true, "Signed in to the Kilo personal account\n"),
            AccountCheck::SignedIn
        );
        assert_eq!(
            parse_account_status(false, "Another Kilo account operation is running"),
            AccountCheck::Unavailable
        );
        assert_eq!(parse_account_status(false, ""), AccountCheck::Unavailable);
    }

    #[test]
    fn platform_dir_is_well_formed() {
        let p = platform_dir();
        assert!(p.starts_with("windows-") || p.starts_with("linux-") || p.starts_with("darwin-"));
        assert!(p.contains('-'));
    }

    #[test]
    fn exit_sweep_kills_by_root_and_pid() {
        let script = exit_sweep_script(
            Some(Path::new("F:/Projects/OxiCode")),
            Some(Path::new("C:/tmp/oxicode-sweep-1.ps1")),
        );
        assert!(script.contains("taskkill /F /T /PID"));
        assert!(script.contains("CommandLine.Contains('F:/Projects/OxiCode')"));
        assert!(script.contains("servers.txt"));
        assert!(
            script.contains("oxicode-sweep-1.ps1"),
            "the sweep removes itself"
        );
        assert!(
            !script.contains("StartTime"),
            "no age rule: a relaunched app's fresh server must survive"
        );
        let bare = exit_sweep_script(None, None);
        assert!(
            !bare.contains("CommandLine.Contains"),
            "no root, no root rule"
        );
    }

    #[test]
    fn free_port_is_usable() {
        let port = free_port();
        assert!(port > 0);
        let listener = std::net::TcpListener::bind(("127.0.0.1", port));
        assert!(listener.is_ok());
    }

    #[test]
    fn explicit_missing_path_falls_through() {
        // A nonexistent absolute path must not panic or be returned as-is.
        let found = find_kilo(Some("C:/definitely/not/here/kilo.exe"));
        assert!(found.is_none() || found.unwrap().path.exists());
    }
}
