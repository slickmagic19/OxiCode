//! Agent panel, rebuilt from the ground up against Barang's chat panel
//! (`web/src/ui/chat.ts`): a full-bleed session tab strip, a Qoder-style
//! transcript (brand-tinted prompt card, prose, folded action runs, file
//! cards), a changes section with Keep / Reject, and the undocked composer.

mod changes;
pub mod composer;
mod style;
mod tabs;
mod templates;
mod transcript;

pub use changes::{derive_changes, revert, review_key, ChangeEntry};
pub use composer::Picker;
pub use templates::{manager as templates_manager, ManagerDraft};

use crate::agent::types::{
    AgentStatus, Message, PendingPermission, SessionInfo, SignInState, Todo,
};
use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use egui::{Color32, CornerRadius, Margin, Sense, Stroke, Ui};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default)]
pub struct ImageAttachment {
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<Vec<u8>>,
    /// PNG bytes the agent receives; empty when encoding failed.
    pub png: std::sync::Arc<Vec<u8>>,
}

#[derive(Clone, Default)]
pub struct Attachment {
    pub name: String,
    pub content: String,
    pub image: Option<ImageAttachment>,
    pub texture: Option<egui::TextureHandle>,
}

impl Attachment {
    pub fn text(name: String, content: String) -> Self {
        Self {
            name,
            content,
            image: None,
            texture: None,
        }
    }

    /// An image the agent can see: decoded, squared off to the provider's
    /// working size and re-encoded as PNG.
    pub fn image(name: String, bytes: &[u8]) -> Option<Self> {
        let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h) = decoded.dimensions();
        let (w, h, rgba) =
            crate::image_util::fit(w, h, decoded.as_raw(), crate::image_util::MAX_EDGE);
        let png = crate::image_util::encode_png(w, h, &rgba)?;
        Some(Self {
            name: if name.to_ascii_lowercase().ends_with(".png") {
                name
            } else {
                format!("{}.png", name.trim_end_matches('.'))
            },
            content: String::new(),
            image: Some(ImageAttachment {
                width: w,
                height: h,
                rgba: std::sync::Arc::new(rgba),
                png: std::sync::Arc::new(png),
            }),
            texture: None,
        })
    }
}

/// Turn a file into an attachment: images become pixels the model can see,
/// everything text-like is inlined as text.
pub fn attachment_from_file(path: &std::path::Path) -> Result<Attachment, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    if let Some(image) = Attachment::image(name.clone(), &bytes) {
        return Ok(image);
    }
    let slice = &bytes[..bytes.len().min(128 * 1024)];
    match std::str::from_utf8(slice) {
        Ok(text) => Ok(Attachment::text(name, text.to_string())),
        Err(_) => Err(format!("{name} is not an image or a text file")),
    }
}

/// Largest file an `@path` mention will inline into a prompt.
pub const MAX_MENTION_BYTES: u64 = 200 * 1024;

fn mention_boundary(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '(' | '[' | '{' | '<' | '"' | '\'' | ',' | ';' | ':' | '>'
        )
}

fn mention_token_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\' | '~' | '+' | '#')
}

/// Paths mentioned as `@<path>` at a word boundary, in order, de-duplicated.
pub fn mention_tokens(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '@' || (i > 0 && !mention_boundary(chars[i - 1])) {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < chars.len() && mention_token_char(chars[end]) {
            end += 1;
        }
        let token: String = chars[start..end].iter().collect();
        let token = token.trim_end_matches('.').to_string();
        if !token.is_empty() && !out.contains(&token) {
            out.push(token);
        }
        i = end.max(i + 1);
    }
    out
}

fn resolve_mention(root: &std::path::Path, token: &str) -> Option<std::path::PathBuf> {
    let rel = token.trim_start_matches("./").replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains("..")
        || rel.contains(':')
        || rel.ends_with('/')
    {
        return None;
    }
    let path = root.join(rel);
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

/// Turn `@path` mentions that resolve inside the workspace into file
/// attachments. Missing tokens stay plain text; oversized files are skipped
/// with a notice.
pub fn mention_attachments(
    text: &str,
    workspace: Option<&std::path::Path>,
) -> (Vec<Attachment>, Vec<String>) {
    let mut atts = Vec::new();
    let mut notices = Vec::new();
    let Some(root) = workspace else {
        return (atts, notices);
    };
    for token in mention_tokens(text) {
        let Some(path) = resolve_mention(root, &token) else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > MAX_MENTION_BYTES {
            notices.push(format!(
                "Skipped @{token}: {} is larger than {} KB",
                token,
                MAX_MENTION_BYTES / 1024
            ));
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| token.clone());
        atts.push(Attachment::text(name, content));
    }
    (atts, notices)
}

/// Format an attachment exactly as the send pipeline appends it to a prompt.
pub fn attachment_block(a: &Attachment) -> String {
    format!("\n\nAttached file: {}\n```\n{}\n```", a.name, a.content)
}

impl Default for AgentStatus {
    fn default() -> Self {
        AgentStatus::Offline("Open a folder to start Kilo Code".into())
    }
}

#[derive(Clone)]
pub struct AgentData {
    pub status: AgentStatus,
    pub connected: bool,
    pub sessions: Vec<SessionInfo>,
    pub models: Vec<crate::agent::types::ModelRef>,
    pub agents: Vec<crate::agent::types::AgentInfo>,
    pub active: Option<String>,
    pub messages: Vec<Message>,
    pub todos: Vec<Todo>,
    pub run: crate::agent::types::RunStatus,
    pub permissions: Vec<PendingPermission>,
    pub logs: Vec<String>,
    pub error: Option<String>,
    /// The last run finished empty even after an automatic retry; shown as a
    /// card in the transcript until the user retries or dismisses it.
    pub run_error: Option<String>,
    pub signin: SignInState,
    /// A sign-out request failed; the card shows the concrete error and the
    /// retry / force / restart actions until it succeeds or is dismissed.
    pub signout_error: Option<String>,
    pub signout_pending: bool,
    pub installing: bool,
    /// Signed-in Kilo account, when there is one.
    pub profile: Option<crate::agent::types::Profile>,
    /// The worker has reported the account state since the kernel last
    /// started. Stays false while the kernel boots so the sign-in invite
    /// never flashes before the first profile answer arrives.
    pub account_known: bool,
    pub titles: HashMap<String, String>,
    /// A folder's session list is on its way.
    pub sessions_loading: bool,
    /// The open session's transcript is on its way.
    pub messages_loading: bool,
    /// Persisted conversation history: cached transcripts, titles, and
    /// per-conversation token/cost totals.
    pub store: crate::agent::sessions::SessionStore,
}

impl Default for AgentData {
    fn default() -> Self {
        Self {
            status: AgentStatus::default(),
            connected: false,
            sessions: Vec::new(),
            models: Vec::new(),
            agents: Vec::new(),
            active: None,
            messages: Vec::new(),
            todos: Vec::new(),
            run: crate::agent::types::RunStatus::Idle,
            permissions: Vec::new(),
            logs: Vec::new(),
            error: None,
            run_error: None,
            signin: SignInState::default(),
            signout_error: None,
            signout_pending: false,
            installing: false,
            profile: None,
            account_known: false,
            titles: HashMap::new(),
            sessions_loading: false,
            messages_loading: false,
            store: crate::agent::sessions::SessionStore::new(),
        }
    }
}

impl AgentData {
    pub fn title_for(&self, id: &str) -> Option<&str> {
        self.titles
            .get(id)
            .map(String::as_str)
            .or_else(|| {
                self.sessions
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.title.as_str())
            })
            .or_else(|| {
                self.store
                    .find(id)
                    .map(|s| s.title.as_str())
                    .filter(|t| !t.is_empty())
            })
            .filter(|t| !t.is_empty())
    }

    pub fn usage(&self) -> crate::agent::types::Usage {
        let mut total = crate::agent::types::Usage::default();
        for message in &self.messages {
            let u = message.usage();
            total.input += u.input;
            total.output += u.output;
            total.cost += u.cost;
        }
        total
    }

    pub fn active_title(&self) -> Option<&str> {
        let id = self.active.as_deref()?;
        self.title_for(id)
    }

    pub fn ready(&self) -> bool {
        matches!(self.status, AgentStatus::Ready { .. })
    }

    /// The transcript should show the idle "Sign in to Kilo Code" invite.
    /// Only once the kernel is ready, the account answer arrived, sessions
    /// finished loading, and no profile or sign-in/sign-out flow owns the card.
    pub fn show_signin_invite(&self) -> bool {
        self.ready()
            && self.account_known
            && self.profile.is_none()
            && self.signin.phase == crate::agent::types::SignInPhase::Idle
            && !self.sessions_loading
            && self.signout_error.is_none()
            && !self.signout_pending
    }

    pub fn is_busy(&self) -> bool {
        self.run != crate::agent::types::RunStatus::Idle
    }

    /// Persisted token/cost totals for one conversation, preferring the live
    /// transcript when the conversation is the worker's active one.
    pub fn session_usage(&self, id: Option<&str>) -> crate::agent::sessions::SessionUsage {
        let Some(id) = id else {
            return crate::agent::sessions::SessionUsage::default();
        };
        let mut total = self.store.usage_for(id);
        if self.active.as_deref() == Some(id) && !self.messages.is_empty() {
            let live = self.usage();
            if live.total() > 0 {
                total.input = live.input;
                total.output = live.output;
                if live.cost > 0.0 {
                    total.cost = live.cost;
                    total.estimated = false;
                }
            }
        }
        total
    }

    pub fn session_message_count(&self, id: Option<&str>) -> usize {
        let Some(id) = id else {
            return 0;
        };
        if self.active.as_deref() == Some(id) && !self.messages.is_empty() {
            self.messages.len()
        } else {
            self.store.find(id).map(|r| r.message_count).unwrap_or(0)
        }
    }

    /// A view of one conversation: the live transcript when it is the active
    /// session, otherwise the cached transcript from the store.
    pub fn for_session(&self, id: Option<&str>) -> AgentData {
        let mut out = self.clone();
        out.active = id.map(str::to_string);
        let Some(id) = id else {
            out.messages.clear();
            out.todos.clear();
            out.permissions.clear();
            out.run = crate::agent::types::RunStatus::Idle;
            return out;
        };
        if self.active.as_deref() == Some(id) {
            out.permissions = self
                .permissions
                .iter()
                .filter(|p| p.session_id == id)
                .cloned()
                .collect();
        } else {
            out.messages = self.store.messages_for(id);
            out.todos.clear();
            out.permissions.clear();
            out.run = crate::agent::types::RunStatus::Idle;
            out.run_error = None;
            out.error = None;
        }
        out
    }
}

/// Conversations shown as tabs: the folder's sessions minus any whose tab was
/// closed. Closed chats stay in history and closing never deletes them.
pub fn open_sessions(data: &AgentData) -> Vec<&SessionInfo> {
    data.sessions
        .iter()
        .filter(|s| !data.store.is_closed(&s.id))
        .collect()
}

/// The open tab that takes over when `id` closes: the next one to its right,
/// else the one to its left, else none (the empty new-chat state).
pub fn neighbour_after_close(data: &AgentData, id: &str) -> Option<String> {
    let pos = data.sessions.iter().position(|s| s.id == id)?;
    let open = |s: &&SessionInfo| s.id != id && !data.store.is_closed(&s.id);
    data.sessions
        .iter()
        .skip(pos + 1)
        .find(open)
        .or_else(|| data.sessions.iter().take(pos).rev().find(open))
        .map(|s| s.id.clone())
}

/// Close a conversation's tab without deleting it. When the closed tab was
/// active its neighbour becomes active; closing the last tab leaves the
/// empty new-chat state. Returns the active session after closing.
pub fn close_session_tab(data: &mut AgentData, id: &str) -> Option<String> {
    data.store.close_tab(id);
    if data.active.as_deref() != Some(id) {
        return data.active.clone();
    }
    let next = neighbour_after_close(data, id);
    data.active = next.clone();
    data.messages.clear();
    data.todos.clear();
    data.permissions.clear();
    data.run_error = None;
    data.run = crate::agent::types::RunStatus::Idle;
    next
}

/// Reopen a conversation from history: it becomes the active chat and its tab
/// returns to the strip once (reopening an open chat never duplicates it).
/// Returns true when a closed tab was reopened.
pub fn reopen_session_tab(data: &mut AgentData, id: &str) -> bool {
    data.active = Some(id.to_string());
    data.store.open_tab(id)
}

/// Permanently remove a saved conversation after the history dropdown's
/// confirm: the record leaves the store and the tab leaves the strip, and a
/// deleted active chat hands over to its neighbour. Returns the removed
/// record for an undo.
pub fn delete_session_record(
    data: &mut AgentData,
    id: &str,
) -> Option<crate::agent::sessions::SessionRecord> {
    let was_active = data.active.as_deref() == Some(id);
    let next = neighbour_after_close(data, id);
    let rec = data.store.remove(id)?;
    data.sessions.retain(|s| s.id != id);
    if was_active {
        data.active = next.clone();
        data.messages.clear();
        data.todos.clear();
        data.permissions.clear();
        data.run_error = None;
        data.run = crate::agent::types::RunStatus::Idle;
    }
    Some(rec)
}

/// Screen-space geometry of one rendered prompt card, refreshed every frame so
/// the panel can pin the question that owns the visible part of the transcript.
#[derive(Clone, Copy, Default)]
pub struct MsgGeo {
    pub idx: usize,
    pub top: f32,
    pub bottom: f32,
}

#[derive(Default)]
pub struct AgentUi {
    pub composer: String,
    pub attachments: Vec<Attachment>,
    pub sent: Vec<(String, Vec<Attachment>)>,
    pub next_att_id: u64,
    pub lightbox: Option<Attachment>,
    pub focus_composer: bool,
    pub stick_bottom: bool,
    pub chat_scroll: Option<f32>,
    pub open_folds: HashSet<String>,
    pub collapsed_cards: HashSet<String>,
    pub reviewed: HashSet<String>,
    pub changes_open: bool,
    pub todos_open: bool,
    pub picker: Option<Picker>,
    pub feedback: HashMap<usize, i8>,
    pub msg_geo: Vec<MsgGeo>,
    pub pin_jump: Option<(usize, f32)>,
    pub flash: Option<(usize, f64)>,
    pub reason_edits: HashMap<String, String>,
    pub reason_edit: Option<String>,
    pub reason_draft: String,
    /// Workspace-relative files offered by the `@` mention picker.
    pub mention_files: Vec<String>,
    pub mention_selected: usize,
    /// Query key the selection belongs to, so a new query resets it.
    pub mention_key: Option<String>,
    /// A mention the user dismissed with Escape; stays closed until it changes.
    pub mention_dismissed: Option<String>,
    /// Saved prompt templates, mirrored to the config dir.
    pub templates: Vec<crate::config::PromptTemplate>,
    /// Per-turn checkpoints the transcript can offer as "Revert this turn".
    pub turn_checkpoints: Vec<crate::checkpoints::TurnCheckpointView>,
    /// Checkpoint id awaiting the person's confirm click.
    pub revert_confirm: Option<u64>,
    /// Prompt templates manager window.
    pub templates_open: bool,
    pub templates_draft: ManagerDraft,
    /// Chat history dropdown: open flag, search text and focus request.
    pub history_open: bool,
    pub history_query: String,
    pub history_focus: bool,
    /// Conversation awaiting the dropdown's delete confirmation.
    pub history_confirm: Option<String>,
    /// Conversation being renamed inline in the dropdown, with its draft.
    pub history_rename: Option<String>,
    pub history_rename_draft: String,
}

impl AgentUi {
    pub fn new() -> Self {
        Self {
            changes_open: true,
            todos_open: true,
            ..Default::default()
        }
    }
}

#[derive(Debug)]
pub enum AgentAction {
    EditPrompt(usize),
    RetryLast,
    ExportChat,
    RenameSession(String),
    NewSession,
    SelectSession(String),
    /// Close a session's tab without deleting the saved conversation.
    CloseSession(String),
    DeleteSession(String),
    TogglePin(String),
    AttachFile,
    RemoveAttachment(usize),
    AttachPaths(Vec<std::path::PathBuf>),
    PasteClipboard,
    Refresh,
    Restart,
    Send,
    Abort,
    Permission {
        session: String,
        permission: String,
        response: &'static str,
    },
    SetModel(crate::agent::types::ModelRef),
    SetReasoning(Option<String>),
    AddModel,
    AddProvider,
    SetAgent(String),
    ClearError,
    OpenSettings,
    Suggest(String),
    SignIn,
    CancelSignIn,
    OpenSignInUrl(String),
    RetrySignOut,
    ForceSignOut,
    InstallKilo,
    KeepChange {
        path: String,
        fp: String,
    },
    RejectChange {
        path: String,
        fp: String,
    },
    KeepAllChanges,
    RejectAllChanges,
    OpenFile(String),
    /// Open a URL or a file:line link clicked in the transcript.
    OpenLink(crate::links::LinkTarget),
    /// Restore the files a turn changed to their pre-turn content.
    RevertTurn(u64),
    /// Switch between one chat and two side-by-side chats.
    /// Commit an inline rename from the sidebar.
    RenameSessionTo {
        id: String,
        title: String,
    },
    /// Restore a deleted conversation from the sidebar's undo bar.
    RestoreSession(Box<crate::agent::sessions::SessionRecord>),
}

/// The agent actions offered on a text selection in the editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectionAction {
    Ask,
    Explain,
    Fix,
    SendToChat,
}

impl SelectionAction {
    pub const ALL: [SelectionAction; 4] = [
        SelectionAction::Ask,
        SelectionAction::Explain,
        SelectionAction::Fix,
        SelectionAction::SendToChat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SelectionAction::Ask => "Ask OxiCode about Selection",
            SelectionAction::Explain => "Explain Selection",
            SelectionAction::Fix => "Fix Selection",
            SelectionAction::SendToChat => "Send Selection to Chat",
        }
    }

    /// Explain and Fix send the prompt right away; Ask and Send leave it in
    /// the composer for the person to finish.
    pub fn sends_immediately(self) -> bool {
        matches!(self, SelectionAction::Explain | SelectionAction::Fix)
    }
}

/// A selection handed from the editor to the agent panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionRequest {
    pub action: SelectionAction,
    /// File path shown in the prompt; `None` for an unsaved buffer.
    pub path: Option<String>,
    /// 1-based first and last line of the selection.
    pub start_line: usize,
    pub end_line: usize,
    pub text: String,
}

/// Fence language for a path's extension, empty when unknown.
pub fn fence_language(path: Option<&str>) -> String {
    let ext = path
        .and_then(|p| p.rsplit_once('.'))
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "jsx",
        "py" | "pyi" => "python",
        "rb" => "ruby",
        "go" => "go",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "cs" => "csharp",
        "swift" => "swift",
        "php" => "php",
        "lua" => "lua",
        "sh" | "bash" | "zsh" => "bash",
        "ps1" => "powershell",
        "json" => "json",
        "jsonc" => "jsonc",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "xml" => "xml",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "less" => "less",
        "md" | "mdx" => "markdown",
        "sql" => "sql",
        "vue" => "vue",
        "svelte" => "svelte",
        "dart" => "dart",
        "zig" => "zig",
        _ => "",
    }
    .to_string()
}

/// The prompt a selection action pre-fills into the composer.
pub fn selection_prompt(req: &SelectionRequest) -> String {
    let loc = match (req.action, req.path.as_deref()) {
        (_, Some(path)) if req.start_line == req.end_line => {
            format!("{path} (line {})", req.start_line)
        }
        (_, Some(path)) => format!("{path} (lines {}-{})", req.start_line, req.end_line),
        (_, None) if req.start_line == req.end_line => {
            format!("the untitled buffer (line {})", req.start_line)
        }
        (_, None) => format!(
            "the untitled buffer (lines {}-{})",
            req.start_line, req.end_line
        ),
    };
    let fence = "```";
    let lang = fence_language(req.path.as_deref());
    let code = req.text.trim_end_matches('\n');
    let block = format!("{fence}{lang}\n{code}\n{fence}");
    match req.action {
        SelectionAction::Ask => format!("Question about {loc}:\n\n{block}\n\n"),
        SelectionAction::SendToChat => format!("From {loc}:\n\n{block}\n\n"),
        SelectionAction::Explain => format!(
            "Explain this selection from {loc}:\n\n{block}\n\nExplain what this code does and why."
        ),
        SelectionAction::Fix => format!(
            "Fix this selection from {loc}:\n\n{block}\n\nFind and fix any bugs in this selection."
        ),
    }
}

/// Pre-fill the composer from an editor selection. Explain and Fix also ask
/// the caller to send it straight away.
pub fn apply_selection_action(ui: &mut AgentUi, req: &SelectionRequest) -> Option<AgentAction> {
    ui.composer = selection_prompt(req);
    ui.focus_composer = true;
    req.action.sends_immediately().then_some(AgentAction::Send)
}

#[derive(Clone, Copy)]
pub struct AgentPrefs<'a> {
    pub model: Option<&'a crate::config::ModelChoice>,
    pub agent_name: Option<&'a str>,
    pub full_auto: bool,
    pub free_only: bool,
    /// Reasoning variant in force for the selected model, if any.
    pub reasoning: Option<&'a str>,
    pub pinned: &'a [String],
}

pub fn show(
    ui: &mut Ui,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    prefs: AgentPrefs<'_>,
) -> Vec<AgentAction> {
    let mut actions = Vec::new();
    let avail = ui.max_rect();
    ui.painter().rect_filled(avail, 0, theme.panel);
    ui.allocate_rect(avail, Sense::hover());

    if avail.width() > 40.0 && avail.height() > 20.0 {
        show_pane(ui, avail, data, state, theme, prefs, &mut actions);
    }
    actions
}

/// One conversation pane: composer, changes, todos, banners, transcript and
/// the session tab strip.
fn show_pane(
    parent: &mut Ui,
    rect: egui::Rect,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    prefs: AgentPrefs<'_>,
    actions: &mut Vec<AgentAction>,
) {
    let mut pane_ui = parent.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .id_salt("agent-pane")
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    pane_ui.set_clip_rect(rect);
    pane_ui.set_width(rect.width());
    let ui = &mut pane_ui;
    let avail = ui.max_rect();

    // Leave the composer off the floor: it reads as a floating card rather
    // than a strip welded to the bottom edge.
    let mut bottom = avail.bottom() - 18.0;

    // 1) Composer on the floor, as tall as the draft needs.
    let composer_h = composer::height(ui.ctx(), state, avail.width());
    let composer_rect = egui::Rect::from_min_max(
        egui::pos2(avail.left(), bottom - composer_h),
        egui::pos2(avail.right(), bottom),
    );
    bottom -= composer_h;

    // 2) CHANGES: this session's edits with Keep / Reject.
    let session = data.active.clone().unwrap_or_default();
    let session_changes = derive_changes(&data.messages);
    if !session_changes.is_empty() {
        let rows = session_changes.len().min(6) as f32;
        let list_h = if state.changes_open {
            8.0 + rows * 30.0 + 8.0
        } else {
            10.0
        };
        let h = 12.0 + 28.0 + list_h + 6.0;
        let rect = egui::Rect::from_min_max(
            egui::pos2(avail.left() + 14.0, bottom - h),
            egui::pos2(avail.right() - 14.0, bottom),
        );
        bottom -= h;
        let mut child = child_ui(ui, rect);
        changes::section(
            &mut child,
            &session_changes,
            state,
            &session,
            theme,
            actions,
        );
    }

    // 3) Todo checklist.
    if !data.todos.is_empty() {
        let list_h = if state.todos_open {
            5.0 + data.todos.len().min(5) as f32 * 20.0 + 4.0
        } else {
            0.0
        };
        let h = 8.0 + 24.0 + list_h;
        let rect = egui::Rect::from_min_max(
            egui::pos2(avail.left() + 14.0, bottom - h),
            egui::pos2(avail.right() - 14.0, bottom),
        );
        bottom -= h;
        let mut child = child_ui(ui, rect);
        todos_section(&mut child, data, state, theme);
    }

    // 5) Error banner.
    if let Some(err) = &data.error {
        let h = 44.0;
        let rect = egui::Rect::from_min_max(
            egui::pos2(avail.left() + 14.0, bottom - h),
            egui::pos2(avail.right() - 14.0, bottom),
        );
        bottom -= h;
        let mut child = child_ui(ui, rect);
        error_box(&mut child, err, theme, actions);
    }

    // 6) Permission approvals.
    for p in &data.permissions {
        let h = 104.0;
        let rect = egui::Rect::from_min_max(
            egui::pos2(avail.left() + 14.0, bottom - h),
            egui::pos2(avail.right() - 14.0, bottom),
        );
        bottom -= h;
        let mut child = child_ui(ui, rect);
        permission_card(&mut child, p, theme, actions);
    }

    // 7) Session tab strip at the top of the chatbox.
    let tabs_rect = egui::Rect::from_min_max(
        avail.min,
        egui::pos2(avail.right(), avail.top() + style::STRIP_H),
    );
    let mut tabs_ui = child_ui(ui, tabs_rect);
    tabs::strip(&mut tabs_ui, data, state, theme, actions);
    let strip_h = tabs_rect.height();

    // 8) Transcript fills the middle.
    let list_rect = egui::Rect::from_min_max(
        egui::pos2(avail.left(), avail.top() + strip_h),
        egui::pos2(avail.right(), bottom.max(avail.top() + strip_h)),
    );
    if list_rect.height() > 20.0 {
        let mut list_ui = child_ui(ui, list_rect);
        let list_h = list_rect.height();
        state.msg_geo.clear();
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("agent-transcript")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(list_h)
            .stick_to_bottom(state.stick_bottom && state.chat_scroll.is_none());
        if let Some(target) = state.chat_scroll.take() {
            scroll = scroll.vertical_scroll_offset(target.max(0.0));
        }
        let signin_open = data.signin.is_open()
            || data.signin.is_succeeded()
            || data.show_signin_invite()
            || data.signout_error.is_some()
            || data.signout_pending;
        let out = scroll.show(&mut list_ui, |ui| {
            ui.add_space(16.0);
            let view_w = ui.available_width();
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                let w = (view_w - 28.0).max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(w);
                        transcript::body(ui, data, state, theme, w, actions);
                        if signin_open || !data.ready() {
                            if data.messages.is_empty() {
                                ui.add_space(12.0);
                            }
                            ui_state_card(ui, data, theme, actions);
                        }
                    },
                );
            });
            ui.add_space(26.0);
        });
        pin_bar(ui, list_rect, data, state, theme, &out);
        jump_to_latest(ui, list_rect, state, theme, &out);
    }

    // 9) Composer.
    let mut composer_ui = child_ui(ui, composer_rect);
    if composer::composer(&mut composer_ui, data, state, theme, prefs, actions) {
        actions.push(AgentAction::Send);
    }

    if state.lightbox.is_some() {
        lightbox(ui.ctx(), state, theme);
    }
}

/// Floating "jump to latest" control, shown whenever the view is scrolled away
/// from the newest message.
fn jump_to_latest(
    ui: &mut Ui,
    list_rect: egui::Rect,
    state: &mut AgentUi,
    theme: &Theme,
    out: &egui::scroll_area::ScrollAreaOutput<()>,
) {
    let max_offset = (out.content_size.y - out.inner_rect.height()).max(0.0);
    if out.state.clamped_offset().y >= max_offset - 8.0 {
        return;
    }
    let size = 30.0;
    // Centred over the transcript, the way VS Code floats its jump-to-latest.
    let rect = egui::Rect::from_center_size(
        egui::pos2(list_rect.center().x, list_rect.bottom() - size * 0.5 - 12.0),
        egui::Vec2::splat(size),
    );
    let resp = ui.interact(
        rect,
        ui.make_persistent_id("agent-jump-latest"),
        egui::Sense::click(),
    );
    let hover = resp.hovered();
    ui.painter().circle_filled(
        rect.center(),
        size / 2.0,
        if hover {
            theme.surface_hi
        } else {
            theme.surface
        },
    );
    ui.painter().circle_stroke(
        rect.center(),
        size / 2.0,
        egui::Stroke::new(
            1.0,
            if hover {
                theme.accent
            } else {
                theme.border_strong
            },
        ),
    );
    crate::icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(14.0)),
        crate::icons::Icon::ArrowDown,
        if hover {
            theme.accent_text
        } else {
            theme.text_dim
        },
        1.1,
    );
    if hover {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        state.stick_bottom = true;
        // Aim at the measured end of the content: a huge sentinel made egui
        // drop the request, so the button did nothing.
        state.chat_scroll = Some(max_offset);
    }
    resp.on_hover_text(
        egui::RichText::new("Jump to latest")
            .size(11.0)
            .color(theme.text_dim),
    );
}

/// The question that owns the visible part of the transcript, pinned to the top
/// of the list once its card has scrolled away (Barang's `chat-pinbar`). A
/// click scrolls the card back into view and flashes it.
fn pin_bar(
    ui: &mut Ui,
    list_rect: egui::Rect,
    data: &AgentData,
    state: &mut AgentUi,
    theme: &Theme,
    out: &egui::scroll_area::ScrollAreaOutput<()>,
) {
    let Some(geo) = state
        .msg_geo
        .iter()
        .rev()
        .find(|g| g.top <= out.inner_rect.top() + 0.5)
        .copied()
    else {
        return;
    };
    // Only once the card itself is gone from the viewport.
    if geo.bottom > out.inner_rect.top() + 0.5 {
        return;
    }
    let Some(msg) = data.messages.get(geo.idx) else {
        return;
    };
    let text = prompt_summary(msg);
    if text.is_empty() {
        return;
    }
    let bar = egui::Rect::from_min_max(
        egui::pos2(list_rect.left() + 14.0, list_rect.top() + 6.0),
        egui::pos2(list_rect.right() - 14.0, list_rect.top() + 38.0),
    );
    let resp = ui.interact(bar, ui.scope_id().with("chat-pinbar"), Sense::click());
    let painter = ui.painter();
    painter.rect(
        bar,
        CornerRadius::same(10),
        style::bubble_fill(theme),
        Stroke::new(
            1.0,
            if resp.hovered() {
                style::tint(theme.border, theme.accent, 0.45)
            } else {
                style::bubble_stroke(theme)
            },
        ),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        painter,
        egui::Rect::from_min_size(
            egui::pos2(bar.left() + 10.0, bar.center().y - 5.5),
            egui::Vec2::splat(11.0),
        ),
        Icon::Prompt,
        theme.text_faint,
        1.1,
    );
    painter.text(
        egui::pos2(bar.left() + 28.0, bar.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(&text, bar.width() - 62.0, 6.4),
        crate::theme::ui_font(12.5),
        theme.text_dim,
    );
    icons::paint(
        painter,
        egui::Rect::from_center_size(
            egui::pos2(bar.right() - 13.0, bar.center().y),
            egui::Vec2::splat(11.0),
        ),
        Icon::ChevronUp,
        theme.text_faint,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        let target = out.state.clamped_offset().y + (geo.top - out.inner_rect.top()) - 6.0;
        state.chat_scroll = Some(target.max(0.0));
        state.stick_bottom = false;
        state.flash = Some((geo.idx, ui.input(|i| i.time) + 1.1));
    }
}

/// One line of a prompt, for the pinned bar: the synthetic attachment tags and
/// attachment lines never belong in it.
fn prompt_summary(msg: &Message) -> String {
    let raw = msg.plain_text();
    let mut out = String::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("Attached file:") {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(line);
        if out.chars().count() > 200 {
            break;
        }
    }
    if let Some(at) = out.find("[[oxi:att:") {
        if let Some(end) = out[at..].find("]]") {
            out.replace_range(at..at + end + 2, "");
        }
    }
    out.trim().to_string()
}

fn child_ui(ui: &mut Ui, rect: egui::Rect) -> Ui {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect);
    child.set_width(rect.width());
    child
}

fn error_box(ui: &mut Ui, err: &str, theme: &Theme, actions: &mut Vec<AgentAction>) {
    let width = ui.available_width();
    ui.add_space(6.0);
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0xf7, 0x76, 0x8e, 16))
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(0xf7, 0x76, 0x8e, 77),
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(width - 20.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                icons::show(ui, Icon::Warning, 13.0, theme.red);
                ui.label(
                    egui::RichText::new(crate::design::ellipsize(err, width - 70.0, 6.0))
                        .size(12.0)
                        .color(theme.red),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if style::small_button(ui, "Dismiss", theme, true).clicked() {
                        actions.push(AgentAction::ClearError);
                    }
                    if action_hint(err).is_some()
                        && style::small_button(ui, "Settings", theme, true).clicked()
                    {
                        actions.push(AgentAction::OpenSettings);
                    }
                });
            });
        });
}

fn action_hint(err: &str) -> Option<&'static str> {
    let lower = err.to_lowercase();
    let auth = [
        "sign in", "unauthor", "billing", "credit", "api key", "apikey", "401", "token",
    ];
    if auth.iter().any(|k| lower.contains(k)) {
        Some("Check the provider key in Settings → Models.")
    } else {
        None
    }
}

fn permission_card(
    ui: &mut Ui,
    p: &PendingPermission,
    theme: &Theme,
    actions: &mut Vec<AgentAction>,
) {
    let width = ui.available_width();
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border_strong))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                icons::show(ui, Icon::Shield, 14.0, theme.yellow);
                ui.label(
                    egui::RichText::new(if p.kind.is_empty() {
                        "permission".to_string()
                    } else {
                        p.kind.clone()
                    })
                    .size(12.5)
                    .strong()
                    .color(theme.yellow),
                );
                ui.label(
                    egui::RichText::new("needs approval")
                        .size(11.5)
                        .color(theme.text_dim),
                );
            });
            let target = if !p.target.is_empty() {
                p.target.clone()
            } else {
                p.title.clone()
            };
            if !target.is_empty() {
                ui.add_space(5.0);
                ui.label(
                    egui::RichText::new(crate::design::ellipsize(&target, width - 40.0, 5.9))
                        .font(theme::mono_font(11.0))
                        .color(theme.text_dim),
                );
            }
            if let Some(detail) = p.detail.as_ref().filter(|d| !d.is_empty()) {
                ui.label(
                    egui::RichText::new(crate::design::ellipsize(detail, width - 40.0, 5.9))
                        .font(theme::mono_font(11.0))
                        .color(theme.text_faint),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if style::small_button(ui, "Allow once", theme, true).clicked() {
                    actions.push(AgentAction::Permission {
                        session: p.session_id.clone(),
                        permission: p.permission_id.clone(),
                        response: "once",
                    });
                }
                if style::small_button(ui, "Always", theme, true).clicked() {
                    actions.push(AgentAction::Permission {
                        session: p.session_id.clone(),
                        permission: p.permission_id.clone(),
                        response: "always",
                    });
                }
                if style::small_button(ui, "Reject", theme, true).clicked() {
                    actions.push(AgentAction::Permission {
                        session: p.session_id.clone(),
                        permission: p.permission_id.clone(),
                        response: "reject",
                    });
                }
            });
        });
}

fn todos_section(ui: &mut Ui, data: &AgentData, state: &mut AgentUi, theme: &Theme) {
    let width = ui.available_width();
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.border);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        if style::icon_button(
            ui,
            if state.todos_open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            18.0,
            "Collapse todos",
            theme,
        )
        .clicked()
        {
            state.todos_open = !state.todos_open;
        }
        style::section_label(ui, "Todos", theme);
        style::count_badge(ui, data.todos.len(), theme);
    });
    if !state.todos_open {
        return;
    }
    ui.add_space(5.0);
    egui::ScrollArea::vertical()
        .id_salt("todos-list")
        .max_height(160.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(width - 4.0);
            for t in data.todos.iter().take(40) {
                let (row, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), Sense::hover());
                let color = if t.done() {
                    theme.green
                } else {
                    theme.text_faint
                };
                icons::paint(
                    ui.painter(),
                    egui::Rect::from_min_size(
                        row.left_top() + egui::vec2(2.0, 3.5),
                        egui::Vec2::splat(12.0),
                    ),
                    if t.done() { Icon::Check } else { Icon::Clock },
                    color,
                    1.1,
                );
                ui.painter().text(
                    egui::pos2(row.left() + 20.0, row.center().y),
                    egui::Align2::LEFT_CENTER,
                    crate::design::ellipsize(&t.content, row.width() - 30.0, 6.0),
                    theme::ui_font(12.0),
                    if t.done() {
                        theme.text_faint
                    } else {
                        theme.text_dim
                    },
                );
            }
        });
    ui.add_space(4.0);
}

fn ui_state_card(ui: &mut Ui, data: &AgentData, theme: &Theme, actions: &mut Vec<AgentAction>) {
    let width = ui.available_width();
    if data.signout_error.is_some() || data.signout_pending {
        signout_card(ui, data, theme, width, actions);
        return;
    }
    if data.signin.is_open() || data.signin.is_succeeded() {
        signin_card(ui, data, theme, width, actions);
        return;
    }
    // A connected kernel whose account is confirmed signed out: one calm
    // invite with a single Sign in button instead of discovering the badge in
    // the status bar. Hidden while the kernel is loading or the account state
    // is still unknown.
    if data.show_signin_invite() {
        signin_card(ui, data, theme, width, actions);
        return;
    }
    // A starting kernel draws nothing here: the panel is already showing the
    // loading bones, and a second animated placeholder only competes with them.
    if let AgentStatus::Offline(msg) = &data.status {
        offline_card(ui, width, theme, msg, actions);
    }
}

fn card_frame(ui: &mut Ui, theme: &Theme, width: f32, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border_strong))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            body(ui);
        });
}

fn small_spinner(ui: &mut Ui, theme: &Theme, color: egui::Color32) {
    let radius = 5.5;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(radius * 2.0 + 4.0, radius * 2.0 + 2.0),
        Sense::hover(),
    );
    let center = rect.center();
    let now = ui.input(|i| i.time) as f32;
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(1.0, theme.border_strong));
    let steps = 10;
    let phase = (now * 2.4) % std::f32::consts::TAU;
    let mut last: Option<egui::Pos2> = None;
    for i in 0..=steps {
        let angle = phase + (i as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
        let point = center + egui::vec2(angle.cos(), angle.sin()) * radius;
        if let Some(prev) = last {
            ui.painter()
                .line_segment([prev, point], Stroke::new(1.6, color));
        }
        last = Some(point);
    }
    ui.ctx().request_repaint();
}

fn signin_card(
    ui: &mut Ui,
    data: &AgentData,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    use crate::agent::types::SignInPhase;
    let signin = &data.signin;
    card_frame(ui, theme, width, |ui| {
        let title = match signin.phase {
            SignInPhase::Succeeded => "Signed in to Kilo Code",
            SignInPhase::Failed | SignInPhase::TimedOut => "Sign in to Kilo Code",
            _ => "Sign in to Kilo Code",
        };
        ui.horizontal(|ui| {
            if signin.is_succeeded() {
                icons::show(ui, Icon::Check, 14.0, theme.green);
            } else {
                icons::show(ui, Icon::SignIn, 14.0, theme.accent_text);
            }
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(title)
                    .size(12.5)
                    .strong()
                    .color(theme.text),
            );
        });
        ui.add_space(4.0);

        match signin.phase {
            SignInPhase::Idle => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("Sign in so the agent can run without a terminal.")
                            .size(11.5)
                            .color(theme.text_dim),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
                ui.add_space(10.0);
                if crate::ui::primary_button(ui, "Sign in", None, theme).clicked() {
                    actions.push(AgentAction::SignIn);
                }
            }
            SignInPhase::Starting => {
                ui.horizontal_wrapped(|ui| {
                    small_spinner(ui, theme, theme.accent);
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Starting Kilo sign-in…")
                            .size(11.5)
                            .color(theme.text_dim),
                    );
                });
                ui.add_space(10.0);
                if style::small_button(ui, "Cancel", theme, true).clicked() {
                    actions.push(AgentAction::CancelSignIn);
                }
            }
            SignInPhase::Waiting => {
                if signin.code.is_some() || signin.url.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                        if let Some(code) = &signin.code {
                            ui.label(
                                egui::RichText::new(code)
                                    .font(theme::mono_font(20.0))
                                    .strong()
                                    .color(theme.accent_text),
                            );
                            if style::small_button(ui, "Copy code", theme, true).clicked() {
                                ui.ctx().copy_text(code.clone());
                            }
                        }
                    });
                }
                if let Some(url) = &signin.url {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Open this page in your browser and enter the code:")
                            .size(11.0)
                            .color(theme.text_dim),
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(url)
                                .font(theme::mono_font(10.5))
                                .color(theme.text_dim),
                        )
                        .wrap_mode(egui::TextWrapMode::Wrap),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    if let Some(url) = &signin.url {
                        if crate::ui::primary_button(ui, "Open browser & sign in", None, theme)
                            .clicked()
                        {
                            if let Some(code) = &signin.code {
                                ui.ctx().copy_text(code.clone());
                            }
                            actions.push(AgentAction::OpenSignInUrl(url.clone()));
                        }
                        if style::small_button(ui, "Copy link", theme, true).clicked() {
                            ui.ctx().copy_text(url.clone());
                        }
                    }
                    if style::small_button(ui, "Cancel", theme, true).clicked() {
                        actions.push(AgentAction::CancelSignIn);
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    small_spinner(ui, theme, theme.accent);
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Waiting for approval in your browser…")
                            .size(11.0)
                            .color(theme.text_dim),
                    );
                });
                if let Some(open_err) = &signin.browser_error {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Could not open the browser — copy the link instead.")
                            .size(11.0)
                            .color(theme.red),
                    );
                    if !open_err.trim().is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(open_err)
                                    .size(10.0)
                                    .color(theme.text_faint),
                            )
                            .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                    }
                }
            }
            SignInPhase::Succeeded => {
                let name = data
                    .profile
                    .as_ref()
                    .map(|profile| profile.display().trim().to_string())
                    .filter(|name| !name.is_empty());
                ui.label(
                    egui::RichText::new(match &name {
                        Some(name) => format!("Signed in as {name}"),
                        None => "Signed in".to_string(),
                    })
                    .size(12.0)
                    .color(theme.text),
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    if style::small_button(ui, "Done", theme, true).clicked() {
                        actions.push(AgentAction::CancelSignIn);
                    }
                    ui.label(
                        egui::RichText::new("This closes automatically in a moment.")
                            .size(10.5)
                            .color(theme.text_faint),
                    );
                });
            }
            SignInPhase::Failed | SignInPhase::TimedOut => {
                if let Some(err) = &signin.error {
                    let message = if err.starts_with("Sign-in failed") {
                        err.clone()
                    } else {
                        format!("Sign-in failed: {err}")
                    };
                    ui.add(
                        egui::Label::new(egui::RichText::new(message).size(11.0).color(theme.red))
                            .wrap_mode(egui::TextWrapMode::Wrap),
                    );
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Or run this in a terminal:")
                        .size(10.5)
                        .color(theme.text_faint),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("kilo account login --device")
                            .font(theme::mono_font(10.5))
                            .color(theme.text_dim),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    if crate::ui::primary_button(ui, "Retry", None, theme).clicked() {
                        actions.push(AgentAction::SignIn);
                    }
                    if style::small_button(ui, "Dismiss", theme, true).clicked() {
                        actions.push(AgentAction::CancelSignIn);
                    }
                });
            }
            SignInPhase::Cancelled => {}
        }
    });
}

fn signout_card(
    ui: &mut Ui,
    data: &AgentData,
    theme: &Theme,
    width: f32,
    actions: &mut Vec<AgentAction>,
) {
    card_frame(ui, theme, width, |ui| {
        ui.horizontal(|ui| {
            icons::show(ui, Icon::Warning, 14.0, theme.yellow);
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(if data.signout_pending {
                    "Signing out of Kilo Code…"
                } else {
                    "Could not sign out of Kilo Code"
                })
                .size(12.5)
                .strong()
                .color(theme.text),
            );
        });
        if let Some(err) = &data.signout_error {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(egui::RichText::new(err).size(11.0).color(theme.red))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(
                    "Retry uses the Kilo server again. Sign out (force) runs `kilo account logout`; Restart Kilo reconnects the kernel.",
                )
                .size(10.5)
                .color(theme.text_faint),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if style::small_button(ui, "Retry", theme, true).clicked() {
                    actions.push(AgentAction::RetrySignOut);
                }
                if style::small_button(ui, "Sign out (force)", theme, true).clicked() {
                    actions.push(AgentAction::ForceSignOut);
                }
                if style::small_button(ui, "Restart Kilo", theme, true).clicked() {
                    actions.push(AgentAction::Restart);
                }
            });
        } else if data.signout_pending {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                small_spinner(ui, theme, theme.accent);
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("Asking the Kilo server to clear the account…")
                        .size(11.0)
                        .color(theme.text_dim),
                );
            });
        }
    });
}

/// The kernel never arrived: what happened, and the one button that retries.
fn offline_card(ui: &mut Ui, width: f32, theme: &Theme, msg: &str, actions: &mut Vec<AgentAction>) {
    egui::Frame::new()
        .fill(theme.surface)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(theme::space::RADIUS_L))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(width - 36.0);
            ui.horizontal(|ui| {
                icons::show(ui, Icon::Warning, 16.0, theme.yellow);
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("Agent not connected")
                        .font(theme::ui_medium(12.5))
                        .color(theme.text),
                );
            });
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(egui::RichText::new(msg).size(11.5).color(theme.text_dim))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
            ui.add_space(10.0);
            if style::small_button(ui, "Restart kernel", theme, true).clicked() {
                actions.push(AgentAction::Restart);
            }
        });
}

fn lightbox(ctx: &egui::Context, state: &mut AgentUi, theme: &Theme) {
    let Some(att) = state.lightbox.clone() else {
        return;
    };
    let close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let screen = ctx.content_rect();
    let mut clicked = false;
    egui::Area::new(egui::Id::unique("img-lightbox"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(200));
            if resp.clicked() {
                clicked = true;
            }
            if let Some(image) = &att.image {
                let tex = att.texture.clone().unwrap_or_else(|| {
                    ctx.load_texture(
                        format!("lb-{}", att.name),
                        egui::ColorImage::from_rgba_unmultiplied(
                            [image.width as usize, image.height as usize],
                            &image.rgba,
                        ),
                        egui::TextureOptions::LINEAR,
                    )
                });
                let max = egui::vec2(rect.width() * 0.8, rect.height() * 0.8);
                let scale = (max.x / image.width as f32)
                    .min(max.y / image.height as f32)
                    .min(1.0);
                let size = egui::vec2(image.width as f32 * scale, image.height as f32 * scale);
                let pos = rect.center() - size * 0.5;
                let img_rect = egui::Rect::from_min_size(pos, size);
                ui.painter().image(
                    tex.id(),
                    img_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().rect_stroke(
                    img_rect,
                    CornerRadius::same(8),
                    Stroke::new(1.0, theme.border_strong),
                    egui::StrokeKind::Inside,
                );
            }
        });
    if close || clicked {
        state.lightbox = None;
    }
}

/// Kilo prefixes fresh chats with a "· 2026-12-20T05:07:20" suffix. Strip it and
/// fall back to that timestamp when the title carries no words of its own.
pub fn session_label(title: &str) -> String {
    let (head, stamp) = match title.split_once('·') {
        Some((h, t)) => (h.trim(), Some(t.trim())),
        None => match title.split_once(" - ") {
            Some((h, t)) if t.len() >= 16 && t.get(4..5) == Some("-") => (h.trim(), Some(t.trim())),
            _ => (title.trim(), None),
        },
    };
    let generic = head.is_empty() || head.eq_ignore_ascii_case("new session");
    if !generic {
        return head.to_string();
    }
    match stamp.and_then(friendly_stamp) {
        Some(stamp) => stamp,
        None => "New session".to_string(),
    }
}

fn friendly_stamp(raw: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    if raw.len() < 16 {
        return None;
    }
    let month: usize = raw.get(5..7)?.parse().ok()?;
    let day: &str = raw.get(8..10)?;
    let clock = raw.get(11..16)?;
    let name = MONTHS.get(month.checked_sub(1)?)?;
    Some(format!("{name} {}, {clock}", day.trim_start_matches('0')))
}

pub fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// True when every non-empty line of a paste is an existing file (Explorer's
/// "Copy" arrives as one absolute path per line).
pub fn pasted_file_paths(text: &str) -> Option<Vec<std::path::PathBuf>> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let paths: Vec<std::path::PathBuf> = lines
        .iter()
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file())
        .collect();
    if paths.len() == lines.len() {
        Some(paths)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_paths_turn_into_attachments() {
        let dir = std::env::temp_dir();
        let path = dir.join("oxicode-paste-test.txt");
        std::fs::write(&path, "hello").unwrap();
        let text = format!("{}\n", path.display());
        let got = pasted_file_paths(&text).expect("existing file");
        assert_eq!(got.len(), 1);
        assert!(pasted_file_paths("just some words").is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn session_titles_lose_server_timestamps() {
        assert_eq!(
            session_label("Adding sandbase deepseek 1214 · 2026-12-19T13:35:12"),
            "Adding sandbase deepseek 1214"
        );
        assert_eq!(
            session_label("New session · 2026-12-19T13:35:12"),
            "Dec 19, 13:35"
        );
        assert_eq!(
            session_label("Greeting and light chat"),
            "Greeting and light chat"
        );
        assert_eq!(session_label(""), "New session");
    }

    #[test]
    fn an_image_file_becomes_pixels_not_text() {
        // A 4x4 red PNG on disk must arrive as an image attachment, not as a
        // "not a text file" error.
        let dir = std::env::temp_dir().join("oxicode-attach-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("shot.png");
        let rgba: Vec<u8> = (0..16).flat_map(|_| [255u8, 0, 0, 255]).collect();
        let png = crate::image_util::encode_png(4, 4, &rgba).expect("encode");
        std::fs::write(&path, png).expect("write png");

        let att = attachment_from_file(&path).expect("attachment");
        assert!(att.image.is_some(), "a PNG is an image");
        assert_eq!(att.name, "shot.png");
        let image = att.image.expect("image");
        assert_eq!((image.width, image.height), (4, 4));
        assert!(!image.png.is_empty(), "the agent gets PNG bytes");
        assert!(att.content.is_empty(), "no text is invented for an image");

        let text_path = dir.join("note.txt");
        std::fs::write(&text_path, "hello").expect("write text");
        let text = attachment_from_file(&text_path).expect("text attachment");
        assert!(text.image.is_none());
        assert_eq!(text.content, "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_names_read_like_sentences() {
        assert_eq!(upper_first("edit"), "Edit");
        assert_eq!(upper_first(""), "");
    }

    fn ready_agent() -> AgentData {
        AgentData {
            status: AgentStatus::Ready {
                version: "7.10.0".into(),
                cli: "kilo".into(),
            },
            connected: true,
            ..AgentData::default()
        }
    }

    #[test]
    fn signin_invite_requires_a_known_signed_out_idle_agent() {
        let mut data = ready_agent();
        assert!(
            !data.show_signin_invite(),
            "unknown account state must not invite sign-in"
        );

        data.account_known = true;
        assert!(
            data.show_signin_invite(),
            "ready, account checked, signed out, idle: invite shown"
        );

        data.sessions_loading = true;
        assert!(
            !data.show_signin_invite(),
            "session list still loading hides the invite"
        );
        data.sessions_loading = false;

        data.profile = Some(crate::agent::types::Profile {
            name: "Achi".into(),
            email: "achi@example.com".into(),
        });
        assert!(!data.show_signin_invite(), "signed in");

        let mut starting = ready_agent();
        starting.account_known = true;
        starting.status = AgentStatus::Starting;
        assert!(!starting.show_signin_invite(), "kernel starting");

        let mut offline = ready_agent();
        offline.account_known = true;
        offline.status = AgentStatus::Offline("No folder open".into());
        assert!(!offline.show_signin_invite(), "kernel offline");

        for phase in [
            crate::agent::types::SignInPhase::Starting,
            crate::agent::types::SignInPhase::Waiting,
            crate::agent::types::SignInPhase::Failed,
            crate::agent::types::SignInPhase::TimedOut,
            crate::agent::types::SignInPhase::Cancelled,
            crate::agent::types::SignInPhase::Succeeded,
        ] {
            let mut flow = ready_agent();
            flow.account_known = true;
            flow.signin.phase = phase;
            assert!(
                !flow.show_signin_invite(),
                "sign-in flow {phase:?} hides the invite"
            );
        }

        let mut signing_out = ready_agent();
        signing_out.account_known = true;
        signing_out.signout_pending = true;
        assert!(!signing_out.show_signin_invite(), "sign-out pending");

        let mut signout_failed = ready_agent();
        signout_failed.account_known = true;
        signout_failed.signout_error = Some("nope".into());
        assert!(!signout_failed.show_signin_invite(), "sign-out error");
    }
}
