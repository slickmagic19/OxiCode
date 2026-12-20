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
    let signed_in = out.status.success() && !text.to_lowercase().contains("not signed in");
    Some((signed_in, text.trim().to_string()))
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
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Kills the child processes this session spawned (Kilo's server and its shell)
/// so no `bun`/`kilo` process outlives the window.
pub fn cleanup_orphans(root: &Path) {
    let _ = root;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let me = std::process::id();
        let script = format!(
            "$me={me}; Get-CimInstance Win32_Process |              Where-Object {{ $_.ParentProcessId -eq $me }} |              ForEach-Object {{ taskkill /F /T /PID $_.ProcessId 2>$null }}"
        );
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = root;
    }
}

/// Best-effort sweep of Kilo/bun servers left behind by a previous run of this
/// workspace (whose parent process has already exited). Runs in the background
/// at startup so a crash or a force-close never leaks a server heap.
pub fn cleanup_stale_servers(root: &Path) {
    let root = root.to_string_lossy().to_string();
    std::thread::spawn(move || sweep_servers(&root));
}

/// Kills every `kilo` server started within the last `age_secs` seconds, which
/// catches servers Kilo detached from our process tree during this session.
pub fn cleanup_kilos_started_within(age_secs: u64) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let cutoff = age_secs.saturating_add(10);
        let script = format!(
            "$cut=(Get-Date).AddSeconds(-{cutoff});              Get-Process kilo -ErrorAction SilentlyContinue |              Where-Object {{ $_.StartTime -gt $cut }} |              ForEach-Object {{ taskkill /F /T /PID $_.Id 2>$null }}"
        );
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Blocking variant used at exit so no server survives the window closing.
pub fn cleanup_servers_now(root: &Path) {
    sweep_servers(&root.to_string_lossy());
}

fn sweep_servers(root: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = root.replace('\'', "''");
        let script = format!(
            "$root='{root}'; \
                 Get-CimInstance Win32_Process | Where-Object {{ \
                   $_.Name -in @('kilo.exe','bun.exe') -and $_.CommandLine -and \
                   $_.CommandLine.Contains($root) -and \
                   -not (Get-Process -Id $_.ParentProcessId -ErrorAction SilentlyContinue) \
                 }} | ForEach-Object {{ taskkill /F /T /PID $_.ProcessId 2>$null }}"
        );
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn registry_path() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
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

/// Kills servers recorded by previous runs (crash or force-close) and clears
/// the registry. Runs once at startup.
pub fn cleanup_recorded_servers() {
    let path = registry_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let pids: Vec<String> = text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if pids.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let list = pids.join(",");
            let script = format!(
                "foreach ($p in @({list})) {{ \
                   $proc = Get-Process -Id $p -ErrorAction SilentlyContinue; \
                   if ($proc -and $proc.ProcessName -eq 'kilo') {{ \
                     taskkill /F /T /PID $p 2>$null | Out-Null \
                   }} \
                 }}"
            );
            let _ = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &script,
                ])
                .creation_flags(0x0800_0000)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = std::fs::write(registry_path(), "");
    });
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

/// Spawn `kilo serve --port <free> --hostname 127.0.0.1` rooted at `cwd`.
pub fn start_server(
    bin: &KiloBinary,
    cwd: &Path,
    log: Sender<String>,
) -> Result<KiloServer, String> {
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
    fn platform_dir_is_well_formed() {
        let p = platform_dir();
        assert!(p.starts_with("windows-") || p.starts_with("linux-") || p.starts_with("darwin-"));
        assert!(p.contains('-'));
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
