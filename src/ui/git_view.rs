//! Source Control view, laid out like VS Code's: a branch switcher and remote
//! sync row, a commit box with a full-width commit button, collapsible
//! "Changes" and "Staged Changes" lists whose rows carry the file's type icon
//! and a status letter, and a recent-commit history list.

use egui::{pos2, vec2, Color32, CornerRadius, RichText, Sense, Ui};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::design;
use crate::file_icons;
use crate::git::{
    GhPrInfo, GitCommit, GitEntry, GitInfo, GitStatus, GraphRow, PrDraft, StashEntry,
};
use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use crate::ui::sidebar;

const ROW_H: f32 = 22.0;
const COMMIT_H: f32 = 36.0;

pub struct GitUi {
    pub status: GitStatus,
    pub info: GitInfo,
    pub message: String,
    pub focus_message: bool,
    pub last_refresh: Option<std::time::Instant>,
    pub changes_open: bool,
    pub staged_open: bool,
    pub history_open: bool,
    pub branch_menu_open: bool,
    pub new_branch: String,
    pub selected_commit: Option<String>,
    pub stashes_open: bool,
    pub stash_prompt_open: bool,
    pub stash_message: String,
    pub focus_stash_message: bool,
    pub confirm_drop: Option<usize>,
    /// Status of the AI commit-message draft shown under the commit box.
    pub commit_ai: AiState,
    #[doc(hidden)]
    pub commit_task: Option<AiTask>,
    #[doc(hidden)]
    pub pr_task: Option<AiTask>,
    /// The Push & Open PR dialog, when it is showing.
    pub pr_dialog: Option<PrDialog>,
}

impl Default for GitUi {
    fn default() -> Self {
        Self {
            status: GitStatus::default(),
            info: GitInfo::default(),
            message: String::new(),
            focus_message: false,
            last_refresh: None,
            changes_open: true,
            staged_open: true,
            history_open: true,
            branch_menu_open: false,
            new_branch: String::new(),
            selected_commit: None,
            stashes_open: true,
            stash_prompt_open: false,
            stash_message: String::new(),
            focus_stash_message: false,
            confirm_drop: None,
            commit_ai: AiState::Idle,
            commit_task: None,
            pr_task: None,
            pr_dialog: None,
        }
    }
}

pub struct GitOutcome {
    pub refresh: bool,
    pub stage_all: bool,
    pub unstage_all: bool,
    pub commit: bool,
    pub open: Option<String>,
    pub discard: Option<String>,
    pub diff: Option<String>,
    pub stage: Option<String>,
    pub unstage: Option<String>,
    pub checkout: Option<String>,
    pub create_branch: Option<String>,
    pub pull: bool,
    pub push: bool,
    pub stash_push: Option<String>,
    pub stash_apply: Option<usize>,
    pub stash_pop: Option<usize>,
    pub stash_drop: Option<usize>,
    pub generate_commit_message: bool,
    pub push_open_pr: bool,
    pub open_pull_requests: bool,
}

impl GitOutcome {
    fn new() -> Self {
        Self {
            refresh: false,
            stage_all: false,
            unstage_all: false,
            commit: false,
            open: None,
            discard: None,
            diff: None,
            stage: None,
            unstage: None,
            checkout: None,
            create_branch: None,
            pull: false,
            push: false,
            stash_push: None,
            stash_apply: None,
            stash_pop: None,
            stash_drop: None,
            generate_commit_message: false,
            push_open_pr: false,
            open_pull_requests: false,
        }
    }
}

/// Where the AI commit-message draft stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum AiState {
    #[default]
    Idle,
    Running,
    Error(String),
}

/// One-shot text assistant used for commit messages and pull request drafts.
pub trait Assistant: Send + Sync {
    fn ask(&self, prompt: &str) -> Result<String, String>;
}

/// The Kilo kernel: the same sign-in the agent panel and ghost text use.
pub struct KiloAssistant {
    pub model: Option<crate::config::ModelChoice>,
}

impl Assistant for KiloAssistant {
    fn ask(&self, prompt: &str) -> Result<String, String> {
        crate::agent::client::one_shot(prompt, self.model.as_ref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaskKind {
    CommitMessage,
    PrDraft,
}

/// A one-shot AI request running off the UI thread.
pub struct AiTask {
    kind: TaskKind,
    rx: Receiver<Result<String, String>>,
}

impl AiTask {
    fn spawn(kind: TaskKind, assistant: Arc<dyn Assistant>, prompt: String) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("oxicode-git-ai".into())
            .spawn(move || {
                let _ = tx.send(assistant.ask(&prompt));
            });
        if let Err(err) = spawned {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = tx.send(Err(format!("Could not start the AI request: {err}")));
            return Self { kind, rx };
        }
        Self { kind, rx }
    }

    fn try_take(&self) -> Option<Result<String, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Some(Err("The AI request stopped before replying.".into()))
            }
        }
    }
}

/// State of the Push & Open PR dialog: branch, base choice, editable draft and
/// the create/spinner/error lines.
#[derive(Clone, Debug, Default)]
pub struct PrDialog {
    pub branch: String,
    pub base: String,
    pub bases: Vec<String>,
    pub title: String,
    pub body: String,
    pub drafting: bool,
    pub creating: bool,
    /// True once the person typed into the title or description, so a late AI
    /// draft does not overwrite their edits.
    pub edited: bool,
    pub ai_note: Option<String>,
    pub error: Option<String>,
    pub focus_title: bool,
    /// Pull request that already exists for this branch, when the dialog was
    /// opened from a branch that has one.
    pub existing: Option<GhPrInfo>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrDialogOutcome {
    pub create: bool,
    pub close: bool,
}

impl GitUi {
    /// Ask the assistant for a commit message; the reply lands in
    /// `self.message` via [`GitUi::poll_ai`].
    pub fn start_commit_message(&mut self, assistant: Arc<dyn Assistant>, prompt: String) {
        self.commit_ai = AiState::Running;
        self.commit_task = Some(AiTask::spawn(TaskKind::CommitMessage, assistant, prompt));
    }

    /// Ask the assistant for a PR title and description for the open dialog.
    pub fn start_pr_draft(&mut self, assistant: Arc<dyn Assistant>, prompt: String) {
        if let Some(dialog) = self.pr_dialog.as_mut() {
            dialog.drafting = true;
            dialog.ai_note = None;
        }
        self.pr_task = Some(AiTask::spawn(TaskKind::PrDraft, assistant, prompt));
    }

    /// Open the PR dialog with a fallback draft (heuristic title and commit
    /// list) so the person can edit and create even without AI.
    pub fn open_pr_dialog(
        &mut self,
        branch: &str,
        bases: Vec<String>,
        draft: PrDraft,
    ) -> &mut PrDialog {
        let base = crate::git::pr_base_default(&bases);
        let mut dialog = PrDialog {
            branch: branch.to_string(),
            base,
            bases,
            title: draft.title,
            body: draft.body,
            drafting: false,
            creating: false,
            edited: false,
            ai_note: None,
            error: None,
            focus_title: true,
            existing: None,
        };
        if dialog.bases.is_empty() {
            dialog.bases.push(dialog.base.clone());
        }
        if !dialog.bases.iter().any(|b| b == &dialog.base) {
            dialog.bases.insert(0, dialog.base.clone());
        }
        self.pr_dialog = Some(dialog);
        self.pr_dialog.as_mut().expect("dialog was just set")
    }

    /// Collect finished AI work and fold it into the panel state. Returns true
    /// when something changed and the UI should repaint.
    pub fn poll_ai(&mut self) -> bool {
        let mut changed = false;
        if let Some(task) = self.commit_task.take() {
            match task.try_take() {
                Some(result) => {
                    changed = true;
                    match result {
                        Ok(raw) => {
                            let message = crate::git::clean_commit_message(&raw);
                            if message.is_empty() {
                                self.commit_ai = AiState::Error(
                                    "The model returned an empty commit message. Try again.".into(),
                                );
                            } else {
                                self.message = message;
                                self.commit_ai = AiState::Idle;
                            }
                        }
                        Err(err) => self.commit_ai = AiState::Error(err),
                    }
                }
                None => {
                    if task.kind == TaskKind::CommitMessage {
                        self.commit_task = Some(task);
                    }
                }
            }
        }
        if let Some(task) = self.pr_task.take() {
            match task.try_take() {
                Some(result) => {
                    changed = true;
                    if let Some(dialog) = self.pr_dialog.as_mut() {
                        dialog.drafting = false;
                        match result {
                            Ok(raw) => {
                                let draft = crate::git::parse_pr_draft(&raw);
                                if !dialog.edited {
                                    if !draft.title.is_empty() {
                                        dialog.title = draft.title;
                                    }
                                    if !draft.body.is_empty() {
                                        dialog.body = draft.body;
                                    }
                                }
                            }
                            Err(err) => {
                                dialog.ai_note = Some(format!(
                                    "AI draft unavailable: {err} Edit the title and description yourself."
                                ));
                            }
                        }
                    }
                }
                None => {
                    if task.kind == TaskKind::PrDraft {
                        self.pr_task = Some(task);
                    }
                }
            }
        }
        changed
    }

    /// True while any background AI or dialog work still needs frames.
    pub fn busy(&self) -> bool {
        self.commit_task.is_some()
            || self.pr_task.is_some()
            || self
                .pr_dialog
                .as_ref()
                .is_some_and(|d| d.drafting || d.creating)
    }
}

pub fn show(ui: &mut Ui, state: &mut GitUi, theme: &Theme) -> GitOutcome {
    let mut out = GitOutcome::new();

    if !state.status.repo {
        let body = match &state.status.error {
            Some(err) => err.clone(),
            None => "This folder is not a git repository. Open a folder that contains a .git directory to see changes here.".to_string(),
        };
        sidebar::empty(ui, &body, theme);
        return out;
    }
    let banner = state
        .status
        .error
        .clone()
        .or_else(|| state.info.error.clone());
    if let Some(err) = banner {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(sidebar::PAD);
            ui.label(RichText::new(err).size(11.0).color(theme.yellow));
        });
    }

    branch_bar(ui, state, theme, &mut out);
    remote_bar(ui, state, theme, &mut out);

    commit_box(ui, state, theme, &mut out);
    ui.add_space(space::S);

    let staged: Vec<GitEntry> = state
        .status
        .entries
        .iter()
        .filter(|e| e.staged())
        .cloned()
        .collect();
    let changed: Vec<GitEntry> = state
        .status
        .entries
        .iter()
        .filter(|e| e.work != ' ')
        .cloned()
        .collect();

    crate::ui::vscroll(ui, "git-changes")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            if changed.is_empty() && staged.is_empty() {
                sidebar::empty(ui, "No changes since the last commit", theme);
            } else {
                if !changed.is_empty() {
                    let toggle = sidebar::section_title_with_count(
                        ui,
                        "Changes",
                        changed.len(),
                        state.changes_open,
                        Some((Icon::Plus, "Stage all changes")),
                        theme,
                    );
                    if toggle.clicked {
                        state.changes_open = !state.changes_open;
                    }
                    if toggle.secondary {
                        out.stage_all = true;
                    }
                    if state.changes_open {
                        for entry in &changed {
                            entry_row(ui, entry, false, theme, &mut out);
                        }
                    }
                    if !staged.is_empty() {
                        ui.add_space(space::S);
                    }
                }

                if !staged.is_empty() {
                    let toggle = sidebar::section_title_with_count(
                        ui,
                        "Staged Changes",
                        staged.len(),
                        state.staged_open,
                        Some((Icon::Minus, "Unstage all changes")),
                        theme,
                    );
                    if toggle.clicked {
                        state.staged_open = !state.staged_open;
                    }
                    if toggle.secondary {
                        out.unstage_all = true;
                    }
                    if state.staged_open {
                        for entry in &staged {
                            entry_row(ui, entry, true, theme, &mut out);
                        }
                    }
                }
            }

            ui.add_space(space::S);
            history_section(
                ui,
                &state.info,
                &mut state.history_open,
                &mut state.selected_commit,
                theme,
            );

            let stashes = state.info.stashes.clone();
            ui.add_space(space::S);
            stashes_section(ui, &stashes, state, theme, &mut out);
        });
    out
}

/// Current branch as a clickable row; opening it lists local branches to switch
/// to and an inline field to create a new branch from HEAD.
fn branch_bar(ui: &mut Ui, state: &mut GitUi, theme: &Theme, out: &mut GitOutcome) {
    ui.add_space(space::S);
    let branch = state.status.branch.clone();
    let current = if branch.is_empty() || branch == "HEAD" {
        "HEAD".to_string()
    } else {
        branch.clone()
    };
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
        if resp.hovered() || state.branch_menu_open {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.wash(8));
        }
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                pos2(rect.left() + 10.0, rect.center().y),
                vec2(13.0, 13.0),
            ),
            Icon::GitBranch,
            theme.accent,
            1.2,
        );
        let name_x = rect.left() + 22.0;
        let room = (rect.right() - name_x - 20.0).max(20.0);
        ui.painter().text(
            pos2(name_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            design::ellipsize(&current, room, 6.4),
            theme::ui_medium(12.0),
            theme.text,
        );
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                pos2(rect.right() - 12.0, rect.center().y),
                vec2(11.0, 11.0),
            ),
            if state.branch_menu_open {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            theme.text_faint,
            1.0,
        );
        let resp = resp.on_hover_text("Switch branch");
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            state.branch_menu_open = !state.branch_menu_open;
        }
    });

    if !state.branch_menu_open {
        return;
    }

    let mut pick: Option<String> = None;
    for name in &state.info.branches {
        let is_current = *name == current;
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        if resp.hovered() || is_current {
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                theme.wash(if is_current { 10 } else { 6 }),
            );
        }
        let x = rect.left() + sidebar::PAD + 8.0;
        if is_current {
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(pos2(x + 5.0, rect.center().y), vec2(10.0, 10.0)),
                Icon::Check,
                theme.accent,
                1.2,
            );
        }
        let text_x = x + 16.0;
        let room = (rect.right() - text_x - sidebar::PAD).max(20.0);
        ui.painter().text(
            pos2(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            design::ellipsize(name, room, 6.2),
            theme::ui_font(11.5),
            if is_current {
                theme.text
            } else {
                theme.text_dim
            },
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            if is_current {
                state.branch_menu_open = false;
            } else {
                pick = Some(name.clone());
            }
        }
    }
    if let Some(name) = pick {
        out.checkout = Some(name);
        state.branch_menu_open = false;
    }

    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        let field_w = (width - 66.0).max(60.0);
        let edit = crate::ui::field(
            ui,
            field_w,
            &mut state.new_branch,
            crate::ui::Field::new("git-new-branch", 11.5, theme).hint("New branch from current"),
            theme,
        );
        let enter =
            edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.any());
        let clicked = crate::ui::secondary_button(ui, "Create", theme).clicked();
        if enter || clicked {
            let name = state.new_branch.trim().to_string();
            if name.is_empty() {
                edit.request_focus();
            } else {
                out.create_branch = Some(name);
            }
        }
    });
    ui.add_space(space::S);
}

/// Pull / Push buttons and, once a branch tracks an upstream, how far it has
/// drifted from it.
fn remote_bar(ui: &mut Ui, state: &GitUi, theme: &Theme, out: &mut GitOutcome) {
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        if crate::ui::secondary_button_icon(ui, "Pull", Icon::ArrowDown, theme)
            .on_hover_text("Pull from remote")
            .clicked()
        {
            out.pull = true;
        }
        ui.add_space(space::S);
        if crate::ui::secondary_button_icon(ui, "Push", Icon::ArrowUp, theme)
            .on_hover_text("Push to remote")
            .clicked()
        {
            out.push = true;
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        if crate::ui::secondary_button_icon(ui, "Push & Open PR", Icon::Sparkle, theme)
            .on_hover_text("Push this branch, then draft and open a pull request")
            .clicked()
        {
            out.push_open_pr = true;
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        if crate::ui::secondary_button(ui, "Open Pull Requests", theme)
            .on_hover_text("Open the pull request for this branch in the browser")
            .clicked()
        {
            out.open_pull_requests = true;
        }
    });
    if let Some(upstream) = state.info.upstream.clone() {
        let summary = sync_summary(&upstream, state.info.ahead, state.info.behind);
        ui.horizontal(|ui| {
            ui.add_space(sidebar::PAD);
            let width = (ui.available_width() - sidebar::PAD).max(40.0);
            ui.painter().text(
                pos2(ui.cursor().left(), ui.cursor().top() + 6.0),
                egui::Align2::LEFT_TOP,
                design::ellipsize(&summary, width, 5.8),
                theme::ui_font(10.5),
                if state.info.ahead > 0 || state.info.behind > 0 {
                    theme.yellow
                } else {
                    theme.text_faint
                },
            );
            ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
        });
    }
}

fn sync_summary(upstream: &str, ahead: usize, behind: usize) -> String {
    let state = match (ahead, behind) {
        (0, 0) => "up to date".to_string(),
        (a, 0) => format!("{a} ahead"),
        (0, b) => format!("{b} behind"),
        (a, b) => format!("{a} ahead, {b} behind"),
    };
    format!("{state} · {upstream}")
}

/// Recent commits drawn as a lane graph: each row carries its node, the lanes
/// running beside it, ref badges and the usual hash, subject and author line.
fn history_section(
    ui: &mut Ui,
    info: &GitInfo,
    history_open: &mut bool,
    selected_commit: &mut Option<String>,
    theme: &Theme,
) {
    let count = info.commits.len();
    let toggle =
        sidebar::section_title_with_count(ui, "Commits", count, *history_open, None, theme);
    if toggle.clicked {
        *history_open = !*history_open;
    }
    if !*history_open {
        return;
    }
    if count == 0 {
        sidebar::empty_near(ui, "No commits yet", theme);
        return;
    }
    let rows = crate::git::graph_rows(&info.commits);
    let max_lanes = rows.iter().map(|r| r.lanes).max().unwrap_or(1).clamp(1, 4);
    let graph_w = max_lanes as f32 * 9.0 + 4.0;
    let mut picked: Option<String> = None;
    for (commit, row) in info.commits.iter().zip(rows.iter()) {
        let selected = selected_commit.as_deref() == Some(commit.hash.as_str());
        if commit_row(ui, commit, row, graph_w, selected, theme) {
            picked = Some(if selected {
                String::new()
            } else {
                commit.hash.clone()
            });
        }
    }
    if let Some(hash) = picked {
        *selected_commit = if hash.is_empty() { None } else { Some(hash) };
    }
}

fn lane_color(lane: usize, theme: &Theme) -> Color32 {
    match lane % 4 {
        0 => theme.accent,
        1 => theme.syn_type,
        2 => theme.green,
        _ => theme.yellow,
    }
}

fn commit_row(
    ui: &mut Ui,
    commit: &GitCommit,
    graph: &GraphRow,
    graph_w: f32,
    selected: bool,
    theme: &Theme,
) -> bool {
    let has_refs = !commit.refs.is_empty();
    let row_h = if has_refs { COMMIT_H + 15.0 } else { COMMIT_H };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(14));
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }

    // Graph lanes: vertical pass-throughs, joins into this commit and the node.
    let gx = |lane: usize| rect.left() + sidebar::PAD + 3.0 + lane as f32 * 9.0;
    let node_y = rect.top() + 12.0;
    for &lane in &graph.lines {
        let x = gx(lane);
        ui.painter().line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            egui::Stroke::new(1.2, lane_color(lane, theme).gamma_multiply(0.55)),
        );
    }
    let node_x = gx(graph.lane);
    if graph.continues {
        ui.painter().line_segment(
            [pos2(node_x, node_y + 3.0), pos2(node_x, rect.bottom())],
            egui::Stroke::new(1.2, lane_color(graph.lane, theme).gamma_multiply(0.55)),
        );
    }
    for &lane in &graph.joins {
        let x = gx(lane);
        ui.painter().line_segment(
            [pos2(node_x, node_y), pos2(x, rect.top() + 22.0)],
            egui::Stroke::new(1.2, lane_color(lane, theme).gamma_multiply(0.7)),
        );
        ui.painter().line_segment(
            [pos2(x, rect.top() + 22.0), pos2(x, rect.bottom())],
            egui::Stroke::new(1.2, lane_color(lane, theme).gamma_multiply(0.55)),
        );
    }
    ui.painter()
        .circle_filled(pos2(node_x, node_y), 3.2, lane_color(graph.lane, theme));
    if selected {
        ui.painter().circle_stroke(
            pos2(node_x, node_y),
            4.8,
            egui::Stroke::new(1.0, theme.text),
        );
    }

    let left = rect.left() + sidebar::PAD + graph_w + 4.0;
    let hash_w = 6.3 * commit.hash.chars().count() as f32;
    ui.painter().text(
        pos2(left, rect.top() + 12.0),
        egui::Align2::LEFT_CENTER,
        &commit.hash,
        theme::mono_font(10.5),
        theme.accent,
    );
    let subject_x = left + hash_w + 8.0;
    let room = (rect.right() - subject_x - sidebar::PAD).max(20.0);
    ui.painter().text(
        pos2(subject_x, rect.top() + 12.0),
        egui::Align2::LEFT_CENTER,
        design::ellipsize(&commit.subject, room, 6.0),
        theme::ui_font(11.5),
        theme.text_dim,
    );
    let meta = format!("{} · {}", commit.author, commit.when);
    let meta_room = (rect.right() - left - sidebar::PAD).max(20.0);
    ui.painter().text(
        pos2(left, rect.top() + 26.0),
        egui::Align2::LEFT_CENTER,
        design::ellipsize(&meta, meta_room, 5.6),
        theme::ui_font(10.0),
        theme.text_faint,
    );
    if has_refs {
        paint_refs(ui, commit, rect, left, rect.top() + 41.0, theme);
    }
    let mut tooltip = format!(
        "{}\n{} · {} · {}",
        commit.subject, commit.hash, commit.author, commit.when
    );
    if !commit.refs.is_empty() {
        tooltip.push_str(&format!("\nrefs: {}", commit.refs.join(", ")));
    }
    if commit.parents.len() > 1 {
        tooltip.push_str(&format!("\nmerge of {} parents", commit.parents.len()));
    }
    let resp = resp.on_hover_text(tooltip);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Paints compact branch/tag badges on the right of a commit's meta line.
fn paint_refs(ui: &mut Ui, commit: &GitCommit, rect: egui::Rect, left: f32, y: f32, theme: &Theme) {
    let mut x = left;
    let chip_h = 13.0;
    for raw in &commit.refs {
        let (label, color) = ref_badge(raw, theme);
        let text = design::ellipsize(&label, 86.0, 5.3);
        let w = 5.3 * text.chars().count() as f32 + 10.0;
        if x + w > rect.right() - sidebar::PAD {
            break;
        }
        let chip = egui::Rect::from_min_size(pos2(x, y - chip_h * 0.5), vec2(w, chip_h));
        ui.painter()
            .rect_filled(chip, CornerRadius::same(3), color.gamma_multiply(0.18));
        ui.painter().rect_stroke(
            chip,
            CornerRadius::same(3),
            egui::Stroke::new(1.0, color.gamma_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            chip.center(),
            egui::Align2::CENTER_CENTER,
            text,
            theme::ui_medium(9.5),
            color,
        );
        x += w + 4.0;
    }
}

fn ref_badge(raw: &str, theme: &Theme) -> (String, Color32) {
    if let Some(branch) = raw.strip_prefix("HEAD -> ") {
        return (branch.to_string(), theme.accent);
    }
    if let Some(tag) = raw.strip_prefix("tag: ") {
        return (tag.to_string(), theme.yellow);
    }
    if raw == "HEAD" {
        return ("HEAD".to_string(), theme.accent);
    }
    if raw.contains('/') {
        return (raw.to_string(), theme.syn_type);
    }
    (raw.to_string(), theme.green)
}

/// Stash stack: Save Stash opens an inline message field; each entry can be
/// applied, popped or dropped (with an inline confirmation) from its row.
fn stashes_section(
    ui: &mut Ui,
    stashes: &[StashEntry],
    state: &mut GitUi,
    theme: &Theme,
    out: &mut GitOutcome,
) {
    let toggle = sidebar::section_title_with_count(
        ui,
        "Stashes",
        stashes.len(),
        state.stashes_open,
        None,
        theme,
    );
    if toggle.clicked {
        state.stashes_open = !state.stashes_open;
    }
    if !state.stashes_open {
        return;
    }

    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        if crate::ui::secondary_button(ui, "Save Stash", theme).clicked() {
            state.stash_prompt_open = true;
            state.focus_stash_message = true;
        }
    });
    if state.stash_prompt_open {
        ui.horizontal(|ui| {
            ui.add_space(sidebar::PAD);
            let width = (ui.available_width() - sidebar::PAD - 52.0).max(60.0);
            let edit = crate::ui::field(
                ui,
                width,
                &mut state.stash_message,
                crate::ui::Field::new("git-stash-message", 11.5, theme).hint("Stash message"),
                theme,
            );
            if state.focus_stash_message {
                edit.request_focus();
                state.focus_stash_message = false;
            }
            let enter = edit.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.any());
            let clicked = crate::ui::secondary_button(ui, "Save", theme).clicked();
            if enter || clicked {
                out.stash_push = Some(state.stash_message.trim().to_string());
                state.stash_prompt_open = false;
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(sidebar::PAD);
            if crate::ui::ghost_button(ui, "Cancel", theme).clicked() {
                state.stash_prompt_open = false;
                state.stash_message.clear();
            }
        });
    }

    if stashes.is_empty() {
        sidebar::empty_near(ui, "No stashes", theme);
        return;
    }
    for entry in stashes {
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
        }
        let x = rect.left() + sidebar::PAD + 4.0;
        let selector = &entry.selector;
        let sel_w = 6.1 * selector.chars().count() as f32;
        ui.painter().text(
            pos2(x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            selector,
            theme::mono_font(10.0),
            theme.accent,
        );
        let msg_x = x + sel_w + 6.0;
        let room = (rect.right() - msg_x - sidebar::PAD).max(20.0);
        ui.painter().text(
            pos2(msg_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            design::ellipsize(&entry.message, room, 5.8),
            theme::ui_font(11.0),
            theme.text_dim,
        );
        let resp = resp.on_hover_text(entry.display());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        ui.horizontal(|ui| {
            ui.add_space(sidebar::PAD);
            if crate::ui::secondary_button(ui, "Apply", theme)
                .on_hover_text("Re-apply this stash and keep it in the list")
                .clicked()
            {
                out.stash_apply = Some(entry.index);
            }
            if crate::ui::secondary_button(ui, "Pop", theme)
                .on_hover_text("Apply this stash and remove it from the list")
                .clicked()
            {
                out.stash_pop = Some(entry.index);
            }
            if crate::ui::secondary_button(ui, "Drop", theme)
                .on_hover_text("Delete this stash entry")
                .clicked()
            {
                state.confirm_drop = Some(entry.index);
            }
        });
        if state.confirm_drop == Some(entry.index) {
            ui.horizontal(|ui| {
                ui.add_space(sidebar::PAD);
                ui.label(
                    RichText::new(format!("Drop {}?", entry.selector))
                        .size(11.0)
                        .color(theme.yellow),
                );
                if crate::ui::secondary_button(ui, "Drop", theme).clicked() {
                    out.stash_drop = Some(entry.index);
                    state.confirm_drop = None;
                }
                if crate::ui::ghost_button(ui, "Cancel", theme).clicked() {
                    state.confirm_drop = None;
                }
            });
        }
        ui.add_space(2.0);
    }
}

/// The commit message field with its full-width commit button.
fn commit_box(ui: &mut Ui, state: &mut GitUi, theme: &Theme, out: &mut GitOutcome) {
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        let edit = ui.add(
            egui::TextEdit::multiline(&mut state.message)
                .id_salt("git-commit-message")
                .hint_text(
                    RichText::new("Commit message")
                        .size(11.5)
                        .color(theme.text_faint),
                )
                .desired_width(width)
                .desired_rows(2)
                .margin(vec2(space::S, 4.0)),
        );
        if state.focus_message {
            edit.request_focus();
            state.focus_message = false;
        }
        if edit.has_focus()
            && ui.input(|i| {
                i.key_pressed(egui::Key::Enter) && (i.modifiers.command || i.modifiers.ctrl)
            })
        {
            out.commit = true;
        }
    });
    ui.add_space(6.0);

    let mut commit = false;
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        commit = primary_button(ui, "Commit", width, theme);
    });
    if commit {
        out.commit = true;
    }

    ui.add_space(4.0);
    let running = state.commit_ai == AiState::Running;
    let label = if running {
        "Generating…"
    } else {
        "Generate Commit Message"
    };
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let resp = crate::ui::secondary_button_icon(ui, label, Icon::Sparkle, theme).on_hover_text(
            "Ask the AI to draft a conventional commit message from the staged diff",
        );
        if resp.clicked() && !running {
            out.generate_commit_message = true;
        }
        if running {
            ui.spinner();
        }
    });
    if let AiState::Error(err) = &state.commit_ai {
        let err = err.clone();
        ui.horizontal_wrapped(|ui| {
            ui.add_space(sidebar::PAD);
            ui.label(RichText::new(err).size(10.5).color(theme.red));
        });
    }
}

/// Filled accent button used for the commit action.
fn primary_button(ui: &mut Ui, label: &str, width: f32, theme: &Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
    let hot = resp.hovered();
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(space::RADIUS_S),
        if hot {
            theme.accent.gamma_multiply(1.1)
        } else {
            theme.accent
        },
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        theme::ui_medium(11.5),
        theme::on_accent(theme.accent),
    );
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// One changed file: type icon, name, and status letter.
fn entry_row(ui: &mut Ui, entry: &GitEntry, staged: bool, theme: &Theme, out: &mut GitOutcome) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    let x = rect.left() + sidebar::PAD + 6.0;
    let icon = file_icons::for_path(std::path::Path::new(&entry.path));
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(13.0, 13.0)),
        icon.icon,
        icon.color,
        1.1,
    );
    let name = entry.path.rsplit('/').next().unwrap_or(entry.path.as_str());
    let dir = entry
        .path
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or_default();
    let text_x = x + 18.0;
    let name_w = 6.2 * name.chars().count() as f32;
    let avail = (rect.right() - text_x - 26.0).max(24.0);
    ui.painter().text(
        pos2(text_x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        design::ellipsize(name, avail, 6.2),
        theme::ui_font(12.0),
        theme.text_dim,
    );
    if !dir.is_empty() {
        let dir_x = text_x + name_w + 6.0;
        let room = (rect.right() - dir_x - 26.0).max(0.0);
        if room > 14.0 {
            ui.painter().text(
                pos2(dir_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                design::ellipsize(dir, room, 6.0),
                theme::ui_font(11.0),
                theme.text_disabled,
            );
        }
    }

    let (letter, color) = status_badge(entry, staged, theme);
    ui.painter().text(
        pos2(rect.right() - sidebar::PAD, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        letter,
        theme::mono_font(10.0),
        color,
    );

    let resp = resp.on_hover_text(&entry.path);
    if resp.clicked() {
        out.open = Some(entry.path.clone());
    }
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        sidebar::style_menu(ui, theme);
        if ui.button("Open File").clicked() {
            out.open = Some(entry.path.clone());
            ui.close();
        }
        if ui.button("Open Changes").clicked() {
            out.diff = Some(entry.path.clone());
            ui.close();
        }
        ui.separator();
        if staged {
            if ui.button("Unstage").clicked() {
                out.unstage = Some(entry.path.clone());
                ui.close();
            }
        } else if ui.button("Stage").clicked() {
            out.stage = Some(entry.path.clone());
            ui.close();
        }
        ui.separator();
        if ui.button("Discard Changes…").clicked() {
            out.discard = Some(entry.path.clone());
            ui.close();
        }
    });
}

// ---------------------------------------------------------------------------
// Hunk-aware diff viewer modal
// ---------------------------------------------------------------------------

/// Cached parse of the open file's diffs plus the pending revert confirmation
/// and the last action's notice.
#[derive(Default)]
pub struct DiffUi {
    loaded: Option<(String, String)>,
    pub unstaged: crate::git::ParsedDiff,
    pub staged: crate::git::ParsedDiff,
    /// `(staged, hunk index)` waiting for the Revert confirmation.
    pub pending_revert: Option<(bool, usize)>,
    /// Last action's message and whether it is an error.
    pub notice: Option<(String, bool)>,
}

impl DiffUi {
    fn sync(&mut self, root: &std::path::Path, path: &str, text: &str) {
        let key = (path.to_string(), text.to_string());
        if self.loaded.as_ref() == Some(&key) {
            return;
        }
        self.loaded = Some(key);
        self.unstaged =
            crate::git::unstaged_diff(root, path).unwrap_or_else(|err| crate::git::ParsedDiff {
                header: format!("Could not read diff: {err}"),
                ..Default::default()
            });
        self.staged =
            crate::git::staged_diff(root, path).unwrap_or_else(|err| crate::git::ParsedDiff {
                header: format!("Could not read staged diff: {err}"),
                ..Default::default()
            });
        self.pending_revert = None;
    }
}

#[derive(Default)]
pub struct DiffOutcome {
    pub close: bool,
    /// The path whose working tree or index changed, so the app can refresh
    /// Git status and reload a clean open tab.
    pub changed_path: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HunkOp {
    Stage,
    Unstage,
    Revert,
}

enum DiffClick {
    StageHunk,
    UnstageHunk,
    AskRevert,
    ConfirmRevert,
    CancelRevert,
}

/// Diff viewer modal: every unstaged hunk gets Stage Hunk / Revert Hunk and
/// every staged hunk gets Unstage Hunk. Reverting asks for confirmation in
/// place before touching the working tree.
pub fn diff_modal(
    ctx: &egui::Context,
    diff_view: &mut Option<(String, String)>,
    state: &mut DiffUi,
    root: Option<&std::path::Path>,
    theme: &Theme,
) -> DiffOutcome {
    let mut out = DiffOutcome::default();
    let Some((path, text)) = diff_view.clone() else {
        return out;
    };
    let Some(root) = root else {
        return out;
    };
    state.sync(root, &path, &text);

    let screen = ctx.content_rect();
    let width = 820.0f32.min(screen.width() - 60.0);
    let height = (screen.height() - 120.0).min(620.0);
    let mut close = false;
    let mut op: Option<(HunkOp, crate::git::Hunk)> = None;

    egui::Area::new(egui::Id::unique("diff-scrim"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.left_top())
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if resp.clicked() {
                close = true;
            }
        });

    let unstaged = state.unstaged.clone();
    let staged = state.staged.clone();
    let pending = state.pending_revert;
    let notice = state.notice.clone();
    let changed_lines = unstaged
        .hunks
        .iter()
        .chain(staged.hunks.iter())
        .map(|h| h.lines.len())
        .sum::<usize>();

    egui::Area::new(egui::Id::unique("diff-modal"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(
            screen.center().x - width / 2.0,
            (screen.center().y - height / 2.0).max(screen.top() + 30.0),
        ))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.panel)
                .stroke(egui::Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(space::RADIUS_L))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 16],
                    blur: 40,
                    spread: 0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.add_space(space::M);
                        ui.label(
                            RichText::new("Diff")
                                .size(11.0)
                                .color(theme.text_faint)
                                .extra_letter_spacing(0.6),
                        );
                        ui.label(RichText::new(&path).size(11.5).color(theme.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(space::S);
                            if crate::ui::icon_button(ui, Icon::Close, 22.0, "Close", theme).clicked()
                            {
                                close = true;
                            }
                            ui.label(
                                RichText::new(format!("{changed_lines} diff lines"))
                                    .size(10.0)
                                    .color(theme.text_disabled),
                            );
                        });
                    });
                    crate::ui::hline(ui, theme);
                    if let Some((message, is_error)) = &notice {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(space::M);
                            ui.label(
                                RichText::new(message)
                                    .size(11.0)
                                    .color(if *is_error { theme.red } else { theme.green }),
                            );
                        });
                    }
                    crate::ui::vscroll(ui, "diff-body")
                        .max_height(height - 42.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(width - 2.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let mut any = false;
                            for (is_staged, parsed, title) in [
                                (false, &unstaged, "Unstaged Changes"),
                                (true, &staged, "Staged Changes"),
                            ] {
                                if parsed.binary {
                                    any = true;
                                    crate::ui::section_label(ui, title, theme);
                                    diff_message_row(
                                        ui,
                                        "Binary file — hunk actions are not available. Stage or unstage the whole file from the Changes list.",
                                        theme,
                                    );
                                    continue;
                                }
                                if parsed.hunks.is_empty() {
                                    continue;
                                }
                                any = true;
                                crate::ui::section_label(ui, title, theme);
                                for (hi, hunk) in parsed.hunks.iter().enumerate() {
                                    if let Some(click) = hunk_header_row(ui, hunk, is_staged, theme)
                                    {
                                        match click {
                                            DiffClick::StageHunk => {
                                                op = Some((HunkOp::Stage, hunk.clone()))
                                            }
                                            DiffClick::UnstageHunk => {
                                                op = Some((HunkOp::Unstage, hunk.clone()))
                                            }
                                            DiffClick::AskRevert => {
                                                state.pending_revert = Some((is_staged, hi))
                                            }
                                            _ => {}
                                        }
                                    }
                                    for line in &hunk.lines {
                                        diff_line_row(ui, line, theme);
                                    }
                                    if pending == Some((is_staged, hi)) {
                                        if let Some(click) = revert_confirm_row(ui, theme) {
                                            match click {
                                                DiffClick::ConfirmRevert => {
                                                    op = Some((HunkOp::Revert, hunk.clone()));
                                                    state.pending_revert = None;
                                                }
                                                DiffClick::CancelRevert => {
                                                    state.pending_revert = None;
                                                }
                                                _ => {}
                                            }
                                        }
                                    }
                                    ui.add_space(space::S);
                                }
                            }
                            if !any {
                                ui.add_space(space::L);
                                diff_message_row(ui, "No remaining changes for this file.", theme);
                                ui.add_space(space::L);
                            }
                        });
                });
        });

    if let Some((kind, hunk)) = op {
        let result = match kind {
            HunkOp::Stage => crate::git::stage_hunk(root, &path, &hunk),
            HunkOp::Unstage => crate::git::unstage_hunk(root, &path, &hunk),
            HunkOp::Revert => crate::git::revert_hunk(root, &path, &hunk),
        };
        match result {
            Ok(()) => {
                let label = match kind {
                    HunkOp::Stage => "Staged hunk",
                    HunkOp::Unstage => "Unstaged hunk",
                    HunkOp::Revert => "Reverted hunk",
                };
                state.notice = Some((label.to_string(), false));
                state.pending_revert = None;
                out.changed_path = Some(path.clone());
                let fresh = crate::git::combined_diff(root, &path).unwrap_or_default();
                *diff_view = Some((path.clone(), fresh));
                state.loaded = None;
            }
            Err(err) => {
                state.notice = Some((err, true));
                state.pending_revert = None;
            }
        }
    }
    if close {
        out.close = true;
    } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if state.pending_revert.is_some() {
            state.pending_revert = None;
        } else {
            out.close = true;
        }
    }
    out
}

fn diff_message_row(ui: &mut Ui, message: &str, theme: &Theme) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(space::M);
        ui.label(RichText::new(message).size(11.0).color(theme.text_dim));
    });
    ui.add_space(space::S);
}

fn hunk_header_row(
    ui: &mut Ui,
    hunk: &crate::git::Hunk,
    staged: bool,
    theme: &Theme,
) -> Option<DiffClick> {
    let mut click = None;
    ui.horizontal(|ui| {
        ui.add_space(space::M);
        let label = format!("{}  +{} -{}", hunk.label(), hunk.added(), hunk.removed());
        ui.add(
            egui::Label::new(
                RichText::new(label)
                    .font(theme::mono_font(10.5))
                    .color(theme.accent),
            )
            .truncate(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(space::S);
            if staged {
                if crate::ui::secondary_button(ui, "Unstage Hunk", theme).clicked() {
                    click = Some(DiffClick::UnstageHunk);
                }
            } else {
                if crate::ui::secondary_button(ui, "Revert Hunk", theme).clicked() {
                    click = Some(DiffClick::AskRevert);
                }
                if crate::ui::secondary_button(ui, "Stage Hunk", theme).clicked() {
                    click = Some(DiffClick::StageHunk);
                }
            }
        });
    });
    click
}

fn revert_confirm_row(ui: &mut Ui, theme: &Theme) -> Option<DiffClick> {
    let mut click = None;
    ui.horizontal(|ui| {
        ui.add_space(space::M);
        ui.label(
            RichText::new("Revert this hunk? Working-tree changes in it will be lost.")
                .size(11.0)
                .color(theme.yellow),
        );
        if crate::ui::secondary_button(ui, "Revert", theme).clicked() {
            click = Some(DiffClick::ConfirmRevert);
        }
        if crate::ui::ghost_button(ui, "Cancel", theme).clicked() {
            click = Some(DiffClick::CancelRevert);
        }
    });
    click
}

fn diff_line_row(ui: &mut Ui, line: &str, theme: &Theme) {
    let added = line.starts_with('+') && !line.starts_with("+++");
    let removed = line.starts_with('-') && !line.starts_with("---");
    let color = if line.starts_with("+++") || line.starts_with("---") {
        theme.text_faint
    } else if added {
        theme.green
    } else if removed {
        theme.red
    } else if line.starts_with("@@") {
        theme.accent
    } else if line.starts_with('\\') {
        theme.text_faint
    } else {
        theme.text_dim
    };
    let bg = if added {
        Color32::from_rgba_unmultiplied(0x30, 0xd1, 0x58, 16)
    } else if removed {
        Color32::from_rgba_unmultiplied(0xf4, 0x45, 0x3a, 16)
    } else {
        Color32::TRANSPARENT
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover());
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 0.0, bg);
    }
    ui.painter().text(
        pos2(rect.left() + space::M, rect.center().y),
        egui::Align2::LEFT_CENTER,
        line,
        theme::mono_font(11.0),
        color,
    );
}

fn status_badge(entry: &GitEntry, staged: bool, theme: &Theme) -> (String, Color32) {
    let code = if staged { entry.index } else { entry.work };
    let (letter, color) = match code {
        'A' => ("A", theme.green),
        'D' => ("D", theme.red),
        'R' => ("R", theme.syn_type),
        'M' => ("M", theme.yellow),
        '?' => ("U", theme.green),
        '!' => ("!", theme.red),
        'C' => ("C", theme.syn_type),
        'U' => ("!", theme.red),
        other => (
            "M",
            if other == ' ' {
                theme.text_faint
            } else {
                theme.yellow
            },
        ),
    };
    (letter.to_string(), color)
}

// ---------------------------------------------------------------------------
// Push & Open PR dialog
// ---------------------------------------------------------------------------

/// Modal that shows the drafted pull request title/description with a base
/// branch picker before `gh pr create` runs.
pub fn pr_dialog(ctx: &egui::Context, state: &mut GitUi, theme: &Theme) -> PrDialogOutcome {
    let mut out = PrDialogOutcome::default();
    if state.pr_dialog.is_none() {
        return out;
    }
    let screen = ctx.content_rect();
    let width = 620.0f32.min((screen.width() - 48.0).max(300.0));
    let body_rows = ((screen.height() - 360.0) / 18.0).clamp(4.0, 9.0) as usize;

    egui::Area::new(egui::Id::unique("pr-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(screen.left_top())
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if resp.clicked() {
                out.close = true;
            }
        });

    let mut create_clicked = false;
    let busy;
    {
        let Some(dialog) = state.pr_dialog.as_mut() else {
            return out;
        };
        busy = dialog.drafting || dialog.creating;
        let inner_w = width - space::M * 2.0;
        egui::Area::new(egui::Id::unique("pr-modal"))
            .order(crate::ui::MODAL_ORDER)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme.panel)
                    .stroke(egui::Stroke::new(1.0, theme.border_strong))
                    .corner_radius(CornerRadius::same(space::RADIUS_L))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 16],
                        blur: 40,
                        spread: 0,
                        color: Color32::from_black_alpha(120),
                    })
                    .inner_margin(space::M)
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("OPEN PULL REQUEST")
                                    .size(11.0)
                                    .color(theme.text_faint)
                                    .extra_letter_spacing(0.6),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::ui::icon_button(ui, Icon::Close, 22.0, "Close", theme)
                                        .clicked()
                                    {
                                        out.close = true;
                                    }
                                },
                            );
                        });
                        crate::ui::hline(ui, theme);
                        ui.add_space(space::S);

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Branch").size(11.0).color(theme.text_faint));
                            ui.label(
                                RichText::new(design::ellipsize(
                                    &dialog.branch,
                                    inner_w * 0.45,
                                    6.4,
                                ))
                                .font(theme::mono_font(11.5))
                                .color(theme.accent),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    egui::ComboBox::from_id_salt("pr-base-select")
                                        .selected_text(
                                            RichText::new(&dialog.base)
                                                .size(11.5)
                                                .color(theme.text),
                                        )
                                        .width(150.0)
                                        .show_ui(ui, |ui| {
                                            for base in &dialog.bases {
                                                ui.selectable_value(
                                                    &mut dialog.base,
                                                    base.clone(),
                                                    base,
                                                );
                                            }
                                        });
                                    ui.label(
                                        RichText::new("Base").size(11.0).color(theme.text_faint),
                                    );
                                },
                            );
                        });
                        ui.add_space(space::S);

                        ui.label(RichText::new("Title").size(11.0).color(theme.text_faint));
                        let title_edit = crate::ui::field(
                            ui,
                            inner_w,
                            &mut dialog.title,
                            crate::ui::Field::new("pr-title", 12.0, theme)
                                .hint("Pull request title"),
                            theme,
                        );
                        if dialog.focus_title {
                            title_edit.request_focus();
                            dialog.focus_title = false;
                        }
                        if title_edit.changed() {
                            dialog.edited = true;
                        }
                        ui.add_space(space::S);

                        ui.label(
                            RichText::new("Description")
                                .size(11.0)
                                .color(theme.text_faint),
                        );
                        let body_edit = ui.add(
                            egui::TextEdit::multiline(&mut dialog.body)
                                .id_salt("pr-body")
                                .hint_text(
                                    RichText::new("Describe the change")
                                        .size(12.0)
                                        .color(theme.text_faint),
                                )
                                .desired_width(inner_w)
                                .desired_rows(body_rows)
                                .margin(vec2(space::S, 5.0)),
                        );
                        if body_edit.changed() {
                            dialog.edited = true;
                        }

                        if dialog.drafting {
                            ui.add_space(space::XS);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("Drafting title and description with AI…")
                                        .size(11.0)
                                        .color(theme.text_dim),
                                );
                            });
                        }
                        if let Some(note) = &dialog.ai_note {
                            ui.add_space(space::XS);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(note).size(11.0).color(theme.yellow));
                            });
                        }
                        if let Some(err) = &dialog.error {
                            ui.add_space(space::XS);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(err).size(11.0).color(theme.red));
                            });
                        }

                        ui.add_space(space::M);
                        ui.horizontal(|ui| {
                            let label = if dialog.creating {
                                "Creating…"
                            } else {
                                "Create Pull Request"
                            };
                            let ready = !dialog.creating && !dialog.title.trim().is_empty();
                            let resp = crate::ui::primary_button(ui, label, None, theme);
                            if resp.clicked() && ready {
                                create_clicked = true;
                            }
                            if dialog.creating {
                                ui.spinner();
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if crate::ui::ghost_button(ui, "Cancel", theme).clicked()
                                        && !dialog.creating
                                    {
                                        out.close = true;
                                    }
                                },
                            );
                        });
                    });
            });
    }
    if busy {
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }
    if create_clicked {
        out.create = true;
    }
    if out.create {
        out.close = false;
    }
    if !out.close
        && !state.pr_dialog.as_ref().is_some_and(|d| d.creating)
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        out.close = true;
    }
    out
}
