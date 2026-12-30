use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent::client::KiloClient;
use crate::agent::events::SseParser;
use crate::agent::kilo::{find_kilo, start_server, AccountCheck, KiloServer};
use crate::agent::ollama::{normalize_base, route_for, ChatMessage, OllamaClient, Route};
use crate::agent::types::*;
use crate::config::ModelChoice;

#[derive(Debug)]
pub enum Cmd {
    Init {
        root: PathBuf,
        kilo_bin: Option<String>,
        /// The session this folder was last left on, so switching back reopens
        /// the same conversation.
        session: Option<String>,
    },
    Restart,
    NewSession,
    SelectSession(String),
    Send {
        text: String,
        model: Option<ModelChoice>,
        agent: Option<String>,
        variant: Option<String>,
        /// Images attached to the prompt, as `(filename, png bytes)`.
        images: Vec<(String, Vec<u8>)>,
    },
    Abort,
    DeleteSession(String),
    Refresh,
    Permission {
        session: String,
        permission: String,
        response: &'static str,
    },
    SignIn,
    CancelSignIn,
    SignOut,
    ForceSignOut,
    InstallKilo,
    /// Update the Ollama server base URL used by the local provider.
    ConfigureOllama {
        base_url: String,
    },
    /// Whether "Full auto approvals" is on, so permission cards that are
    /// answered automatically do not fire a notification.
    SetFullAuto(bool),
    Shutdown,
}

#[derive(Debug)]
pub enum Ev {
    Status(AgentStatus),
    Connected(bool),
    Sessions(Vec<SessionInfo>),
    /// A project's sessions are being fetched (folder switch or first load).
    SessionsLoading,
    Catalog {
        models: Vec<ModelRef>,
        agents: Vec<AgentInfo>,
    },
    Messages {
        session: String,
        messages: Vec<Message>,
        todos: Vec<Todo>,
        status: RunStatus,
    },
    SessionCreated(String),
    SessionGone(String),
    Permission(PendingPermission),
    PermissionCleared {
        session: String,
        permission: String,
    },
    Busy {
        session: String,
        status: RunStatus,
    },
    /// The run ended without producing any output, even after the automatic
    /// retry. `message` is ready to show in the transcript.
    RunFailed {
        session: String,
        message: String,
    },
    Log(String),
    Error(String),
    Notice(String),
    SignIn {
        url: Option<String>,
        code: Option<String>,
    },
    SignedIn,
    SignInFailed(String),
    SignInTimedOut(String),
    SignedOut,
    SignOutFailed(String),
    Profile(Option<crate::agent::types::Profile>),
    Installing(bool),
}

#[derive(Clone)]
pub struct WorkerHandle {
    tx: Sender<Cmd>,
}

impl WorkerHandle {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

pub fn spawn(ev_tx: Sender<Ev>, notices: Sender<crate::notify::Notice>) -> WorkerHandle {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("oxicode-agent".into())
        .spawn(move || {
            let worker = Worker::new(ev_tx, notices);
            worker.run(rx);
        })
        .expect("spawn agent worker");
    WorkerHandle { tx }
}

/// How long to wait before re-sending a prompt whose run finished empty.
const AUTO_RETRY_DELAY: Duration = Duration::from_millis(1200);
/// After seeing the kernel idle, let the final parts land before judging.
const IDLE_SETTLE: Duration = Duration::from_millis(250);
/// A status poll reporting idle this soon after a send is usually the kernel
/// not having picked the prompt up yet; wait longer for a sign the run started.
const IDLE_PICKUP_GRACE: Duration = Duration::from_secs(8);

const EMPTY_RUN_MESSAGE: &str = "The agent finished without producing any output after a retry. Check the selected model and provider sign-in in Settings, then use Retry.";

/// The exact prompt a send used, kept so an automatic retry can re-send it as
/// it was: same text, model, agent, variant and images.
#[derive(Clone, Debug)]
struct SendRequest {
    text: String,
    model: Option<ModelChoice>,
    agent: Option<String>,
    variant: Option<String>,
    images: Vec<(String, Vec<u8>)>,
}

/// Message ids that existed before a prompt was sent.
#[derive(Clone, Debug, Default)]
struct Baseline {
    ids: std::collections::HashSet<String>,
    len: usize,
}

impl Baseline {
    fn from_messages(messages: &[Message]) -> Self {
        Self {
            ids: messages
                .iter()
                .map(|m| m.info.id.trim().to_string())
                .filter(|id| !id.is_empty())
                .collect(),
            len: messages.len(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunPhase {
    Running,
    RetryScheduled,
    RetryRunning,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RunVerdict {
    /// The attempt produced output, so the run succeeded.
    Succeeded,
    /// The attempt finished empty; the stored prompt should be sent again.
    Retry,
    /// The retry finished empty too; carry the user-facing error.
    Failed(String),
    /// Nothing to decide.
    Pending,
}

/// What a session's new messages say about one prompt attempt.
#[derive(Debug, Default, PartialEq, Eq)]
struct RunOutcome {
    has_output: bool,
    errors: Vec<String>,
}

#[derive(Clone, Debug)]
struct TrackedRun {
    session: String,
    request: SendRequest,
    baseline: Baseline,
    /// 0 for the prompt as sent, 1 for the automatic retry.
    attempt: u32,
    phase: RunPhase,
    sent_at: Instant,
    saw_busy: bool,
    idle_since: Option<Instant>,
    retry_due: Option<Instant>,
}

impl TrackedRun {
    fn new(session: String, request: SendRequest, messages: &[Message], now: Instant) -> Self {
        Self {
            session,
            request,
            baseline: Baseline::from_messages(messages),
            attempt: 0,
            phase: RunPhase::Running,
            sent_at: now,
            saw_busy: false,
            idle_since: None,
            retry_due: None,
        }
    }

    fn observe_status(&mut self, status: RunStatus, now: Instant) {
        if status != RunStatus::Idle {
            self.saw_busy = true;
            self.idle_since = None;
        } else if self.idle_since.is_none() {
            self.idle_since = Some(now);
        }
    }

    fn has_output(&self, messages: &[Message]) -> bool {
        assess_run(&self.baseline, messages).has_output
    }

    /// Mark the scheduled automatic retry as sent.
    fn begin_retry(&mut self, now: Instant) {
        self.phase = RunPhase::RetryRunning;
        self.attempt = 1;
        self.sent_at = now;
        self.saw_busy = false;
        self.idle_since = None;
        self.retry_due = None;
    }

    fn idle_settled(&self, now: Instant) -> bool {
        let Some(since) = self.idle_since else {
            return false;
        };
        if now.duration_since(since) < IDLE_SETTLE {
            return false;
        }
        self.saw_busy || now.duration_since(self.sent_at) >= IDLE_PICKUP_GRACE
    }

    fn decide(&mut self, messages: &[Message], now: Instant) -> RunVerdict {
        if !matches!(self.phase, RunPhase::Running | RunPhase::RetryRunning) {
            return RunVerdict::Pending;
        }
        let outcome = assess_run(&self.baseline, messages);
        if outcome.has_output {
            self.phase = RunPhase::Done;
            self.idle_since = None;
            return RunVerdict::Succeeded;
        }
        self.idle_since = None;
        if self.attempt == 0 {
            self.phase = RunPhase::RetryScheduled;
            self.retry_due = Some(now + AUTO_RETRY_DELAY);
            RunVerdict::Retry
        } else {
            self.phase = RunPhase::Done;
            RunVerdict::Failed(empty_run_message(&outcome.errors))
        }
    }
}

fn new_messages<'a>(baseline: &Baseline, messages: &'a [Message]) -> Vec<&'a Message> {
    messages
        .iter()
        .enumerate()
        .filter(|(idx, m)| {
            let id = m.info.id.trim();
            if id.is_empty() {
                *idx >= baseline.len
            } else {
                !baseline.ids.contains(id)
            }
        })
        .map(|(_, m)| m)
        .collect()
}

/// Whether a part carries visible work: prose, a tool/step call, a file
/// change, a media item, or a surfaced error.
fn part_is_output(part: &Part) -> bool {
    if !part.text().trim().is_empty() {
        return true;
    }
    if part.kind.eq_ignore_ascii_case("file") || part.kind.eq_ignore_ascii_case("error") {
        return true;
    }
    if part
        .tool
        .as_deref()
        .map(str::trim)
        .is_some_and(|t| !t.is_empty())
    {
        return true;
    }
    if part.state.is_some() {
        return true;
    }
    part.files.as_ref().is_some_and(|files| !files.is_empty())
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

/// Inspect the assistant messages added since the prompt for output and for
/// any error Kilo reported in a message or part.
fn assess_run(baseline: &Baseline, messages: &[Message]) -> RunOutcome {
    let mut outcome = RunOutcome::default();
    for msg in new_messages(baseline, messages) {
        if !msg.is_assistant() {
            continue;
        }
        if let Some(err) = msg.error_text() {
            push_unique(&mut outcome.errors, err);
        }
        for part in &msg.parts {
            if let Some(err) = part.error_text() {
                push_unique(&mut outcome.errors, err);
            }
            if part_is_output(part) {
                outcome.has_output = true;
            }
        }
    }
    outcome
}

fn empty_run_message(errors: &[String]) -> String {
    let mut message = EMPTY_RUN_MESSAGE.to_string();
    if !errors.is_empty() {
        message.push_str("\n\nKilo reported: ");
        message.push_str(&errors.join("; "));
    }
    message
}

/// A chat conversation kept locally for the Ollama provider. Kilo sessions
/// live on the kernel; Ollama has no server-side session store.
#[derive(Clone, Debug)]
struct LocalSession {
    id: String,
    title: String,
    messages: Vec<Message>,
    created: u64,
    updated: u64,
}

struct OllamaReply {
    session: String,
    generation: u64,
    result: Result<String, String>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn local_message(id: String, role: &str, text: &str) -> Message {
    Message {
        info: MessageInfo {
            id,
            role: role.to_string(),
            ..Default::default()
        },
        parts: vec![Part {
            kind: "text".into(),
            text: Some(text.to_string()),
            ..Default::default()
        }],
    }
}

const OLLAMA_SYSTEM_PROMPT: &str = "You are OxiCode's coding assistant running on a local Ollama model. Answer concisely and show code when it helps. You cannot run tools or edit files; describe the change instead.";

struct Worker {
    ev: Sender<Ev>,
    notices: Sender<crate::notify::Notice>,
    run_busy: std::cell::Cell<bool>,
    track: Option<TrackedRun>,
    was_ready: std::cell::Cell<bool>,
    raw_tx: Sender<String>,
    raw_rx: Receiver<String>,
    server: Option<KiloServer>,
    client: Option<KiloClient>,
    root: Option<PathBuf>,
    kilo_bin: Option<String>,
    active: Option<String>,
    pump_stop: Arc<AtomicBool>,
    dirty: bool,
    sessions_dirty: bool,
    last_refresh: Instant,
    last_sessions: Instant,
    last_status: Instant,
    last_health: Instant,
    msg_id: u64,
    /// Session to reopen once the next session list lands.
    pending_session: Option<String>,
    /// The session list in hand belongs to a folder we only just opened, so an
    /// unknown active session must be dropped even when the list is empty.
    project_fresh: bool,
    busy: RunStatus,
    failed_health: u32,
    signin_bin: Option<PathBuf>,
    signin_until: Option<Instant>,
    /// Handle on the running `kilo account login --device` child so cancel or
    /// a fresh attempt stops the old process instead of letting it linger.
    signin_child: Option<Arc<std::sync::Mutex<Option<Child>>>>,
    /// Flipped when a sign-in attempt is cancelled or replaced, so a child
    /// spawned just before the cancel is still torn down.
    signin_cancelled: Option<Arc<AtomicBool>>,
    /// Result of a sign-in attempt once the child has exited (or timed out)
    /// and the account has been verified. Drained by `tick` on the worker
    /// thread so every event and kernel restart stays on one thread.
    signin_outcome: Option<Arc<std::sync::Mutex<Option<SignInFinish>>>>,
    install_until: Option<Instant>,
    last_install_check: Instant,
    /// Ollama provider state: base URL, local chats and the result channel.
    ollama_base: String,
    ollama_sessions: Vec<LocalSession>,
    ollama_active: bool,
    ollama_busy: bool,
    ollama_generation: u64,
    ollama_next: u64,
    ollama_tx: Sender<OllamaReply>,
    ollama_rx: Receiver<OllamaReply>,
    /// Mirrors the app's "Full auto approvals" setting; while on, permissions
    /// are answered automatically and must not notify.
    full_auto: bool,
    /// Permission cards that already sent an approval notice, so repeated
    /// updates for the same card do not stack notifications.
    notified_permissions: std::cell::RefCell<std::collections::HashSet<String>>,
}

impl Worker {
    fn new(ev: Sender<Ev>, notices: Sender<crate::notify::Notice>) -> Self {
        let (raw_tx, raw_rx) = channel();
        let (ollama_tx, ollama_rx) = channel();
        Self {
            ev,
            notices,
            run_busy: std::cell::Cell::new(false),
            track: None,
            was_ready: std::cell::Cell::new(false),
            raw_tx,
            raw_rx,
            server: None,
            client: None,
            root: None,
            kilo_bin: None,
            active: None,
            pump_stop: Arc::new(AtomicBool::new(false)),
            dirty: false,
            sessions_dirty: false,
            last_refresh: Instant::now(),
            last_sessions: Instant::now(),
            last_status: Instant::now(),
            last_health: Instant::now(),
            msg_id: 0,
            pending_session: None,
            project_fresh: false,
            busy: RunStatus::Idle,
            failed_health: 0,
            signin_bin: None,
            signin_until: None,
            signin_child: None,
            signin_cancelled: None,
            signin_outcome: None,
            install_until: None,
            last_install_check: Instant::now(),
            ollama_base: crate::agent::ollama::DEFAULT_BASE_URL.to_string(),
            ollama_sessions: Vec::new(),
            ollama_active: false,
            ollama_busy: false,
            ollama_generation: 0,
            ollama_next: 0,
            ollama_tx,
            ollama_rx,
            full_auto: false,
            notified_permissions: std::cell::RefCell::new(std::collections::HashSet::new()),
        }
    }

    /// Every event that a user should hear about is mirrored to the notifier
    /// thread at the moment it happens, so a background window still gets its
    /// toast and sound without waiting for a repaint.
    fn emit(&self, ev: Ev) {
        match &ev {
            Ev::Permission(card) => {
                if !self.full_auto
                    && self
                        .notified_permissions
                        .borrow_mut()
                        .insert(card.permission_id.clone())
                {
                    let what = if card.title.is_empty() {
                        "Kilo needs your approval".to_string()
                    } else {
                        format!("Kilo needs approval: {}", card.title)
                    };
                    let _ = self.notices.send(crate::notify::Notice::Approval(what));
                }
            }
            Ev::PermissionCleared { permission, .. } => {
                self.notified_permissions.borrow_mut().remove(permission);
            }
            Ev::Busy { status, .. } => {
                let was_busy = self.run_busy.get();
                self.run_busy.set(*status != RunStatus::Idle);
                if was_busy && *status == RunStatus::Idle {
                    let _ = self.notices.send(crate::notify::Notice::Finished);
                }
            }
            Ev::Error(text) => {
                crate::logging::error(format!("Agent error: {text}"));
                let _ = self
                    .notices
                    .send(crate::notify::Notice::Failure(text.clone()));
            }
            Ev::RunFailed { message, .. } => {
                crate::logging::error(format!("Agent run failed: {message}"));
                let _ = self
                    .notices
                    .send(crate::notify::Notice::Failure(message.clone()));
            }
            Ev::Status(status) => {
                let ready = matches!(status, AgentStatus::Ready { .. });
                if self.was_ready.get() && !ready {
                    let _ = self.notices.send(crate::notify::Notice::Attention(
                        "The Kilo Code kernel went offline".to_string(),
                    ));
                }
                self.was_ready.set(ready);
            }
            _ => {}
        }
        let _ = self.ev.send(ev);
    }

    fn log(&self, text: impl Into<String>) {
        let _ = self.ev.send(Ev::Log(text.into()));
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Cmd::Shutdown) => break,
                Ok(cmd) => self.handle(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            self.drain_events();
            self.tick();
        }
        self.stop_server();
    }

    fn stop_server(&mut self) {
        self.pump_stop.store(true, Ordering::Relaxed);
        self.client = None;
        if let Some(server) = self.server.take() {
            self.log(format!("stopping kilo serve (pid {})", server.pid()));
            drop(server);
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Init {
                root,
                kilo_bin,
                session,
            } => {
                let same_binary = self.kilo_bin == kilo_bin;
                let reuse = self.client.is_some() && same_binary;
                self.root = Some(root);
                self.kilo_bin = kilo_bin;
                self.pending_session = session;
                if reuse {
                    self.switch_project();
                } else {
                    self.boot();
                }
            }
            Cmd::Restart => {
                self.stop_server();
                if self.root.is_some() {
                    self.boot();
                }
            }
            Cmd::SignIn => self.sign_in(),
            Cmd::SignOut => self.sign_out(),
            Cmd::ForceSignOut => self.force_sign_out(),
            Cmd::CancelSignIn => self.cancel_sign_in(),
            Cmd::InstallKilo => self.install_kilo(),
            Cmd::ConfigureOllama { base_url } => {
                self.ollama_base = normalize_base(&base_url);
            }
            Cmd::SetFullAuto(on) => self.full_auto = on,
            Cmd::NewSession => self.new_session(),
            Cmd::SelectSession(id) => {
                if self.is_local_session(&id) {
                    self.track = None;
                    self.active = Some(id.clone());
                    self.emit_local_messages(&id);
                    return;
                }
                // Only the transcript changes; re-listing sessions here would
                // loop with the UI that selects them.
                if self.track.as_ref().is_some_and(|track| track.session != id) {
                    self.track = None;
                }
                self.active = Some(id);
                self.dirty = true;
            }
            Cmd::Send {
                text,
                model,
                agent,
                variant,
                images,
            } => self.send(text, model, agent, variant, images),
            Cmd::Abort => self.abort(),
            Cmd::DeleteSession(id) => self.delete_session(id),
            Cmd::Refresh => {
                self.dirty = true;
                self.sessions_dirty = true;
            }
            Cmd::Permission {
                session,
                permission,
                response,
            } => {
                if let Some(client) = &self.client {
                    match client.reply_permission(&session, &permission, response) {
                        Ok(()) => {
                            self.emit(Ev::PermissionCleared {
                                session,
                                permission,
                            });
                            self.dirty = true;
                        }
                        Err(e) => self.emit(Ev::Error(format!("Permission reply failed: {e}"))),
                    }
                }
            }
            Cmd::Shutdown => unreachable!(),
        }
    }

    fn cancel_sign_in(&mut self) {
        self.signin_bin = None;
        self.signin_until = None;
        self.signin_outcome = None;
        if let Some(cancelled) = self.signin_cancelled.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
        if let Some(slot) = self.signin_child.take() {
            let child = slot.lock().ok().and_then(|mut guard| guard.take());
            if let Some(mut child) = child {
                crate::agent::kilo::stop_child(&mut child);
            }
        }
    }

    fn sign_in(&mut self) {
        self.cancel_sign_in();
        let Some(bin) = find_kilo(self.kilo_bin.as_deref()) else {
            self.emit(Ev::SignInFailed(
                "Sign-in failed: Kilo Code CLI is not installed. Install it first, then try again."
                    .into(),
            ));
            return;
        };
        self.signin_bin = Some(bin.path.clone());
        self.signin_until = Some(Instant::now() + Duration::from_secs(300));
        self.emit(Ev::SignIn {
            url: None,
            code: None,
        });
        let slot: Arc<std::sync::Mutex<Option<Child>>> = Arc::new(std::sync::Mutex::new(None));
        let cancelled = Arc::new(AtomicBool::new(false));
        let outcome: Arc<std::sync::Mutex<Option<SignInFinish>>> =
            Arc::new(std::sync::Mutex::new(None));
        self.signin_child = Some(slot.clone());
        self.signin_cancelled = Some(cancelled.clone());
        self.signin_outcome = Some(outcome.clone());
        let ev = self.ev.clone();
        let path = bin.path.clone();
        let _ = std::thread::Builder::new()
            .name("kilo-signin".into())
            .spawn(move || {
                let mut cmd = Command::new(&path);
                cmd.args(crate::agent::kilo::LOGIN_ARGS)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                let mut child = match cmd.spawn() {
                    Ok(child) => child,
                    Err(e) => {
                        if let Ok(mut guard) = outcome.lock() {
                            *guard = Some(SignInFinish::Failed(format!(
                                "Sign-in failed: could not start Kilo sign-in: {e}"
                            )));
                        }
                        return;
                    }
                };
                let capture = Arc::new(std::sync::Mutex::new(SignInCapture::default()));
                let mut readers = Vec::new();
                if let Some(out) = child.stdout.take() {
                    let ev = ev.clone();
                    let capture = capture.clone();
                    if let Ok(handle) = std::thread::Builder::new()
                        .name("kilo-signin-out".into())
                        .spawn(move || read_signin_out(out, ev, capture))
                    {
                        readers.push(handle);
                    }
                }
                if let Some(err) = child.stderr.take() {
                    let capture = capture.clone();
                    if let Ok(handle) = std::thread::Builder::new()
                        .name("kilo-signin-err".into())
                        .spawn(move || read_signin_err(err, capture))
                    {
                        readers.push(handle);
                    }
                }
                if cancelled.load(Ordering::Relaxed) {
                    crate::agent::kilo::stop_child(&mut child);
                    return;
                }
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some(child);
                }
                let mut status = None;
                loop {
                    if cancelled.load(Ordering::Relaxed) {
                        let taken = slot.lock().ok().and_then(|mut guard| guard.take());
                        if let Some(mut child) = taken {
                            crate::agent::kilo::stop_child(&mut child);
                        }
                        break;
                    }
                    let mut guard = match slot.lock() {
                        Ok(guard) => guard,
                        Err(_) => break,
                    };
                    let Some(child) = guard.as_mut() else {
                        // Cancelled or replaced from the worker thread.
                        break;
                    };
                    match child.try_wait() {
                        Ok(Some(done)) => {
                            status = Some(done);
                            *guard = None;
                            break;
                        }
                        Ok(None) => {
                            drop(guard);
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        Err(_) => {
                            *guard = None;
                            break;
                        }
                    }
                }
                let Some(done) = status else {
                    return;
                };
                // The pipes close as the child exits; wait for both readers so
                // a success or error line printed just before exit is in hand.
                for handle in readers {
                    let _ = handle.join();
                }
                let (challenge_seen, signed_in_line, reason) = capture
                    .lock()
                    .map(|cap| {
                        (
                            cap.url.is_some() || cap.code.is_some(),
                            cap.success,
                            cap.error.clone(),
                        )
                    })
                    .unwrap_or((false, false, None));
                // The CLI's own output is only a hint: the account store is the
                // source of truth. The login child has just released its lock,
                // so ask `kilo account status` (retrying while the lock clears)
                // before deciding success or failure.
                let account = crate::agent::kilo::verify_account_status(&path, 3);
                let result = signin_finish(
                    account,
                    done.success(),
                    challenge_seen,
                    signed_in_line,
                    reason,
                    done.code(),
                );
                if let Ok(mut guard) = outcome.lock() {
                    *guard = Some(result);
                }
            });
    }

    fn install_kilo(&mut self) {
        if find_kilo(self.kilo_bin.as_deref()).is_some() {
            self.emit(Ev::Installing(false));
            self.emit(Ev::Notice("Kilo Code is already installed.".into()));
            return;
        }
        self.install_until = Some(Instant::now() + Duration::from_secs(600));
        self.last_install_check = Instant::now();
        self.emit(Ev::Installing(true));
        let ev = self.ev.clone();
        let _ = std::thread::Builder::new()
            .name("kilo-install".into())
            .spawn(move || {
                let mut cmd = if cfg!(windows) {
                    let mut c = Command::new("cmd");
                    c.args(["/C", "npm", "install", "-g", "@kilocode/cli"]);
                    c
                } else {
                    let mut c = Command::new("npm");
                    c.args(["install", "-g", "@kilocode/cli"]);
                    c
                };
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000);
                }
                match cmd.spawn() {
                    Ok(mut child) => {
                        if let Some(out) = child.stdout.take() {
                            for line in BufReader::new(out).lines().map_while(Result::ok) {
                                let _ = ev.send(Ev::Log(format!("npm: {line}")));
                            }
                        }
                        match child.wait() {
                            Ok(status) if status.success() => {
                                let _ = ev.send(Ev::Notice(
                                    "Kilo Code installed. Sign in to continue.".into(),
                                ));
                            }
                            Ok(status) => {
                                let _ = ev.send(Ev::SignInFailed(format!(
                                    "npm install failed ({status}). Run `npm install -g @kilocode/cli` in a terminal."
                                )));
                            }
                            Err(e) => {
                                let _ = ev.send(Ev::SignInFailed(format!(
                                    "npm install failed: {e}"
                                )));
                            }
                        }
                    }
                    Err(e) => {
                        let _ = ev.send(Ev::SignInFailed(format!(
                            "Could not run npm: {e}. Install Node.js or locate the Kilo binary in Settings."
                        )));
                    }
                }
            });
    }

    fn boot(&mut self) {
        self.track = None;
        self.project_fresh = true;
        self.emit(Ev::Status(AgentStatus::Starting));
        let Some(root) = self.root.clone() else {
            self.emit(Ev::Status(AgentStatus::Offline("No folder open".into())));
            return;
        };
        self.pump_stop.store(true, Ordering::Relaxed);
        self.server = None;
        self.client = None;
        crate::agent::endpoint::set_kilo_base(None);

        let directory = Some(root.display().to_string());
        if let Ok(url) = std::env::var("OXICODE_KILO_URL") {
            if !url.trim().is_empty() {
                let client = KiloClient::new(url.clone(), crate::agent::client::auth_from_env())
                    .with_directory(directory.clone());
                match client.health() {
                    Ok(version) => {
                        self.log(format!("attached to {url}"));
                        crate::agent::endpoint::set_kilo_base(Some(url.clone()));
                        self.client = Some(client);
                        self.emit(Ev::Status(AgentStatus::Ready {
                            version,
                            cli: "attached".into(),
                        }));
                        self.after_connect();
                        return;
                    }
                    Err(e) => {
                        self.emit(Ev::Status(AgentStatus::Offline(format!(
                            "Could not reach {url}: {e}"
                        ))));
                        return;
                    }
                }
            }
        }

        let Some(bin) = find_kilo(self.kilo_bin.as_deref()) else {
            self.emit(Ev::Status(AgentStatus::Offline(
                "Kilo Code CLI not found. Install it with `npm install -g @kilocode/cli`, then press Retry.".into(),
            )));
            return;
        };
        self.log(format!("using kilo at {}", bin.path.display()));
        let log_channel = self.make_log_channel();
        match start_server(&bin, &root, log_channel) {
            Ok(mut server) => {
                server.cli_version = String::new();
                let client =
                    KiloClient::new(server.base.clone(), crate::agent::client::auth_from_env())
                        .with_directory(directory.clone());
                self.log(format!(
                    "kilo serve ready on port {} (version {})",
                    server.port, server.version
                ));
                self.emit(Ev::Status(AgentStatus::Ready {
                    version: server.version.clone(),
                    cli: bin.path.display().to_string(),
                }));
                crate::agent::endpoint::set_kilo_base(Some(server.base.clone()));
                self.server = Some(server);
                self.client = Some(client);
                self.after_connect();
            }
            Err(e) => {
                self.emit(Ev::Status(AgentStatus::Offline(format!(
                    "Could not start Kilo: {e}"
                ))));
            }
        }
    }

    /// Point the running kernel at another folder. One `kilo serve` process
    /// serves every project, so a folder switch costs a session fetch, not a
    /// process restart.
    fn switch_project(&mut self) {
        self.track = None;
        self.pump_stop.store(true, Ordering::Relaxed);
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(root) = self.root.clone() else {
            return;
        };
        let client = client.with_directory(Some(root.display().to_string()));
        self.client = Some(client.clone());
        self.busy = RunStatus::Idle;
        self.project_fresh = true;
        self.active = self.pending_session.take();
        self.log(format!("switched to {}", root.display()));
        self.emit(Ev::SessionsLoading);
        self.pump_stop = Arc::new(AtomicBool::new(false));
        start_pump(
            client,
            self.raw_tx.clone(),
            self.ev.clone(),
            self.pump_stop.clone(),
        );
        self.refresh_sessions();
        if self.active.is_some() {
            self.dirty = true;
        }
    }

    fn make_log_channel(&self) -> Sender<String> {
        let (tx, rx) = channel::<String>();
        let ev = self.ev.clone();
        let _ = std::thread::Builder::new()
            .name("kilo-log-relay".into())
            .spawn(move || {
                for line in rx {
                    let _ = ev.send(Ev::Log(line));
                }
            });
        tx
    }

    fn after_connect(&mut self) {
        self.track = None;
        self.pump_stop = Arc::new(AtomicBool::new(false));
        self.active = self.pending_session.take();
        if let Some(client) = self.client.clone() {
            start_pump(
                client,
                self.raw_tx.clone(),
                self.ev.clone(),
                self.pump_stop.clone(),
            );
        }
        self.fetch_catalog();
        self.fetch_profile();
        self.emit(Ev::SessionsLoading);
        self.refresh_sessions();
        self.dirty = true;
    }

    fn fetch_profile(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let profile = match client.profile() {
            Ok(Some(profile)) => Some(profile),
            _ => client.username().map(|name| crate::agent::types::Profile {
                name,
                email: String::new(),
            }),
        };
        self.emit(Ev::Profile(profile));
    }

    fn sign_out(&mut self) {
        self.cancel_sign_in();
        let Some(client) = self.client.clone() else {
            self.emit(Ev::SignOutFailed(
                "Kilo is not connected yet, so the account could not be signed out. Restart Kilo and try again."
                    .into(),
            ));
            return;
        };
        match client.sign_out() {
            Ok(()) => self.finish_sign_out(),
            Err(e) => self.emit(Ev::SignOutFailed(e)),
        }
    }

    /// Fallback sign-out with `kilo account logout`, for servers whose HTTP
    /// sign-out endpoint refuses or is missing.
    fn force_sign_out(&mut self) {
        self.cancel_sign_in();
        let Some(bin) = find_kilo(self.kilo_bin.as_deref()) else {
            self.emit(Ev::SignOutFailed(
                "Kilo Code CLI was not found, so `kilo account logout` could not run. Locate the Kilo binary in Settings and try again."
                    .into(),
            ));
            return;
        };
        match crate::agent::kilo::account_logout(&bin.path) {
            Ok(text) => {
                if !text.is_empty() {
                    self.log(format!("kilo account logout: {text}"));
                }
                self.finish_sign_out();
            }
            Err(e) => self.emit(Ev::SignOutFailed(format!("Force sign-out failed: {e}"))),
        }
    }

    fn finish_sign_out(&mut self) {
        self.emit(Ev::Profile(None));
        self.emit(Ev::SignedOut);
        if self.root.is_some() {
            self.stop_server();
            self.boot();
        }
    }

    fn fetch_catalog(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let models = client.models().unwrap_or_default();
        let agents = client.agents().unwrap_or_default();
        self.emit(Ev::Catalog { models, agents });
    }

    fn refresh_sessions(&mut self) {
        if self.ollama_active {
            self.emit_local_sessions();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        match client.sessions() {
            Ok(sessions) => {
                if let Some(active) = &self.active {
                    if !sessions.iter().any(|s| &s.id == active)
                        && (self.project_fresh || !sessions.is_empty())
                    {
                        // The session is gone, or it belongs to another folder.
                        self.active = None;
                        self.track = None;
                    }
                }
                self.project_fresh = false;
                self.emit(Ev::Sessions(sessions));
                self.sessions_dirty = false;
                self.last_sessions = Instant::now();
            }
            Err(e) => self.log(format!("session list failed: {e}")),
        }
    }

    fn refresh_sessions_soon(&mut self) {
        self.sessions_dirty = true;
        self.last_sessions = Instant::now() - Duration::from_secs(10);
    }

    fn refresh_active(&mut self) {
        let Some(sid) = self.active.clone() else {
            return;
        };
        if self.is_local_session(&sid) {
            self.emit_local_messages(&sid);
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let statuses = client.statuses().unwrap_or_default();
        let raw_status = statuses.get(&sid).copied().unwrap_or(RunStatus::Idle);
        let status = if let Some(track) = self.track.as_mut() {
            if track.session == sid {
                track.observe_status(raw_status, Instant::now());
                match track.phase {
                    RunPhase::RetryScheduled => RunStatus::Retry,
                    // An idle poll while the run is still being judged must
                    // not read as "finished" in the UI.
                    RunPhase::Running | RunPhase::RetryRunning if raw_status == RunStatus::Idle => {
                        RunStatus::Busy
                    }
                    _ => raw_status,
                }
            } else {
                raw_status
            }
        } else {
            raw_status
        };
        match client.messages(&sid) {
            Ok(messages) => {
                let todos = client.todos(&sid).unwrap_or_default();
                self.busy = status;
                self.emit(Ev::Messages {
                    session: sid,
                    messages,
                    todos,
                    status,
                });
            }
            Err(e) => {
                if e.contains("404") {
                    self.emit(Ev::SessionGone(sid));
                    self.active = None;
                    self.track = None;
                } else {
                    self.log(format!("message refresh failed: {e}"));
                }
            }
        }
    }

    fn new_session(&mut self) {
        if self.ollama_active {
            self.track = None;
            let id = self.new_local_session("New chat");
            self.active = Some(id.clone());
            self.emit(Ev::SessionCreated(id));
            self.emit_local_sessions();
            return;
        }
        let Some(client) = self.client.clone() else {
            self.emit(Ev::Error("Kilo is not connected yet".into()));
            return;
        };
        match client.create_session(None) {
            Ok(session) => {
                self.track = None;
                self.active = Some(session.id.clone());
                self.emit(Ev::SessionCreated(session.id));
                self.refresh_sessions_soon();
                self.dirty = true;
            }
            Err(e) => self.emit(Ev::Error(format!("Could not create a session: {e}"))),
        }
    }

    fn is_local_session(&self, id: &str) -> bool {
        self.ollama_sessions.iter().any(|s| s.id == id)
    }

    fn new_local_session(&mut self, title: &str) -> String {
        self.ollama_next += 1;
        let id = format!("ollama-{}", self.ollama_next);
        let now = now_ms();
        self.ollama_sessions.push(LocalSession {
            id: id.clone(),
            title: title.chars().take(48).collect(),
            messages: Vec::new(),
            created: now,
            updated: now,
        });
        id
    }

    fn local_infos(&self) -> Vec<SessionInfo> {
        let mut sessions: Vec<SessionInfo> = self
            .ollama_sessions
            .iter()
            .map(|s| SessionInfo {
                id: s.id.clone(),
                title: s.title.clone(),
                time: SessionTime {
                    created: s.created,
                    updated: s.updated,
                },
                tokens: None,
                parent_id: None,
            })
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.time.updated));
        sessions
    }

    fn emit_local_sessions(&mut self) {
        self.emit(Ev::Sessions(self.local_infos()));
        self.sessions_dirty = false;
        self.last_sessions = Instant::now();
    }

    fn emit_local_messages(&mut self, sid: &str) {
        let Some(session) = self.ollama_sessions.iter().find(|s| s.id == sid) else {
            return;
        };
        let messages = session.messages.clone();
        let status = if self.ollama_busy {
            RunStatus::Busy
        } else {
            RunStatus::Idle
        };
        self.emit(Ev::Messages {
            session: sid.to_string(),
            messages,
            todos: Vec::new(),
            status,
        });
    }

    fn local_chat_messages(&self, sid: &str) -> Vec<ChatMessage> {
        let mut out = vec![ChatMessage {
            role: "system".into(),
            content: OLLAMA_SYSTEM_PROMPT.into(),
        }];
        if let Some(session) = self.ollama_sessions.iter().find(|s| s.id == sid) {
            for msg in &session.messages {
                let role = if msg.is_user() {
                    "user"
                } else if msg.is_assistant() {
                    "assistant"
                } else {
                    continue;
                };
                out.push(ChatMessage {
                    role: role.into(),
                    content: msg.plain_text(),
                });
            }
        }
        out
    }

    /// Send a prompt to the local Ollama server, outside the Kilo session
    /// machinery. The conversation is stored locally so the UI sees the exact
    /// same `Messages` / `Busy` / `RunFailed` events Kilo produces.
    fn send_ollama(&mut self, text: String, model: ModelChoice) {
        let model_id = model.model_id.trim().to_string();
        if model_id.is_empty() {
            self.emit(Ev::Error(
                "Pick an Ollama model in Settings → Models before sending.".into(),
            ));
            return;
        }
        self.ollama_active = true;
        let sid = match self
            .active
            .clone()
            .filter(|id| self.is_local_session(id))
        {
            Some(id) => id,
            None => {
                let title: String = text.lines().next().unwrap_or("").chars().take(48).collect();
                let title = if title.trim().is_empty() {
                    "Ollama chat"
                } else {
                    title.trim()
                };
                let id = self.new_local_session(title);
                self.active = Some(id.clone());
                self.emit(Ev::SessionCreated(id.clone()));
                self.emit_local_sessions();
                id
            }
        };
        let now = now_ms();
        if let Some(session) = self.ollama_sessions.iter_mut().find(|s| s.id == sid) {
            session
                .messages
                .push(local_message(format!("msg_{now}_u"), "user", &text));
            session.updated = now;
        }
        let chat = self.local_chat_messages(&sid);
        self.ollama_busy = true;
        self.ollama_generation += 1;
        let generation = self.ollama_generation;
        self.run_busy.set(true);
        self.emit(Ev::Busy {
            session: sid.clone(),
            status: RunStatus::Busy,
        });
        self.emit_local_messages(&sid);
        let base = self.ollama_base.clone();
        let tx = self.ollama_tx.clone();
        let thread_sid = sid.clone();
        let _ = std::thread::Builder::new()
            .name("oxicode-ollama".into())
            .spawn(move || {
                let result = OllamaClient::new(base).chat(&model_id, &chat);
                let _ = tx.send(OllamaReply {
                    session: thread_sid,
                    generation,
                    result,
                });
            });
    }

    fn poll_ollama(&mut self) {
        while let Ok(reply) = self.ollama_rx.try_recv() {
            if reply.generation != self.ollama_generation {
                continue;
            }
            self.ollama_busy = false;
            match reply.result {
                Ok(text) => {
                    let now = now_ms();
                    if let Some(session) =
                        self.ollama_sessions.iter_mut().find(|s| s.id == reply.session)
                    {
                        session
                            .messages
                            .push(local_message(format!("msg_{now}_a"), "assistant", &text));
                        session.updated = now;
                    }
                    self.emit_local_messages(&reply.session);
                    self.emit(Ev::Busy {
                        session: reply.session.clone(),
                        status: RunStatus::Idle,
                    });
                    self.emit_local_sessions();
                }
                Err(message) => {
                    self.run_busy.set(false);
                    self.emit(Ev::RunFailed {
                        session: reply.session.clone(),
                        message,
                    });
                    self.emit(Ev::Busy {
                        session: reply.session,
                        status: RunStatus::Idle,
                    });
                }
            }
        }
    }

    fn ensure_session(&mut self, title: &str) -> Option<String> {
        if let Some(id) = &self.active {
            return Some(id.clone());
        }
        let client = self.client.clone()?;
        let title: String = title.chars().take(48).collect();
        match client.create_session(if title.trim().is_empty() {
            None
        } else {
            Some(title.trim())
        }) {
            Ok(session) => {
                self.active = Some(session.id.clone());
                self.emit(Ev::SessionCreated(session.id.clone()));
                self.refresh_sessions_soon();
                Some(session.id)
            }
            Err(e) => {
                self.emit(Ev::Error(format!("Could not create a session: {e}")));
                None
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send(
        &mut self,
        text: String,
        model: Option<ModelChoice>,
        agent: Option<String>,
        variant: Option<String>,
        images: Vec<(String, Vec<u8>)>,
    ) {
        if route_for(model.as_ref()) == Route::Ollama {
            if let Some(model) = model {
                self.send_ollama(text, model);
                return;
            }
        }
        // Switching back to Kilo: drop the local Ollama session as the active
        // one so a Kilo session is created for this prompt.
        if self
            .active
            .as_deref()
            .is_some_and(|id| self.is_local_session(id))
        {
            self.active = None;
        }
        self.ollama_active = false;
        if self.client.is_none() {
            self.emit(Ev::Error("Kilo is not connected yet".into()));
            return;
        }
        let title: String = text.lines().next().unwrap_or("").chars().take(48).collect();
        let Some(sid) = self.ensure_session(&title) else {
            return;
        };
        let request = SendRequest {
            text,
            model,
            agent,
            variant,
            images,
        };
        let baseline = self
            .client
            .as_ref()
            .and_then(|client| client.messages(&sid).ok())
            .unwrap_or_default();
        self.track = None;
        self.busy = RunStatus::Busy;
        self.emit(Ev::Busy {
            session: sid.clone(),
            status: RunStatus::Busy,
        });
        let client = self.client.clone().unwrap();
        match self.post_prompt(&client, &sid, &request) {
            Ok(()) => {
                self.track = Some(TrackedRun::new(sid, request, &baseline, Instant::now()));
                self.dirty = true;
                self.last_refresh = Instant::now() - Duration::from_secs(5);
                self.refresh_sessions_soon();
            }
            Err(last_err) => {
                self.busy = RunStatus::Idle;
                self.emit(Ev::Busy {
                    session: sid,
                    status: RunStatus::Idle,
                });
                self.emit(Ev::Error(format!("Sending the prompt failed: {last_err}")));
            }
        }
    }

    /// POST the prompt, with the short retry cadence used for a flaky kernel.
    fn post_prompt(
        &mut self,
        client: &KiloClient,
        sid: &str,
        request: &SendRequest,
    ) -> Result<(), String> {
        let payload = self.prompt_payload(request);
        let mut last_err = String::new();
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(800));
            }
            match client.prompt_async(sid, &payload) {
                Ok(()) => return Ok(()),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    fn prompt_payload(&mut self, request: &SendRequest) -> Value {
        self.msg_id += 1;
        let message_id = format!(
            "msg_{}_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            self.msg_id
        );
        let mut parts = vec![json!({ "type": "text", "text": request.text })];
        for (name, png) in &request.images {
            parts.push(json!({
                "type": "file",
                "mime": "image/png",
                "filename": name,
                "url": format!("data:image/png;base64,{}", base64(png)),
            }));
        }
        let mut payload = json!({
            "messageID": message_id,
            "parts": parts
        });
        if let Some(model) = &request.model {
            if !model.provider_id.is_empty() && !model.model_id.is_empty() {
                payload["model"] = json!({
                    "providerID": model.provider_id,
                    "modelID": model.model_id
                });
            }
        }
        if let Some(agent) = &request.agent {
            if !agent.is_empty() {
                payload["agent"] = Value::String(agent.clone());
            }
        }
        if let Some(variant) = &request.variant {
            if !variant.is_empty() {
                payload["variant"] = Value::String(variant.clone());
            }
        }
        payload
    }

    fn abort(&mut self) {
        if self
            .active
            .as_deref()
            .is_some_and(|id| self.is_local_session(id))
            || (self.ollama_busy && self.client.is_none())
        {
            self.ollama_generation += 1;
            self.ollama_busy = false;
            if let Some(sid) = self.active.clone().filter(|id| self.is_local_session(id)) {
                self.emit(Ev::Busy {
                    session: sid,
                    status: RunStatus::Idle,
                });
            }
            return;
        }
        let (Some(client), Some(sid)) = (self.client.clone(), self.active.clone()) else {
            return;
        };
        self.track = None;
        if let Err(e) = client.abort(&sid) {
            self.emit(Ev::Error(format!("Stop failed: {e}")));
        }
        self.busy = RunStatus::Idle;
        self.emit(Ev::Busy {
            session: sid,
            status: RunStatus::Idle,
        });
        self.dirty = true;
    }

    fn delete_session(&mut self, id: String) {
        if self.is_local_session(&id) {
            self.ollama_sessions.retain(|s| s.id != id);
            if self.active.as_deref() == Some(id.as_str()) {
                self.active = None;
                self.ollama_generation += 1;
                self.ollama_busy = false;
                self.emit(Ev::SessionGone(id));
            }
            self.emit_local_sessions();
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        if let Err(e) = client.delete_session(&id) {
            self.emit(Ev::Error(format!("Delete failed: {e}")));
            return;
        }
        if self.active.as_deref() == Some(id.as_str()) {
            self.active = None;
            self.track = None;
            self.emit(Ev::SessionGone(id));
        }
        self.refresh_sessions_soon();
    }

    fn drain_events(&mut self) {
        while let Ok(raw) = self.raw_rx.try_recv() {
            let Some(ev) = parse_event(&raw) else {
                continue;
            };
            if let Some(root) = &self.root {
                if !ev.directory.is_empty() {
                    let a = normalize_path(&ev.directory);
                    let b = normalize_path(&root.to_string_lossy());
                    if a != b {
                        continue;
                    }
                }
            }
            match ev.kind.as_str() {
                "permission.asked" | "permission.updated" => {
                    if let Some(card) = permission_from_props(&ev.props) {
                        if self.active.is_none() {
                            self.active = Some(card.session_id.clone());
                        }
                        self.emit(Ev::Permission(card));
                    }
                    self.dirty = true;
                }
                "permission.replied" => {
                    let sid = ev
                        .props
                        .get("sessionID")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let pid = ev
                        .props
                        .get("permissionID")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if !sid.is_empty() && !pid.is_empty() {
                        self.emit(Ev::PermissionCleared {
                            session: sid.to_string(),
                            permission: pid.to_string(),
                        });
                    }
                    self.dirty = true;
                }
                "session.idle" => {
                    let sid = ev
                        .props
                        .get("sessionID")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if self.active.as_deref() == Some(sid) || sid.is_empty() {
                        let tracked = self
                            .track
                            .as_ref()
                            .is_some_and(|track| sid.is_empty() || track.session == sid);
                        if tracked {
                            // The tracker decides whether an empty finish is
                            // a success, needs a retry, or is a failure.
                            if let Some(track) = self.track.as_mut() {
                                track.saw_busy = true;
                                track.observe_status(RunStatus::Idle, Instant::now());
                            }
                        } else {
                            self.busy = RunStatus::Idle;
                            self.emit(Ev::Busy {
                                session: sid.to_string(),
                                status: RunStatus::Idle,
                            });
                        }
                    }
                    self.dirty = true;
                    self.refresh_sessions_soon();
                }
                "session.created" | "session.deleted" | "session.updated" => {
                    self.refresh_sessions_soon();
                }
                k if k.starts_with("message") || k.starts_with("part") || k.starts_with("todo") => {
                    self.dirty = true;
                }
                _ => {
                    self.dirty = true;
                }
            }
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        self.poll_ollama();
        if let Some(outcome) = self.signin_outcome.clone() {
            let result = outcome.lock().ok().and_then(|mut guard| guard.take());
            if let Some(result) = result {
                self.cancel_sign_in();
                match result {
                    SignInFinish::SignedIn => {
                        self.emit(Ev::SignedIn);
                        if self.root.is_some() {
                            self.stop_server();
                            self.boot();
                        }
                    }
                    SignInFinish::Failed(message) => self.emit(Ev::SignInFailed(message)),
                    SignInFinish::TimedOut(message) => self.emit(Ev::SignInTimedOut(message)),
                }
            } else if self.signin_until.is_some_and(|until| now > until) {
                self.signin_until = None;
                let bin = self.signin_bin.take();
                // Stop the login child but keep the outcome slot: the browser
                // approval may have landed just as the timeout hit, so verify
                // the account before reporting a timeout.
                if let Some(cancelled) = self.signin_cancelled.take() {
                    cancelled.store(true, Ordering::Relaxed);
                }
                if let Some(slot) = self.signin_child.take() {
                    if let Some(mut child) = slot.lock().ok().and_then(|mut guard| guard.take()) {
                        crate::agent::kilo::stop_child(&mut child);
                    }
                }
                match (bin, self.signin_outcome.clone()) {
                    (Some(bin), Some(outcome)) => {
                        let _ = std::thread::Builder::new()
                            .name("kilo-signin-check".into())
                            .spawn(move || {
                                let result = match crate::agent::kilo::verify_account_status(&bin, 3)
                                {
                                    AccountCheck::SignedIn => SignInFinish::SignedIn,
                                    _ => SignInFinish::TimedOut(SIGNIN_TIMEOUT.into()),
                                };
                                if let Ok(mut guard) = outcome.lock() {
                                    *guard = Some(result);
                                }
                            });
                    }
                    _ => {
                        self.cancel_sign_in();
                        self.emit(Ev::SignInTimedOut(SIGNIN_TIMEOUT.into()));
                    }
                }
            }
        }
        if self.install_until.is_some()
            && now.duration_since(self.last_install_check) > Duration::from_secs(3)
        {
            self.last_install_check = now;
            if find_kilo(self.kilo_bin.as_deref()).is_some() {
                self.install_until = None;
                self.emit(Ev::Installing(false));
                self.emit(Ev::Notice(
                    "Kilo Code is installed. Sign in to finish setup.".into(),
                ));
                if self.root.is_some() {
                    self.boot();
                }
            } else if self.install_until.map(|until| now > until).unwrap_or(false) {
                self.install_until = None;
                self.emit(Ev::Installing(false));
                self.emit(Ev::SignInFailed(
                    "Kilo Code installation did not finish. Try `npm install -g @kilocode/cli` in a terminal."
                        .into(),
                ));
            }
        }
        if self.client.is_none() {
            return;
        }
        if self
            .track
            .as_ref()
            .is_some_and(|track| self.active.as_deref() != Some(track.session.as_str()))
        {
            self.track = None;
        }
        if self.dirty && now.duration_since(self.last_refresh) > Duration::from_millis(120) {
            self.refresh_active();
            self.dirty = false;
            self.last_refresh = now;
        }
        self.tick_tracked_completion(now);
        self.poll_retry(now);
        if self.busy == RunStatus::Busy
            && now.duration_since(self.last_status) > Duration::from_millis(1400)
        {
            self.last_status = now;
            if let Some(client) = self.client.clone() {
                if let (Some(sid), Ok(map)) = (self.active.clone(), client.statuses()) {
                    let status = map.get(&sid).copied().unwrap_or(RunStatus::Idle);
                    let tracked = self
                        .track
                        .as_ref()
                        .is_some_and(|track| track.session == sid);
                    if tracked {
                        if let Some(track) = self.track.as_mut() {
                            track.observe_status(status, now);
                        }
                        if status != RunStatus::Idle && status != self.busy {
                            self.busy = status;
                            self.emit(Ev::Busy {
                                session: sid.clone(),
                                status,
                            });
                        }
                    } else if status != self.busy {
                        self.busy = status;
                        self.emit(Ev::Busy {
                            session: sid.clone(),
                            status,
                        });
                    }
                    if status == RunStatus::Idle {
                        self.dirty = true;
                        self.refresh_sessions_soon();
                    }
                }
            }
        }
        if self.sessions_dirty
            && now.duration_since(self.last_sessions) > Duration::from_millis(500)
        {
            self.refresh_sessions();
        }
        // Watchdog: if the server process died, surface it once.
        if let Some(server) = self.server.as_mut() {
            if !server.is_alive() {
                self.server = None;
                self.client = None;
                self.pump_stop.store(true, Ordering::Relaxed);
                self.emit(Ev::Status(AgentStatus::Offline(
                    "kilo serve stopped unexpectedly".into(),
                )));
                return;
            }
            if now.duration_since(self.last_health) > Duration::from_secs(20) {
                self.last_health = now;
                let client = self.client.clone().unwrap();
                match client.health() {
                    Ok(_) => self.failed_health = 0,
                    Err(e) => {
                        self.failed_health += 1;
                        if self.failed_health >= 3 {
                            self.failed_health = 0;
                            self.log(format!("health check failing: {e}"));
                        }
                    }
                }
            }
        }
    }

    /// Once the kernel has been idle long enough to trust it, judge the
    /// tracked run: output means success, an empty finish means retry or fail.
    fn tick_tracked_completion(&mut self, now: Instant) {
        let Some(track) = self.track.as_ref() else {
            return;
        };
        if !track.idle_settled(now) {
            return;
        }
        let sid = track.session.clone();
        self.evaluate_tracked(&sid, now);
    }

    fn evaluate_tracked(&mut self, sid: &str, now: Instant) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(track) = self.track.as_ref() else {
            return;
        };
        if track.session != sid
            || !matches!(track.phase, RunPhase::Running | RunPhase::RetryRunning)
        {
            return;
        }
        let Ok(messages) = client.messages(sid) else {
            return;
        };
        let Some(track) = self.track.as_mut() else {
            return;
        };
        let verdict = track.decide(&messages, now);
        match verdict {
            RunVerdict::Succeeded => {
                self.track = None;
                self.busy = RunStatus::Idle;
                self.emit(Ev::Busy {
                    session: sid.to_string(),
                    status: RunStatus::Idle,
                });
            }
            RunVerdict::Retry => {
                self.busy = RunStatus::Retry;
                self.emit(Ev::Busy {
                    session: sid.to_string(),
                    status: RunStatus::Retry,
                });
            }
            RunVerdict::Failed(message) => {
                self.track = None;
                self.busy = RunStatus::Idle;
                // The run failed; do not let the finishing notice fire.
                self.run_busy.set(false);
                self.emit(Ev::RunFailed {
                    session: sid.to_string(),
                    message,
                });
                self.emit(Ev::Busy {
                    session: sid.to_string(),
                    status: RunStatus::Idle,
                });
            }
            RunVerdict::Pending => {}
        }
    }

    /// Re-send the stored prompt once its retry delay has passed, unless the
    /// user left the session, the retry was cancelled, or output landed late.
    fn poll_retry(&mut self, now: Instant) {
        let Some(track) = self.track.as_ref() else {
            return;
        };
        if track.phase != RunPhase::RetryScheduled {
            return;
        }
        if !track.retry_due.is_some_and(|due| now >= due) {
            return;
        }
        let sid = track.session.clone();
        let request = track.request.clone();
        let Some(client) = self.client.clone() else {
            self.track = None;
            self.busy = RunStatus::Idle;
            self.emit(Ev::Busy {
                session: sid,
                status: RunStatus::Idle,
            });
            return;
        };
        if self.active.as_deref() != Some(sid.as_str()) {
            self.track = None;
            self.busy = RunStatus::Idle;
            self.emit(Ev::Busy {
                session: sid,
                status: RunStatus::Idle,
            });
            return;
        }
        if let Ok(messages) = client.messages(&sid) {
            if let Some(track) = self.track.as_ref() {
                if track.has_output(&messages) {
                    self.track = None;
                    self.busy = RunStatus::Idle;
                    self.emit(Ev::Busy {
                        session: sid,
                        status: RunStatus::Idle,
                    });
                    return;
                }
            }
        }
        if let Some(track) = self.track.as_mut() {
            track.begin_retry(now);
        }
        self.busy = RunStatus::Busy;
        self.emit(Ev::Busy {
            session: sid.clone(),
            status: RunStatus::Busy,
        });
        match self.post_prompt(&client, &sid, &request) {
            Ok(()) => {
                self.dirty = true;
                self.last_refresh = Instant::now() - Duration::from_secs(5);
                self.refresh_sessions_soon();
            }
            Err(e) => {
                self.track = None;
                self.busy = RunStatus::Idle;
                self.run_busy.set(false);
                self.emit(Ev::RunFailed {
                    session: sid.clone(),
                    message: format!("Sending the prompt failed: {e}"),
                });
                self.emit(Ev::Busy {
                    session: sid,
                    status: RunStatus::Idle,
                });
            }
        }
    }
}

/// Remove ANSI colour/control sequences so parsing works on coloured CLI
/// output too.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        chars.next();
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn valid_url(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && t.len() > 8
}

fn valid_code(text: &str) -> bool {
    let len = text.chars().count();
    (4..=32).contains(&len)
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn json_find_string(
    value: &Value,
    keys: &[&str],
    check: impl Fn(&str) -> bool + Copy,
) -> Option<String> {
    match value {
        Value::Object(map) => {
            for key in keys {
                if let Some(found) = map.get(*key).and_then(Value::as_str) {
                    let found = found.trim();
                    if !found.is_empty() && check(found) {
                        return Some(found.to_string());
                    }
                }
            }
            map.values()
                .find_map(|child| json_find_string(child, keys, check))
        }
        Value::Array(items) => items
            .iter()
            .find_map(|child| json_find_string(child, keys, check)),
        _ => None,
    }
}

fn extract_url(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let Some(start) = token.find("https://").or_else(|| token.find("http://")) else {
            continue;
        };
        let url = token[start..].trim_end_matches(['.', ',', ';', ')', ']', '}', '"', '\'', '>']);
        if valid_url(url) {
            return Some(url.to_string());
        }
    }
    None
}

fn extract_code(line: &str, lower: &str) -> Option<String> {
    // Ignore phrases that mention code but carry no user code, e.g.
    // "check your email for a code".
    let idx = lower.find("code")?;
    let mut rest = line.get(idx + 4..)?.trim();
    let rest_lower = rest.to_lowercase();
    if let Some(after) = rest_lower.strip_prefix("is") {
        if after.starts_with(char::is_whitespace) || after.starts_with(':') {
            rest = rest[2..].trim();
        }
    }
    let rest = rest.trim_start_matches([':', '=', ' ', '\t', '-', '>']);
    let token = rest.split_whitespace().next()?;
    let token = token.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    if valid_code(token) && !token.contains("://") {
        Some(token.to_string())
    } else {
        None
    }
}

/// Pull the verification URL and user code out of `kilo account login --device`
/// output. Handles plain text, ANSI coloured lines, and JSON payloads with
/// either snake_case or camelCase field names.
pub fn parse_device_login(text: &str) -> (Option<String>, Option<String>) {
    let clean = strip_ansi(text);
    let mut url: Option<String> = None;
    let mut code: Option<String> = None;
    let url_keys = [
        "verification_uri_complete",
        "verification_uri",
        "verification_url",
        "complete",
        "url",
        "auth_url",
        "login_url",
    ];
    let code_keys = ["user_code", "userCode", "verification_code", "code"];
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                if url.is_none() {
                    url = json_find_string(&value, &url_keys, valid_url);
                }
                if code.is_none() {
                    code = json_find_string(&value, &code_keys, valid_code);
                }
                continue;
            }
        }
        if url.is_none() {
            if let Some(found) = extract_url(trimmed) {
                url = Some(found);
            }
        }
        if code.is_none() {
            // A `code` query parameter inside a URL is not the user code.
            let without_urls = trimmed
                .split_whitespace()
                .filter(|token| !token.contains("://"))
                .collect::<Vec<_>>()
                .join(" ");
            if !without_urls.is_empty() {
                if let Some(found) = extract_code(&without_urls, &without_urls.to_lowercase()) {
                    code = Some(found);
                }
            }
        }
    }
    (url, code)
}

/// Everything the two output readers and the exit watcher share about one
/// `kilo account login --device` attempt.
#[derive(Default)]
struct SignInCapture {
    url: Option<String>,
    code: Option<String>,
    /// The CLI printed its final "Signed in to …" line.
    success: bool,
    /// The most useful error line seen so far, only reported if the process
    /// ends without a sign-in.
    error: Option<String>,
}

/// True when a line reports a completed sign-in from `kilo account login`.
pub fn is_signin_success(line: &str) -> bool {
    let lower = strip_ansi(line).trim().to_lowercase();
    if lower.is_empty() || lower.contains("not signed in") || lower.contains("sign-out") {
        return false;
    }
    lower.starts_with("signed in to")
        || lower.starts_with("selected kilo")
        || lower.contains("signed in as")
        || lower.contains("login successful")
        || lower.contains("successfully signed in")
}

/// Final result of one sign-in attempt, decided after the account store has
/// been checked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SignInFinish {
    SignedIn,
    Failed(String),
    TimedOut(String),
}

const SIGNIN_TIMEOUT: &str = "Sign-in failed: timed out after 5 minutes. Try again, or run `kilo account login --device` in a terminal.";

/// True for help/usage catalogue lines from the CLI (flag descriptions,
/// command lists, logo/box art), which never explain a failed sign-in.
fn is_cli_help_line(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.starts_with('-') {
        return true;
    }
    let lower = trimmed.to_lowercase();
    if lower.starts_with("usage:")
        || lower.starts_with("commands:")
        || lower.starts_with("options:")
        || lower.starts_with("positionals:")
        || lower.starts_with("flags:")
        || lower.starts_with("examples:")
        || lower.starts_with("global options:")
    {
        return true;
    }
    if lower.contains("auto-approve") || lower.contains("dangerous!") {
        return true;
    }
    const ART: &[char] = &[
        '─', '│', '┌', '┐', '└', '┘', '╭', '╮', '╰', '╯', '━', '┃', '╔', '╗', '╚', '╝', '═',
        '║', '█', '▀', '▄', '■', '░', '▒', '▓', '~', '┬', '┴', '├', '┤', '┼',
    ];
    if trimmed.chars().any(|c| ART.contains(&c)) {
        return true;
    }
    if lower.starts_with("kilo ") && trimmed.contains("  ") {
        return true;
    }
    if trimmed.contains("[boolean]")
        || trimmed.contains("[string]")
        || trimmed.contains("[number]")
        || trimmed.contains("[array]")
        || trimmed.contains("[default:")
        || trimmed.contains("[choices:")
    {
        return true;
    }
    false
}

fn cap_reason(text: &str) -> String {
    const MAX: usize = 160;
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= MAX {
        one_line
    } else {
        let mut cut: String = one_line.chars().take(MAX - 1).collect();
        cut.push('…');
        cut
    }
}

/// Pull a plain reason out of a CLI error line, ignoring benign stderr chatter,
/// the device-code instructions, and help/usage text the CLI may print.
pub fn signin_error_reason(line: &str) -> Option<String> {
    let clean = strip_ansi(line);
    let text = clean.trim();
    if is_cli_help_line(text) {
        return None;
    }
    let lower = text.to_lowercase();
    if lower.starts_with("open ") || lower.starts_with("enter code") || text.contains("://") {
        return None;
    }
    let benign = lower.starts_with("warning")
        || lower.starts_with("warn")
        || lower.starts_with("deprecated")
        || lower.starts_with("debug")
        || lower.starts_with("info")
        || lower.contains("experimentalwarning")
        || lower.contains("punycode");
    if benign {
        return None;
    }
    let looks_like_error = lower.starts_with("error")
        || lower.starts_with("fatal")
        || lower.contains("failed")
        || lower.contains("denied")
        || lower.contains("refused")
        || lower.contains("expired")
        || lower.contains("already exists")
        || lower.contains("not authorized")
        || lower.contains("another kilo account operation")
        || lower.contains("not signed in")
        || lower.contains("cancelled")
        || lower.contains("account operation");
    looks_like_error.then(|| cap_reason(text))
}

/// Decide the outcome of a finished login process, verification-first: the
/// account status wins over anything the CLI printed, so a signed-in user
/// never sees an error. Only when the status could not be read at all do the
/// exit code and output heuristics decide, as before.
fn signin_finish(
    account: AccountCheck,
    success_exit: bool,
    challenge_seen: bool,
    signed_in_line: bool,
    reason: Option<String>,
    code: Option<i32>,
) -> SignInFinish {
    match account {
        AccountCheck::SignedIn => SignInFinish::SignedIn,
        AccountCheck::NotSignedIn => SignInFinish::Failed(signin_failure_message(
            success_exit,
            signed_in_line,
            reason,
            code,
        )),
        AccountCheck::Unavailable => {
            if signed_in_line || (success_exit && challenge_seen) {
                SignInFinish::SignedIn
            } else {
                SignInFinish::Failed(signin_failure_message(
                    success_exit,
                    signed_in_line,
                    reason,
                    code,
                ))
            }
        }
    }
}

fn signin_failure_message(
    success_exit: bool,
    signed_in_line: bool,
    reason: Option<String>,
    code: Option<i32>,
) -> String {
    if signed_in_line {
        return "Sign-in failed: Kilo reported a sign-in, but the account is still not signed in. Run `kilo account login --device` in a terminal for details.".into();
    }
    if success_exit {
        return "Sign-in failed: Kilo CLI exited before showing a sign-in code. Run `kilo account login --device` in a terminal for details.".into();
    }
    match reason {
        Some(reason) => format!("Sign-in failed: {reason}"),
        None => {
            let code = code
                .map(|c| format!("exit code {c}"))
                .unwrap_or_else(|| "no exit status".into());
            format!(
                "Sign-in failed: Kilo sign-in stopped ({code}). Run `kilo account login --device` in a terminal for details."
            )
        }
    }
}

fn read_signin_out(reader: impl Read, ev: Sender<Ev>, capture: Arc<Mutex<SignInCapture>>) {
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        let clean = strip_ansi(&line);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(mut cap) = capture.lock() else {
            return;
        };
        // Keep draining after success so the CLI never writes to a closed pipe,
        // but never turn anything printed afterwards into an error.
        if cap.success {
            continue;
        }
        let (found_url, found_code) = parse_device_login(trimmed);
        let mut changed = false;
        if cap.url.is_none() && found_url.is_some() {
            cap.url = found_url;
            changed = true;
        }
        if cap.code.is_none() && found_code.is_some() {
            cap.code = found_code;
            changed = true;
        }
        if is_signin_success(trimmed) {
            cap.success = true;
        } else if cap.error.is_none() {
            if let Some(reason) = signin_error_reason(trimmed) {
                cap.error = Some(reason);
            }
        }
        let payload = if changed {
            Some((cap.url.clone(), cap.code.clone()))
        } else {
            None
        };
        drop(cap);
        if let Some((url, code)) = payload {
            let _ = ev.send(Ev::SignIn { url, code });
        }
    }
}

fn read_signin_err(reader: impl Read, capture: Arc<Mutex<SignInCapture>>) {
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        let clean = strip_ansi(&line);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(mut cap) = capture.lock() else {
            return;
        };
        if cap.success {
            continue;
        }
        if cap.error.is_none() {
            if let Some(reason) = signin_error_reason(trimmed) {
                cap.error = Some(reason);
            }
        }
    }
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn start_pump(client: KiloClient, tx: Sender<String>, ev: Sender<Ev>, stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("kilo-events".into())
        .spawn(move || {
            let mut failures = 0u32;
            while !stop.load(Ordering::Relaxed) {
                let mut body = match client.open_events() {
                    Ok(body) => {
                        failures = 0;
                        let _ = ev.send(Ev::Connected(true));
                        body
                    }
                    Err(e) => {
                        let _ = ev.send(Ev::Connected(false));
                        failures += 1;
                        if failures <= 3 {
                            let _ = ev.send(Ev::Log(format!("event stream: {e}")));
                        }
                        sleep_backoff(&stop, 500 * failures.min(10));
                        continue;
                    }
                };
                let mut parser = SseParser::new();
                let mut reader = body.as_reader();
                let mut buf = [0u8; 8192];
                loop {
                    if stop.load(Ordering::Relaxed) {
                        let _ = ev.send(Ev::Connected(false));
                        return;
                    }
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let text = String::from_utf8_lossy(&buf[..n]).to_string();
                            for frame in parser.push(&text) {
                                let _ = tx.send(frame);
                            }
                        }
                        Err(_) => break,
                    }
                }
                let _ = ev.send(Ev::Connected(false));
                failures += 1;
                sleep_backoff(&stop, 500 * failures.min(10));
            }
        });
}

fn sleep_backoff(stop: &AtomicBool, ms: u32) {
    let steps = ms / 100;
    for _ in 0..steps.max(1) {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Standard base64, for `data:` URLs on image parts.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        is_cli_help_line, is_signin_success, normalize_path, parse_device_login, read_signin_err,
        read_signin_out, signin_error_reason, signin_finish, strip_ansi, Cmd, Ev, RunPhase,
        RunVerdict, SendRequest, SignInCapture, SignInFinish, TrackedRun, Worker, AUTO_RETRY_DELAY,
        SIGNIN_TIMEOUT,
    };
    use crate::agent::kilo::AccountCheck;
    use crate::agent::types::{Message, MessageInfo, Part, PendingPermission, ToolState};
    use crate::config::ModelChoice;
    use std::path::PathBuf;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    fn text_part(text: &str) -> Part {
        Part {
            kind: "text".into(),
            text: Some(text.into()),
            ..Default::default()
        }
    }

    fn tool_part(tool: &str) -> Part {
        Part {
            kind: "tool".into(),
            tool: Some(tool.into()),
            state: Some(ToolState {
                status: "completed".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn msg(id: &str, role: &str, parts: Vec<Part>, error: Option<serde_json::Value>) -> Message {
        Message {
            info: MessageInfo {
                id: id.into(),
                role: role.into(),
                error,
                ..Default::default()
            },
            parts,
        }
    }

    fn request() -> SendRequest {
        SendRequest {
            text: "fix it".into(),
            model: Some(ModelChoice {
                provider_id: "kilo".into(),
                model_id: "kilo-auto/free".into(),
            }),
            agent: Some("build".into()),
            variant: Some("high".into()),
            images: vec![("shot.png".into(), vec![1, 2, 3])],
        }
    }

    fn prior_turn() -> Message {
        msg("m1", "user", vec![text_part("earlier")], None)
    }

    #[test]
    fn sign_out_cancels_a_pending_device_sign_in() {
        let (ev, rx) = channel::<Ev>();
        let (notices, _) = channel::<crate::notify::Notice>();
        let mut worker = Worker::new(ev, notices);
        worker.signin_bin = Some(std::path::PathBuf::from("kilo"));
        worker.signin_until = Some(Instant::now() + Duration::from_secs(60));
        worker.sign_out();
        assert!(worker.signin_bin.is_none());
        assert!(worker.signin_until.is_none());
        let events: Vec<Ev> = rx.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Ev::SignOutFailed(msg) if msg.contains("Restart Kilo"))),
            "a disconnected sign-out reports a concrete failure instead of staying silent"
        );
        assert!(!events.iter().any(|e| matches!(e, Ev::SignedOut)));
    }

    #[test]
    fn sign_out_success_emits_signed_out_only_after_the_server_agrees() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntrue",
                );
            }
        });
        let (ev, rx) = channel::<Ev>();
        let (notices, _) = channel::<crate::notify::Notice>();
        let mut worker = Worker::new(ev, notices);
        worker.client = Some(crate::agent::client::KiloClient::new(
            format!("http://{addr}"),
            None,
        ));
        worker.sign_out();
        let events: Vec<Ev> = rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(e, Ev::SignedOut)));
        assert!(events.iter().any(|e| matches!(e, Ev::Profile(None))));
        assert!(!events
            .iter()
            .any(|e| matches!(e, Ev::SignOutFailed(_) | Ev::Error(_))));
    }

    fn permission_card(id: &str, title: &str) -> PendingPermission {
        PendingPermission {
            session_id: "s1".into(),
            permission_id: id.into(),
            title: title.into(),
            kind: "bash".into(),
            target: "cargo test".into(),
            detail: None,
        }
    }

    fn approval_notices(rx: &std::sync::mpsc::Receiver<crate::notify::Notice>) -> usize {
        rx.try_iter()
            .filter(|n| matches!(n, crate::notify::Notice::Approval(_)))
            .count()
    }

    #[test]
    fn full_auto_suppresses_the_approval_notice() {
        let (ev, _ev_rx) = channel::<Ev>();
        let (notices, notice_rx) = channel::<crate::notify::Notice>();
        let mut worker = Worker::new(ev, notices);
        worker.handle(Cmd::SetFullAuto(true));
        worker.emit(Ev::Permission(permission_card("p1", "bash: cargo test")));
        assert_eq!(
            approval_notices(&notice_rx),
            0,
            "auto-answered permission cards must not toast, sound or ping the window"
        );
        worker.emit(Ev::Permission(permission_card("p2", "edit: src/lib.rs")));
        assert_eq!(approval_notices(&notice_rx), 0);
    }

    #[test]
    fn approval_notice_fires_once_per_card_when_full_auto_is_off() {
        let (ev, _ev_rx) = channel::<Ev>();
        let (notices, notice_rx) = channel::<crate::notify::Notice>();
        let mut worker = Worker::new(ev, notices);
        worker.handle(Cmd::SetFullAuto(false));
        worker.emit(Ev::Permission(permission_card("p1", "bash: cargo test")));
        assert_eq!(approval_notices(&notice_rx), 1);
        worker.emit(Ev::Permission(permission_card("p1", "bash: cargo test")));
        assert_eq!(
            approval_notices(&notice_rx),
            0,
            "a repeated update for the same permission card must not notify again"
        );
        worker.emit(Ev::Permission(permission_card("p2", "edit: src/lib.rs")));
        assert_eq!(approval_notices(&notice_rx), 1);
    }

    #[test]
    fn toggling_full_auto_at_runtime_takes_effect_on_the_next_permission() {
        let (ev, _ev_rx) = channel::<Ev>();
        let (notices, notice_rx) = channel::<crate::notify::Notice>();
        let mut worker = Worker::new(ev, notices);
        worker.handle(Cmd::SetFullAuto(true));
        worker.emit(Ev::Permission(permission_card("p1", "bash: cargo test")));
        assert_eq!(approval_notices(&notice_rx), 0);
        worker.handle(Cmd::SetFullAuto(false));
        worker.emit(Ev::Permission(permission_card("p2", "bash: cargo build")));
        assert_eq!(approval_notices(&notice_rx), 1);
        worker.handle(Cmd::SetFullAuto(true));
        worker.emit(Ev::Permission(permission_card("p3", "bash: cargo clippy")));
        assert_eq!(approval_notices(&notice_rx), 0);
    }

    #[test]
    fn device_login_parser_reads_plain_output() {
        let output = "Open https://uts.kiloapps.io/device\nEnter code: DVTT-RMMK\n";
        let (url, code) = parse_device_login(output);
        assert_eq!(url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(code.as_deref(), Some("DVTT-RMMK"));
    }

    #[test]
    fn device_login_parser_handles_ansi_colours() {
        let output =
            "\u{1b}[36mOpen\u{1b}[0m \u{1b}[1;4mhttps://uts.kiloapps.io/device?ref=cli&x=1\u{1b}[0m\r\n\
             \u{1b}[33mEnter code:\u{1b}[0m \u{1b}[1mZGPQ-KCXS\u{1b}[0m\r\n";
        let clean = strip_ansi(output);
        assert!(!clean.contains('\u{1b}'));
        let (url, code) = parse_device_login(output);
        assert_eq!(
            url.as_deref(),
            Some("https://uts.kiloapps.io/device?ref=cli&x=1")
        );
        assert_eq!(code.as_deref(), Some("ZGPQ-KCXS"));
    }

    #[test]
    fn device_login_parser_accepts_json_field_variants() {
        let snake =
            r#"{"verification_uri":"https://uts.kiloapps.io/device","user_code":"ABCD-EFGH"}"#;
        let (url, code) = parse_device_login(snake);
        assert_eq!(url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(code.as_deref(), Some("ABCD-EFGH"));

        let camel = r#"{"data":{"verification_url":"https://example.com/login?a=1&b=2","userCode":"WXYZ-1234"}}"#;
        let (url, code) = parse_device_login(camel);
        assert_eq!(url.as_deref(), Some("https://example.com/login?a=1&b=2"));
        assert_eq!(code.as_deref(), Some("WXYZ-1234"));

        let complete =
            r#"{"complete":"https://uts.kiloapps.io/device?code=PRESET","code":"FORM-CODE"}"#;
        let (url, code) = parse_device_login(complete);
        assert_eq!(
            url.as_deref(),
            Some("https://uts.kiloapps.io/device?code=PRESET")
        );
        assert_eq!(code.as_deref(), Some("FORM-CODE"));
    }

    #[test]
    fn device_login_parser_tolerates_a_missing_code() {
        let (url, code) = parse_device_login("Open https://uts.kiloapps.io/device\n");
        assert_eq!(url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert!(code.is_none(), "no code is invented from the URL");
        let (url, code) = parse_device_login("Enter code:\n");
        assert!(url.is_none());
        assert!(code.is_none());
        let (url, code) = parse_device_login("");
        assert!(url.is_none() && code.is_none());
    }

    #[test]
    fn device_login_parser_ignores_code_query_parameters() {
        let (url, code) =
            parse_device_login("Open https://uts.kiloapps.io/device?code=WEB123&ref=cli");
        assert_eq!(
            url.as_deref(),
            Some("https://uts.kiloapps.io/device?code=WEB123&ref=cli")
        );
        assert!(
            code.is_none(),
            "a URL's code parameter is not the user code"
        );
    }

    #[test]
    fn normal_output_never_triggers_a_retry() {
        let now = Instant::now();
        let baseline = vec![prior_turn()];
        let mut track = TrackedRun::new("ses_1".into(), request(), &baseline, now);
        let messages = vec![
            prior_turn(),
            msg("m2", "user", vec![text_part("fix it")], None),
            msg("m3", "assistant", vec![text_part("Done.")], None),
        ];
        assert_eq!(
            track.decide(&messages, now + Duration::from_secs(1)),
            RunVerdict::Succeeded
        );
        assert_eq!(track.phase, RunPhase::Done);
        assert!(track.retry_due.is_none());
        assert_eq!(
            track.decide(&messages, now + Duration::from_secs(2)),
            RunVerdict::Pending
        );
    }

    #[test]
    fn tool_work_counts_as_output() {
        let now = Instant::now();
        let baseline = vec![prior_turn()];
        let mut track = TrackedRun::new("ses_1".into(), request(), &baseline, now);
        let messages = vec![
            prior_turn(),
            msg("m2", "user", vec![text_part("fix it")], None),
            msg("m3", "assistant", vec![tool_part("bash")], None),
        ];
        assert_eq!(
            track.decide(&messages, now + Duration::from_secs(1)),
            RunVerdict::Succeeded
        );
    }

    #[test]
    fn empty_completion_retries_once_then_fails_with_actionable_message() {
        let now = Instant::now();
        let baseline = vec![prior_turn()];
        let mut track = TrackedRun::new("ses_1".into(), request(), &baseline, now);
        let marker_only = vec![
            prior_turn(),
            msg("m2", "user", vec![text_part("fix it")], None),
            msg(
                "m3",
                "assistant",
                vec![
                    Part {
                        kind: "step-start".into(),
                        ..Default::default()
                    },
                    Part {
                        kind: "step-finish".into(),
                        ..Default::default()
                    },
                ],
                None,
            ),
        ];
        assert_eq!(
            track.decide(&marker_only, now + Duration::from_secs(1)),
            RunVerdict::Retry
        );
        assert_eq!(track.phase, RunPhase::RetryScheduled);
        assert_eq!(
            track.retry_due,
            Some(now + Duration::from_secs(1) + AUTO_RETRY_DELAY)
        );
        // Only one automatic retry is ever scheduled.
        assert_eq!(track.decide(&marker_only, now), RunVerdict::Pending);

        track.begin_retry(now + Duration::from_secs(2));
        assert_eq!(track.attempt, 1);
        assert_eq!(track.phase, RunPhase::RetryRunning);
        let retry_finished = vec![
            prior_turn(),
            msg("m2", "user", vec![text_part("fix it")], None),
            msg("m3", "assistant", vec![], None),
            msg("m4", "user", vec![text_part("fix it")], None),
            msg("m5", "assistant", vec![], None),
        ];
        let verdict = track.decide(&retry_finished, now + Duration::from_secs(3));
        match verdict {
            RunVerdict::Failed(message) => {
                assert!(message.starts_with(super::EMPTY_RUN_MESSAGE));
                assert!(message.contains("Settings"));
                assert!(message.contains("Retry"));
            }
            other => panic!("expected failure, got {other:?}"),
        }
        assert_eq!(track.phase, RunPhase::Done);
        assert!(track.retry_due.is_none());
        // No loop: a finished tracker never schedules another attempt.
        assert_eq!(
            track.decide(&retry_finished, now + Duration::from_secs(4)),
            RunVerdict::Pending
        );
    }

    #[test]
    fn successful_retry_clears_the_empty_run() {
        let now = Instant::now();
        let baseline = vec![prior_turn()];
        let mut track = TrackedRun::new("ses_1".into(), request(), &baseline, now);
        let empty = vec![
            prior_turn(),
            msg("m2", "user", vec![text_part("fix it")], None),
            msg("m3", "assistant", vec![], None),
        ];
        assert_eq!(
            track.decide(&empty, now + Duration::from_secs(1)),
            RunVerdict::Retry
        );
        track.begin_retry(now + Duration::from_secs(2));
        let mut answered = empty.clone();
        answered.push(msg("m4", "user", vec![text_part("fix it")], None));
        answered.push(msg(
            "m5",
            "assistant",
            vec![text_part("Here is the fix.")],
            None,
        ));
        assert_eq!(
            track.decide(&answered, now + Duration::from_secs(3)),
            RunVerdict::Succeeded
        );
        assert_eq!(track.phase, RunPhase::Done);
        assert!(track.has_output(&answered));
    }

    #[test]
    fn provider_error_from_message_is_reported_on_final_failure() {
        let now = Instant::now();
        let baseline = vec![prior_turn()];
        let mut track = TrackedRun::new("ses_1".into(), request(), &baseline, now);
        let errored = vec![
            prior_turn(),
            msg("m2", "user", vec![text_part("fix it")], None),
            msg(
                "m3",
                "assistant",
                vec![],
                Some(serde_json::json!({
                    "name": "APIError",
                    "data": { "message": "Invalid API key" }
                })),
            ),
        ];
        assert_eq!(
            track.decide(&errored, now + Duration::from_secs(1)),
            RunVerdict::Retry
        );
        track.begin_retry(now + Duration::from_secs(2));
        let verdict = track.decide(&errored, now + Duration::from_secs(3));
        match verdict {
            RunVerdict::Failed(message) => {
                assert!(message.contains("APIError: Invalid API key"));
                assert!(message.starts_with(super::EMPTY_RUN_MESSAGE));
            }
            other => panic!("expected failure, got {other:?}"),
        }
    }

    #[test]
    fn retry_payload_matches_the_prompt_as_sent() {
        let (tx, _rx) = channel();
        let (ntx, _nrx) = channel();
        let mut worker = Worker::new(tx, ntx);
        let req = request();
        let first = worker.prompt_payload(&req);
        assert_eq!(first["parts"][0]["text"], "fix it");
        assert_eq!(first["parts"][1]["filename"], "shot.png");
        assert_eq!(first["model"]["providerID"], "kilo");
        assert_eq!(first["model"]["modelID"], "kilo-auto/free");
        assert_eq!(first["agent"], "build");
        assert_eq!(first["variant"], "high");
        let retry = worker.prompt_payload(&req);
        assert_eq!(retry["parts"], first["parts"]);
        assert_eq!(retry["model"], first["model"]);
        assert_eq!(retry["agent"], first["agent"]);
        assert_eq!(retry["variant"], first["variant"]);
        assert_ne!(retry["messageID"], first["messageID"]);
    }

    /// Captured verbatim from `kilo account login --device` (CLI 7.10.0) on
    /// Windows: two stdout lines, printed about 5.4s after launch, then silence
    /// while the CLI polls for approval.
    const REAL_CHALLENGE: &str = "Open https://uts.kiloapps.io/device\nEnter code: XBKM-NBFM\n";

    fn read_streams(stdout: &str, stderr: &str) -> (Vec<Ev>, bool, bool, Option<String>) {
        let (tx, rx) = channel();
        let capture = std::sync::Arc::new(std::sync::Mutex::new(SignInCapture::default()));
        read_signin_out(stdout.as_bytes(), tx, capture.clone());
        read_signin_err(stderr.as_bytes(), capture.clone());
        let cap = capture.lock().unwrap();
        (
            rx.try_iter().collect(),
            cap.success,
            cap.url.is_some() || cap.code.is_some(),
            cap.error.clone(),
        )
    }

    #[test]
    fn real_capture_parses_code_and_url_without_an_error() {
        let (url, code) = parse_device_login(REAL_CHALLENGE);
        assert_eq!(url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(code.as_deref(), Some("XBKM-NBFM"));
        let (events, success, challenge, error) = read_streams(REAL_CHALLENGE, "");
        assert!(challenge && !success && error.is_none());
        assert!(!events.iter().any(|e| matches!(e, Ev::SignInFailed(_))));
        let mut last_url = None;
        let mut last_code = None;
        for e in &events {
            if let Ev::SignIn { url, code } = e {
                last_url = url.clone().or(last_url);
                last_code = code.clone().or(last_code);
            }
        }
        assert_eq!(last_url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(last_code.as_deref(), Some("XBKM-NBFM"));
    }

    #[test]
    fn success_detector_matches_the_real_cli_success_lines() {
        assert!(is_signin_success("Signed in to the Kilo personal account"));
        assert!(is_signin_success(
            "Signed in to Kilo organization Acme (org-1)"
        ));
        assert!(is_signin_success("Signed in as Achi"));
        assert!(is_signin_success("Login successful"));
        assert!(!is_signin_success(
            "Not signed in to the Kilo personal account"
        ));
        assert!(!is_signin_success(
            "Kilo sign-out is pending; run kilo account logout again"
        ));
        assert!(!is_signin_success("Open https://uts.kiloapps.io/device"));
    }

    /// Real `kilo --help` capture (CLI 7.10.0, Windows). The owner's v0.1.29
    /// toast showed its `--auto ...` flag line as the sign-in failure reason.
    const REAL_HELP: &str = include_str!("../../tests/fixtures/kilo-help.txt");
    /// Real `kilo account login --device` challenge (CLI 7.10.0, Windows).
    const REAL_LOGIN_CHALLENGE: &str =
        include_str!("../../tests/fixtures/kilo-login-challenge.txt");
    /// Real `kilo account status` when signed out (exit code 1).
    const REAL_STATUS_SIGNED_OUT: &str =
        include_str!("../../tests/fixtures/kilo-account-status-signed-out.txt");
    const SIGNED_IN_STATUS: &str = "echo Signed in to the Kilo personal account";
    const NOT_SIGNED_IN_STATUS: &str = "echo Not signed in to the Kilo personal account";

    #[test]
    fn real_help_text_never_becomes_an_error_reason() {
        for line in REAL_HELP.lines() {
            assert!(
                signin_error_reason(line).is_none(),
                "help line treated as a failure reason: {line}"
            );
        }
        let flagged = "--auto          auto-approve permissions that are not explicitly denied (dangerous!)";
        assert!(is_cli_help_line(flagged));
        assert!(signin_error_reason(flagged).is_none());
        let wrapped = "                                                       [boolean] [default: false]";
        assert!(signin_error_reason(wrapped).is_none());
        let art = "██  ██ ████   ██  ██   ██       ████ ██     ████";
        assert!(signin_error_reason(art).is_none());
        let command = "  kilo account [action]    manage Kilo account sign-in and organizations";
        assert!(signin_error_reason(command).is_none());
    }

    #[test]
    fn real_account_status_fixture_parses_signed_out() {
        assert_eq!(
            crate::agent::kilo::parse_account_status(false, REAL_STATUS_SIGNED_OUT),
            AccountCheck::NotSignedIn
        );
        assert_eq!(
            crate::agent::kilo::parse_account_status(
                true,
                "Signed in to the Kilo personal account\n"
            ),
            AccountCheck::SignedIn
        );
        assert_eq!(
            crate::agent::kilo::parse_account_status(
                false,
                "Another Kilo account operation is running"
            ),
            AccountCheck::Unavailable
        );
        assert_eq!(
            crate::agent::kilo::parse_account_status(false, ""),
            AccountCheck::Unavailable
        );
    }

    #[test]
    fn real_login_fixture_matches_parser() {
        let (url, code) = parse_device_login(REAL_LOGIN_CHALLENGE);
        assert_eq!(url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(code.as_deref(), Some("DMKP-KFDJ"));
    }

    #[test]
    fn usage_text_with_success_is_decided_by_account_status() {
        // The owner's v0.1.29 screenshot: login printed the root usage text
        // (including the `--auto` flag description) and exited non-zero, while
        // the account was actually signed in.
        let reason = REAL_HELP.lines().find_map(signin_error_reason);
        assert!(reason.is_none(), "help output is not a reason: {reason:?}");
        assert_eq!(
            signin_finish(
                AccountCheck::SignedIn,
                false,
                false,
                false,
                reason,
                Some(1)
            ),
            SignInFinish::SignedIn
        );
        // Exit 0 with usage text and no code is also success once verified.
        assert_eq!(
            signin_finish(AccountCheck::SignedIn, true, false, false, None, Some(0)),
            SignInFinish::SignedIn
        );
        // Without a verifiable signed-in account the same output yields a clean
        // failure that never quotes the `--auto` description.
        match signin_finish(
            AccountCheck::NotSignedIn,
            false,
            false,
            false,
            None,
            Some(1),
        ) {
            SignInFinish::Failed(msg) => {
                assert!(msg.starts_with("Sign-in failed: Kilo sign-in stopped (exit code 1)"));
                assert!(!msg.contains("--auto"));
                assert!(!msg.contains("auto-approve"));
            }
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn verification_first_state_machine() {
        let line = "A Kilo grant already exists; run account logout before signing in again";
        let reason = signin_error_reason(line);
        assert_eq!(
            signin_finish(
                AccountCheck::NotSignedIn,
                false,
                false,
                false,
                reason.clone(),
                Some(1)
            ),
            SignInFinish::Failed(format!("Sign-in failed: {line}"))
        );
        assert_eq!(
            signin_finish(
                AccountCheck::SignedIn,
                false,
                true,
                false,
                reason.clone(),
                Some(1)
            ),
            SignInFinish::SignedIn
        );
        // Not signed in always fails even if the CLI printed a success line.
        match signin_finish(AccountCheck::NotSignedIn, true, true, true, None, Some(0)) {
            SignInFinish::Failed(msg) => assert!(msg.contains("still not signed in")),
            other => panic!("expected a failure, got {other:?}"),
        }
        // Unverifiable account falls back to the output heuristics.
        assert_eq!(
            signin_finish(AccountCheck::Unavailable, true, true, false, None, Some(0)),
            SignInFinish::SignedIn
        );
        assert!(matches!(
            signin_finish(AccountCheck::Unavailable, true, false, false, None, Some(0)),
            SignInFinish::Failed(msg) if msg.contains("before showing a sign-in code")
        ));
        assert!(matches!(
            signin_finish(AccountCheck::Unavailable, false, true, false, None, Some(1)),
            SignInFinish::Failed(msg) if msg.starts_with("Sign-in failed: Kilo sign-in stopped (exit code 1)")
        ));
    }

    #[test]
    fn successful_flow_never_emits_an_error_even_with_stderr_noise() {
        // The real CLI can write organization warnings to stderr while the
        // personal sign-in already succeeded and it exits 0.
        let stdout = format!(
            "{REAL_CHALLENGE}Authorizing Kilo organization Acme (org-1)...\nSigned in to the Kilo personal account\nAvailable Kilo organizations: Acme (org-1)\n"
        );
        let stderr = "Warning: ExperimentalWarning: something noisy\nKilo organization Acme (org-1) is not authorized yet; run `kilo account login --device` to use it.\nKilo account operation failed; check the connection and account store, then retry.\n";
        let (events, success, challenge, error) = read_streams(&stdout, stderr);
        assert!(success, "the success line is recognised");
        assert!(challenge);
        assert!(
            error.is_none(),
            "stderr printed after the success line is ignored entirely"
        );
        assert!(
            !events.iter().any(|e| matches!(e, Ev::SignInFailed(_))),
            "the output reader never turns stderr noise into a failure while the flow is alive"
        );
        assert_eq!(
            signin_finish(
                AccountCheck::SignedIn,
                true,
                challenge,
                success,
                error,
                Some(0)
            ),
            SignInFinish::SignedIn,
            "a verified sign-in wins over stored stderr"
        );
        // Even when the stderr noise arrives first, the later success line wins.
        let (tx, rx) = channel();
        let capture = std::sync::Arc::new(std::sync::Mutex::new(SignInCapture::default()));
        read_signin_err(stderr.as_bytes(), capture.clone());
        read_signin_out(stdout.as_bytes(), tx, capture.clone());
        let rg = capture.lock().unwrap();
        assert!(rg.success && rg.error.is_some());
        assert!(
            !rx.try_iter().any(|e| matches!(e, Ev::SignInFailed(_))),
            "no failure event while the process is still running"
        );
        assert_eq!(
            signin_finish(
                AccountCheck::SignedIn,
                true,
                true,
                rg.success,
                rg.error.clone(),
                Some(0)
            ),
            SignInFinish::SignedIn
        );
    }

    #[test]
    fn stderr_error_does_not_end_a_flow_that_signs_in_later() {
        let (events, success, challenge, error) = read_streams(
            &format!("{REAL_CHALLENGE}Signed in to the Kilo personal account\n"),
            "Kilo account operation failed; check the connection and account store, then retry.\n",
        );
        assert!(success && challenge);
        assert!(!events.iter().any(|e| matches!(e, Ev::SignInFailed(_))));
        assert_eq!(
            signin_finish(
                AccountCheck::SignedIn,
                true,
                challenge,
                success,
                error,
                Some(0)
            ),
            SignInFinish::SignedIn
        );
    }

    #[test]
    fn benign_stderr_lines_are_ignored() {
        for line in [
            "Warning: ExperimentalWarning: fetch is experimental",
            "DEP0040: The `punycode` module is deprecated.",
            "Open https://uts.kiloapps.io/device",
            "Enter code: XBKM-NBFM",
            "   ",
            "debug: request id 123",
        ] {
            assert!(
                signin_error_reason(line).is_none(),
                "benign line treated as an error: {line}"
            );
        }
    }

    #[test]
    fn genuine_failure_yields_one_plain_reason() {
        let line = "A Kilo grant already exists; run account logout before signing in again";
        let reason = signin_error_reason(line);
        assert_eq!(reason.as_deref(), Some(line));
        assert_eq!(
            signin_finish(
                AccountCheck::NotSignedIn,
                false,
                false,
                false,
                reason,
                Some(1)
            ),
            SignInFinish::Failed(format!("Sign-in failed: {line}"))
        );
        let long = "error ".to_string() + &"word ".repeat(80);
        let capped = signin_error_reason(&long).expect("error line is kept");
        assert!(capped.chars().count() <= 160, "reason is capped");
        assert!(capped.ends_with('…'));
    }

    fn write_fake_cli(dir: &std::path::Path, name: &str, body: &str, exit: i32) -> PathBuf {
        write_fake_cli_status(dir, name, body, exit, NOT_SIGNED_IN_STATUS, 1)
    }

    /// Fake `kilo` whose `account login` and `account status` behave
    /// differently, so verification-first flows can be tested end to end.
    fn write_fake_cli_status(
        dir: &std::path::Path,
        name: &str,
        body: &str,
        exit: i32,
        status_body: &str,
        status_exit: i32,
    ) -> PathBuf {
        #[cfg(windows)]
        {
            let path = dir.join(format!("{name}.cmd"));
            let mut text = String::from("@echo off\r\n");
            text.push_str("if \"%1\"==\"account\" if \"%2\"==\"status\" goto status\r\n");
            for line in body.lines() {
                text.push_str(line);
                text.push_str("\r\n");
            }
            text.push_str(&format!("exit /b {exit}\r\n"));
            text.push_str(":status\r\n");
            for line in status_body.lines() {
                text.push_str(line);
                text.push_str("\r\n");
            }
            text.push_str(&format!("exit /b {status_exit}\r\n"));
            std::fs::write(&path, text).unwrap();
            path
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join(format!("{name}.sh"));
            let text = format!(
                "#!/bin/sh\nif [ \"$1\" = \"account\" ] && [ \"$2\" = \"status\" ]; then\n{status_body}\nexit {status_exit}\nfi\n{body}\nexit {exit}\n"
            );
            std::fs::write(&path, text).unwrap();
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).unwrap();
            path
        }
    }

    fn drive_signin(path: &std::path::Path, after_start: impl FnOnce(&mut Worker)) -> Vec<Ev> {
        let (ev, rx) = channel::<Ev>();
        let (notices, _) = channel::<crate::notify::Notice>();
        let mut worker = Worker::new(ev, notices);
        worker.kilo_bin = Some(path.to_string_lossy().to_string());
        worker.handle(crate::agent::Cmd::SignIn);
        after_start(&mut worker);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            worker.tick();
            let mut terminal = false;
            while let Ok(e) = rx.try_recv() {
                terminal |= matches!(
                    e,
                    Ev::SignedIn | Ev::SignInFailed(_) | Ev::SignInTimedOut(_)
                );
                events.push(e);
            }
            if terminal {
                std::thread::sleep(Duration::from_millis(250));
                worker.tick();
                while let Ok(e) = rx.try_recv() {
                    events.push(e);
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        worker.cancel_sign_in();
        events
    }

    #[test]
    fn fake_cli_success_emits_signed_in_and_no_error() {
        let dir = std::env::temp_dir().join(format!("oxicode-signin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli_status(
            &dir,
            "ok",
            "echo Open https://uts.kiloapps.io/device\necho Enter code: XBKM-NBFM\necho Signed in to the Kilo personal account",
            0,
            SIGNED_IN_STATUS,
            0,
        );
        let events = drive_signin(&script, |_| {});
        let _ = std::fs::remove_file(&script);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Ev::SignIn { code: Some(c), .. } if c == "XBKM-NBFM")),
            "the code reaches the card: {events:?}"
        );
        assert!(
            events.iter().any(|e| matches!(e, Ev::SignedIn)),
            "success reaches the card: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Ev::SignInFailed(_) | Ev::SignInTimedOut(_))),
            "no error event on a successful flow: {events:?}"
        );
    }

    #[test]
    fn fake_cli_success_with_pending_org_stderr_emits_no_error() {
        let dir = std::env::temp_dir().join(format!("oxicode-signin-org-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli_status(
            &dir,
            "orgok",
            "echo Open https://uts.kiloapps.io/device\necho Enter code: XBKM-NBFM\n>&2 echo Kilo organization Acme (org-1) is not authorized yet; run account login to use it.\necho Signed in to the Kilo personal account\n>&2 echo Kilo account operation failed; check the connection and account store, then retry.",
            0,
            SIGNED_IN_STATUS,
            0,
        );
        let events = drive_signin(&script, |_| {});
        let _ = std::fs::remove_file(&script);
        assert!(
            events.iter().any(|e| matches!(e, Ev::SignedIn)),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Ev::SignInFailed(_) | Ev::SignInTimedOut(_))),
            "stderr noise after a real sign-in must not raise an error: {events:?}"
        );
    }

    #[test]
    fn fake_cli_usage_output_with_signed_in_account_is_success() {
        // Child exits non-zero after printing the `--auto` help line, but the
        // account status check says signed in: success, no error event.
        let dir = std::env::temp_dir().join(format!("oxicode-signin-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli_status(
            &dir,
            "usageok",
            "echo Options:\necho       --auto          auto-approve permissions that are not explicitly denied (dangerous!)\necho                                                                          [boolean] [default: false]",
            1,
            SIGNED_IN_STATUS,
            0,
        );
        let events = drive_signin(&script, |_| {});
        let _ = std::fs::remove_file(&script);
        assert!(
            events.iter().any(|e| matches!(e, Ev::SignedIn)),
            "verified signed-in account wins over the usage output: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Ev::SignInFailed(_) | Ev::SignInTimedOut(_))),
            "never an error event when verified signed in: {events:?}"
        );
    }

    #[test]
    fn fake_cli_usage_output_with_signed_out_account_is_a_clean_failure() {
        let dir = std::env::temp_dir().join(format!("oxicode-signin-usagebad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli_status(
            &dir,
            "usagebad",
            "echo Options:\necho       --auto          auto-approve permissions that are not explicitly denied (dangerous!)\necho                                                                          [boolean] [default: false]",
            1,
            NOT_SIGNED_IN_STATUS,
            1,
        );
        let events = drive_signin(&script, |_| {});
        let _ = std::fs::remove_file(&script);
        let failures: Vec<&String> = events
            .iter()
            .filter_map(|e| match e {
                Ev::SignInFailed(msg) => Some(msg),
                _ => None,
            })
            .collect();
        assert_eq!(failures.len(), 1, "{events:?}");
        assert!(
            !failures[0].contains("--auto") && !failures[0].contains("auto-approve"),
            "help text is never the failure reason: {}",
            failures[0]
        );
        assert!(
            failures[0].starts_with("Sign-in failed: Kilo sign-in stopped (exit code 1)"),
            "{}",
            failures[0]
        );
        assert!(!events.iter().any(|e| matches!(e, Ev::SignedIn)));
    }

    #[test]
    fn fake_cli_failure_reports_one_plain_error() {
        let dir = std::env::temp_dir().join(format!("oxicode-signin-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli(
            &dir,
            "already",
            ">&2 echo A Kilo grant already exists; run account logout before signing in again",
            1,
        );
        let events = drive_signin(&script, |_| {});
        let _ = std::fs::remove_file(&script);
        let failures: Vec<&String> = events
            .iter()
            .filter_map(|e| match e {
                Ev::SignInFailed(msg) => Some(msg),
                _ => None,
            })
            .collect();
        assert_eq!(failures.len(), 1, "one failure, no retries: {events:?}");
        assert_eq!(
            failures[0],
            "Sign-in failed: A Kilo grant already exists; run account logout before signing in again"
        );
        assert!(!events.iter().any(|e| matches!(e, Ev::SignedIn)));
    }

    #[test]
    fn fake_cli_timeout_is_reported_once() {
        let dir = std::env::temp_dir().join(format!("oxicode-signin-slow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli(
            &dir,
            "slow",
            "echo Open https://uts.kiloapps.io/device\necho Enter code: XBKM-NBFM\nping -n 20 127.0.0.1 > nul",
            0,
        );
        let events = drive_signin(&script, |worker| {
            worker.signin_until = Some(Instant::now() + Duration::from_millis(400));
        });
        let _ = std::fs::remove_file(&script);
        let timeouts = events
            .iter()
            .filter(|e| matches!(e, Ev::SignInTimedOut(_)))
            .count();
        assert_eq!(timeouts, 1, "{events:?}");
        assert!(matches!(
            events.iter().find(|e| matches!(e, Ev::SignInTimedOut(_))),
            Some(Ev::SignInTimedOut(msg)) if msg == SIGNIN_TIMEOUT
        ));
        assert!(!events
            .iter()
            .any(|e| matches!(e, Ev::SignInFailed(_) | Ev::SignedIn)));
    }

    #[test]
    fn fake_cli_timeout_with_signed_in_account_is_success() {
        let dir = std::env::temp_dir().join(format!("oxicode-signin-latesign-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = write_fake_cli_status(
            &dir,
            "late",
            "echo Open https://uts.kiloapps.io/device\necho Enter code: XBKM-NBFM\nping -n 20 127.0.0.1 > nul",
            0,
            SIGNED_IN_STATUS,
            0,
        );
        let events = drive_signin(&script, |worker| {
            worker.signin_until = Some(Instant::now() + Duration::from_millis(400));
        });
        let _ = std::fs::remove_file(&script);
        assert!(
            events.iter().any(|e| matches!(e, Ev::SignedIn)),
            "a timeout is verified before it is reported: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Ev::SignInFailed(_) | Ev::SignInTimedOut(_))),
            "no timeout or failure once the account is verified signed in: {events:?}"
        );
    }

    #[test]
    fn normalizes_project_dirs() {
        assert_eq!(
            normalize_path("F:\\Projects\\OxiCode\\"),
            normalize_path("f:/Projects/OxiCode")
        );
        assert_ne!(normalize_path("/a"), normalize_path("/b"));
    }
}
