use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent::client::KiloClient;
use crate::agent::events::SseParser;
use crate::agent::kilo::{find_kilo, start_server, KiloServer};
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
    InstallKilo,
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
    Log(String),
    Error(String),
    Notice(String),
    SignIn {
        url: Option<String>,
        code: Option<String>,
    },
    SignedIn,
    SignInFailed(String),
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

struct Worker {
    ev: Sender<Ev>,
    notices: Sender<crate::notify::Notice>,
    run_busy: std::cell::Cell<bool>,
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
    last_signin_check: Instant,
    install_until: Option<Instant>,
    last_install_check: Instant,
}

impl Worker {
    fn new(ev: Sender<Ev>, notices: Sender<crate::notify::Notice>) -> Self {
        let (raw_tx, raw_rx) = channel();
        Self {
            ev,
            notices,
            run_busy: std::cell::Cell::new(false),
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
            last_signin_check: Instant::now(),
            install_until: None,
            last_install_check: Instant::now(),
        }
    }

    /// Every event that a user should hear about is mirrored to the notifier
    /// thread at the moment it happens, so a background window still gets its
    /// toast and sound without waiting for a repaint.
    fn emit(&self, ev: Ev) {
        match &ev {
            Ev::Permission(card) => {
                let what = if card.title.is_empty() {
                    "Kilo needs your approval".to_string()
                } else {
                    format!("Kilo needs approval: {}", card.title)
                };
                let _ = self.notices.send(crate::notify::Notice::Approval(what));
            }
            Ev::Busy { status, .. } => {
                let was_busy = self.run_busy.get();
                self.run_busy.set(*status != RunStatus::Idle);
                if was_busy && *status == RunStatus::Idle {
                    let _ = self.notices.send(crate::notify::Notice::Finished);
                }
            }
            Ev::Error(text) => {
                let _ = self
                    .notices
                    .send(crate::notify::Notice::Failure(text.clone()));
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
            Cmd::CancelSignIn => {
                self.signin_bin = None;
                self.signin_until = None;
            }
            Cmd::InstallKilo => self.install_kilo(),
            Cmd::NewSession => self.new_session(),
            Cmd::SelectSession(id) => {
                // Only the transcript changes; re-listing sessions here would
                // loop with the UI that selects them.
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

    fn sign_in(&mut self) {
        let Some(bin) = find_kilo(self.kilo_bin.as_deref()) else {
            self.emit(Ev::SignInFailed(
                "Kilo Code CLI is not installed yet. Install it first, then sign in.".into(),
            ));
            return;
        };
        self.signin_bin = Some(bin.path.clone());
        self.signin_until = Some(Instant::now() + Duration::from_secs(300));
        self.last_signin_check = Instant::now();
        self.emit(Ev::SignIn {
            url: None,
            code: None,
        });
        let ev = self.ev.clone();
        let path = bin.path.clone();
        let _ = std::thread::Builder::new()
            .name("kilo-signin".into())
            .spawn(move || {
                let mut cmd = Command::new(&path);
                cmd.args(["account", "login", "--device"])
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
                        let _ = ev.send(Ev::SignInFailed(format!(
                            "Could not start Kilo sign-in: {e}"
                        )));
                        return;
                    }
                };
                if let Some(out) = child.stdout.take() {
                    let ev = ev.clone();
                    let _ = std::thread::Builder::new()
                        .name("kilo-signin-out".into())
                        .spawn(move || read_signin(out, ev));
                }
                if let Some(err) = child.stderr.take() {
                    let _ = std::thread::Builder::new()
                        .name("kilo-signin-err".into())
                        .spawn(move || read_signin(err, ev));
                }
                let _ = child.wait();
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
        self.project_fresh = true;
        self.emit(Ev::Status(AgentStatus::Starting));
        let Some(root) = self.root.clone() else {
            self.emit(Ev::Status(AgentStatus::Offline("No folder open".into())));
            return;
        };
        self.pump_stop.store(true, Ordering::Relaxed);
        self.server = None;
        self.client = None;

        let directory = Some(root.display().to_string());
        if let Ok(url) = std::env::var("OXICODE_KILO_URL") {
            if !url.trim().is_empty() {
                let client = KiloClient::new(url.clone(), crate::agent::client::auth_from_env())
                    .with_directory(directory.clone());
                match client.health() {
                    Ok(version) => {
                        self.log(format!("attached to {url}"));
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
        let Some(client) = self.client.clone() else {
            return;
        };
        match client.sign_out() {
            Ok(()) => {
                self.emit(Ev::Profile(None));
                self.emit(Ev::Notice("Signed out of Kilo Code".into()));
            }
            Err(e) => self.emit(Ev::Error(format!("Could not sign out: {e}"))),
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
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(sid) = self.active.clone() else {
            return;
        };
        let statuses = client.statuses().unwrap_or_default();
        let status = statuses.get(&sid).copied().unwrap_or(RunStatus::Idle);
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
                } else {
                    self.log(format!("message refresh failed: {e}"));
                }
            }
        }
    }

    fn new_session(&mut self) {
        let Some(client) = self.client.clone() else {
            self.emit(Ev::Error("Kilo is not connected yet".into()));
            return;
        };
        match client.create_session(None) {
            Ok(session) => {
                self.active = Some(session.id.clone());
                self.emit(Ev::SessionCreated(session.id));
                self.refresh_sessions_soon();
                self.dirty = true;
            }
            Err(e) => self.emit(Ev::Error(format!("Could not create a session: {e}"))),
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
        if self.client.is_none() {
            self.emit(Ev::Error("Kilo is not connected yet".into()));
            return;
        }
        let title: String = text.lines().next().unwrap_or("").chars().take(48).collect();
        let Some(sid) = self.ensure_session(&title) else {
            return;
        };
        self.msg_id += 1;
        let message_id = format!(
            "msg_{}_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            self.msg_id
        );
        let mut parts = vec![json!({ "type": "text", "text": text })];
        for (name, png) in &images {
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
        if let Some(model) = model {
            if !model.provider_id.is_empty() && !model.model_id.is_empty() {
                payload["model"] = json!({
                    "providerID": model.provider_id,
                    "modelID": model.model_id
                });
            }
        }
        if let Some(agent) = agent {
            if !agent.is_empty() {
                payload["agent"] = Value::String(agent);
            }
        }
        if let Some(variant) = variant {
            if !variant.is_empty() {
                payload["variant"] = Value::String(variant);
            }
        }
        self.busy = RunStatus::Busy;
        self.emit(Ev::Busy {
            session: sid.clone(),
            status: RunStatus::Busy,
        });
        let client = self.client.clone().unwrap();
        let mut last_err = String::new();
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(800));
            }
            match client.prompt_async(&sid, &payload) {
                Ok(()) => {
                    self.dirty = true;
                    self.last_refresh = Instant::now() - Duration::from_secs(5);
                    self.refresh_sessions_soon();
                    return;
                }
                Err(e) => last_err = e,
            }
        }
        self.busy = RunStatus::Idle;
        self.emit(Ev::Busy {
            session: sid,
            status: RunStatus::Idle,
        });
        self.emit(Ev::Error(format!("Sending the prompt failed: {last_err}")));
    }

    fn abort(&mut self) {
        let (Some(client), Some(sid)) = (self.client.clone(), self.active.clone()) else {
            return;
        };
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
        let Some(client) = self.client.clone() else {
            return;
        };
        if let Err(e) = client.delete_session(&id) {
            self.emit(Ev::Error(format!("Delete failed: {e}")));
            return;
        }
        if self.active.as_deref() == Some(id.as_str()) {
            self.active = None;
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
                        self.busy = RunStatus::Idle;
                        self.emit(Ev::Busy {
                            session: sid.to_string(),
                            status: RunStatus::Idle,
                        });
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
        if let Some(bin) = self.signin_bin.clone() {
            if now.duration_since(self.last_signin_check) > Duration::from_secs(2) {
                self.last_signin_check = now;
                if let Some((signed_in, text)) = crate::agent::kilo::account_status(&bin) {
                    if signed_in {
                        self.log(format!("Kilo account ready: {text}"));
                        self.signin_bin = None;
                        self.signin_until = None;
                        self.emit(Ev::SignedIn);
                        if self.root.is_some() {
                            self.stop_server();
                            self.boot();
                        }
                    }
                }
                if self.signin_until.map(|until| now > until).unwrap_or(false) {
                    self.signin_bin = None;
                    self.signin_until = None;
                    self.emit(Ev::SignInFailed(
                        "Sign-in timed out. Try again, or run `kilo account login` in a terminal."
                            .into(),
                    ));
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
        if self.dirty && now.duration_since(self.last_refresh) > Duration::from_millis(120) {
            self.refresh_active();
            self.dirty = false;
            self.last_refresh = now;
        }
        if self.busy == RunStatus::Busy
            && now.duration_since(self.last_status) > Duration::from_millis(1400)
        {
            self.last_status = now;
            if let Some(client) = self.client.clone() {
                if let (Some(sid), Ok(map)) = (self.active.clone(), client.statuses()) {
                    let status = map.get(&sid).copied().unwrap_or(RunStatus::Idle);
                    if status != self.busy {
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
}

fn read_signin(reader: impl Read, ev: Sender<Ev>) {
    let mut url: Option<String> = None;
    let mut code: Option<String> = None;
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        let line = line.trim().to_string();
        if let Some(rest) = line.strip_prefix("Open ") {
            url = Some(rest.trim().to_string());
        }
        if let Some(rest) = line.strip_prefix("Enter code:") {
            code = Some(rest.trim().to_string());
        }
        if url.is_some() || code.is_some() {
            let _ = ev.send(Ev::SignIn {
                url: url.clone(),
                code: code.clone(),
            });
        }
        if line.to_lowercase().contains("signed in") {
            break;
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
    use super::{normalize_path, read_signin, Ev};
    use std::sync::mpsc::channel;

    #[test]
    fn signin_output_is_parsed() {
        let (tx, rx) = channel();
        read_signin(
            "Open https://uts.kiloapps.io/device
Enter code: ZGPQ-KCXS
"
            .as_bytes(),
            tx,
        );
        let mut url = None;
        let mut code = None;
        while let Ok(Ev::SignIn { url: u, code: c }) = rx.try_recv() {
            url = u.or(url);
            code = c.or(code);
        }
        assert_eq!(url.as_deref(), Some("https://uts.kiloapps.io/device"));
        assert_eq!(code.as_deref(), Some("ZGPQ-KCXS"));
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
