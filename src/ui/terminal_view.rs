use egui::{pos2, vec2, Align, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2};

use crate::icons::{self, Icon};
use crate::terminal::{Analysis, CommandDecoration, CommandStatus, PromptStep, Terminal};
use crate::theme::{self, space, Theme};

/// A task running in (or finished in) a terminal tab: its Problems from
/// output scanning, counts and exit code.
#[derive(Clone, Debug)]
pub struct TaskState {
    pub label: String,
    pub source: String,
    pub workspace: std::path::PathBuf,
    pub diagnostics: Vec<crate::diagnostics::Diagnostic>,
    pub errors: usize,
    pub warnings: usize,
    pub exit_code: Option<i32>,
    pub finished: bool,
    scanned_rev: u64,
}

impl TaskState {
    pub fn new(label: &str, source: &str, workspace: &std::path::Path) -> Self {
        Self {
            label: label.to_string(),
            source: source.to_string(),
            workspace: workspace.to_path_buf(),
            diagnostics: Vec::new(),
            errors: 0,
            warnings: 0,
            exit_code: None,
            finished: false,
            scanned_rev: u64::MAX,
        }
    }
}

/// One terminal session: its process, its scrollback cache and its tab title.
pub struct TermTab {
    pub term: Terminal,
    cached_rev: u64,
    cached: String,
    pub task: Option<TaskState>,
    /// Prompt line the view is parked on after a previous/next prompt jump.
    prompt_jump: Option<usize>,
    /// Index of the prompt the jump cursor rests on.
    prompt_cursor: Option<usize>,
}

impl TermTab {
    pub fn new(term: Terminal) -> Self {
        Self {
            term,
            cached_rev: u64::MAX,
            cached: String::new(),
            task: None,
            prompt_jump: None,
            prompt_cursor: None,
        }
    }

    pub fn title(&self) -> &str {
        &self.term.title
    }

    pub fn output(&mut self) -> &str {
        self.term.sync_hook();
        let (rev, text) = self.term.snapshot();
        if rev != self.cached_rev {
            self.cached = text;
            self.cached_rev = rev;
        }
        &self.cached
    }

    /// Rescan a task tab's output and pick up its exit code. Returns true when
    /// its Problems or finish state changed.
    pub fn poll_task(&mut self) -> bool {
        if self.task.is_none() {
            return false;
        }
        let (rev, text) = self.term.snapshot();
        let mut changed = false;
        let exit = self.term.exit_code();
        let task = self.task.as_mut().expect("task present");
        if rev != task.scanned_rev {
            let scan = crate::problem_matcher::scan_output(&text, &task.source, &task.workspace);
            task.diagnostics = scan.diagnostics;
            task.errors = scan.errors;
            task.warnings = scan.warnings;
            task.scanned_rev = rev;
            changed = true;
        }
        if !task.finished {
            if let Some(code) = exit {
                task.exit_code = Some(code);
                task.finished = true;
                changed = true;
            }
        }
        changed
    }

    pub fn prompt_jump(&self) -> Option<usize> {
        self.prompt_jump
    }
}

/// Scrollback search state for one terminal pane.
#[derive(Clone, Debug, Default)]
pub struct TermSearch {
    pub open: bool,
    pub query: String,
    /// Index of the highlighted match inside the current match list.
    pub current: usize,
    /// True when the search field should grab keyboard focus next frame.
    pub focus: bool,
}

impl TermSearch {
    pub fn open(&mut self) {
        self.open = true;
        self.focus = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.current = 0;
        self.focus = false;
    }

    pub fn matches(&self, output: &str) -> Vec<(usize, usize)> {
        crate::terminal::search_matches(output, &self.query)
    }

    /// Move to the next match, wrapping at the end.
    pub fn next(&mut self, count: usize) {
        if count == 0 {
            self.current = 0;
        } else {
            self.current = (self.current + 1) % count;
        }
    }

    /// Move to the previous match, wrapping at the start.
    pub fn prev(&mut self, count: usize) {
        if count == 0 {
            self.current = 0;
        } else {
            self.current = (self.current + count - 1) % count;
        }
    }

    pub fn clamp(&mut self, count: usize) {
        if count == 0 {
            self.current = 0;
        } else if self.current >= count {
            self.current = count - 1;
        }
    }
}

/// The second terminal pane while the panel is split.
#[derive(Default)]
pub struct SplitPane {
    pub tabs: Vec<TermTab>,
    pub active: usize,
    pub search: TermSearch,
    spawn_failed: bool,
}

impl SplitPane {
    /// A split pane holding prepared tabs (the app spawns real ones; tests
    /// and renders hand in stubs).
    pub fn new(tabs: Vec<TermTab>) -> Self {
        Self {
            tabs,
            active: 0,
            search: TermSearch::default(),
            spawn_failed: false,
        }
    }
}

#[derive(Default)]
pub struct TerminalUi {
    pub tabs: Vec<TermTab>,
    pub active: usize,
    pub visible: bool,
    pub height: f32,
    spawn_failed: bool,
    /// Search overlay of the primary pane.
    pub search: TermSearch,
    /// Search overlay of the split pane, once split.
    pub split: Option<SplitPane>,
    /// Which pane receives keyboard input (`0` primary, `1` split).
    pub focus: usize,
    /// Shell profile id from settings; `None` uses the platform default.
    pub shell: Option<String>,
    /// True while a terminal prompt field held keyboard focus last frame.
    pub input_focused: bool,
    /// Width of the panel while docked to the right of the editor.
    pub width: f32,
    /// True when the panel docks to the right of the editor rather than below.
    pub dock_right: bool,
    /// Draw command decorations and track cwd/prompts from shell output.
    pub integration: bool,
}

impl TerminalUi {
    pub fn new(height: f32) -> Self {
        Self {
            height: height.clamp(150.0, 240.0),
            width: 420.0,
            integration: true,
            ..Default::default()
        }
    }

    pub fn side_width(&self) -> f32 {
        if self.width <= 0.0 {
            420.0
        } else {
            self.width
        }
    }

    pub fn focused_pane(&self) -> usize {
        if self.focus == 1 && self.split.is_some() {
            1
        } else {
            0
        }
    }

    pub fn focus_pane(&mut self, pane: usize) {
        self.focus = if pane == 1 && self.split.is_some() {
            1
        } else {
            0
        };
    }

    pub fn split_open(&self) -> bool {
        self.split.is_some()
    }

    pub fn open(&mut self, cwd: &std::path::Path) {
        if self.tabs.is_empty() {
            match Terminal::spawn_with_shell(cwd, None, self.shell.as_deref()) {
                Ok(term) => {
                    self.tabs.push(TermTab::new(term));
                    self.active = 0;
                    self.spawn_failed = false;
                }
                Err(_) => self.spawn_failed = true,
            }
        }
        self.visible = true;
    }

    /// Open an extra shell tab in `cwd`, titled after the first unused name.
    pub fn new_tab(&mut self, cwd: &std::path::Path) -> bool {
        let pane = self.focused_pane();
        self.new_tab_in(pane, cwd)
    }

    pub fn new_tab_in(&mut self, pane: usize, cwd: &std::path::Path) -> bool {
        let base = crate::terminal::resolve_shell(self.shell.as_deref()).name;
        let title = {
            let taken: Vec<&str> = self
                .pane_tabs(pane)
                .map(|tabs| tabs.iter().map(|t| t.term.title.as_str()).collect())
                .unwrap_or_default();
            unique_title(&base, &taken)
        };
        match Terminal::spawn_with_shell(cwd, Some(&title), self.shell.as_deref()) {
            Ok(term) => {
                self.push_tab_in(pane, TermTab::new(term));
                self.set_spawn_failed(pane, false);
                true
            }
            Err(_) => {
                self.set_spawn_failed(pane, true);
                false
            }
        }
    }

    /// Open a terminal tab that runs `command` in `cwd` straight away.
    pub fn open_task(&mut self, cwd: &std::path::Path, title: &str, command: &str) -> bool {
        self.open_task_reuse(cwd, title, command, false)
    }

    /// Run `command` in a task tab. With `reuse`, an existing tab for the same
    /// task label is restarted in place; otherwise a new tab opens.
    pub fn open_task_reuse(
        &mut self,
        cwd: &std::path::Path,
        title: &str,
        command: &str,
        reuse: bool,
    ) -> bool {
        let source = crate::problem_matcher::tool_tag(title, command);
        let state = TaskState::new(title, &source, cwd);
        if reuse {
            let existing = self
                .tabs
                .iter()
                .position(|tab| tab.task.as_ref().is_some_and(|t| t.label == title));
            if let Some(idx) = existing {
                let shell = self.shell.clone();
                match spawn_task_terminal(cwd, title, command, shell.as_deref()) {
                    Ok(term) => {
                        self.tabs[idx].term.stop();
                        self.tabs[idx].term = term;
                        self.tabs[idx].task = Some(state);
                        self.tabs[idx].cached_rev = u64::MAX;
                        self.tabs[idx].cached.clear();
                        self.active = idx;
                        self.focus = 0;
                        self.spawn_failed = false;
                        self.visible = true;
                        return true;
                    }
                    Err(_) => {
                        self.spawn_failed = true;
                        return false;
                    }
                }
            }
        }
        let taken: Vec<&str> = self.tabs.iter().map(|t| t.term.title.as_str()).collect();
        let caption = if reuse {
            title.to_string()
        } else {
            unique_title(title, &taken)
        };
        let shell = self.shell.clone();
        match spawn_task_terminal(cwd, &caption, command, shell.as_deref()) {
            Ok(term) => {
                let mut tab = TermTab::new(term);
                tab.task = Some(state);
                self.push_tab_in(0, tab);
                self.focus = 0;
                self.spawn_failed = false;
                true
            }
            Err(_) => {
                self.spawn_failed = true;
                false
            }
        }
    }

    /// Rescan task output and exit codes for every task tab.
    pub fn poll_tasks(&mut self) {
        for tab in self.tabs.iter_mut() {
            tab.poll_task();
        }
        if let Some(split) = self.split.as_mut() {
            for tab in split.tabs.iter_mut() {
                tab.poll_task();
            }
        }
    }

    /// True while any task tab's process is still running.
    pub fn has_running_task(&self) -> bool {
        self.tabs
            .iter()
            .chain(self.split.iter().flat_map(|s| s.tabs.iter()))
            .any(|tab| tab.task.as_ref().is_some_and(|task| !task.finished))
    }

    /// Every Problem found in task output so far, deduplicated.
    pub fn task_problems(&self) -> Vec<crate::diagnostics::Diagnostic> {
        let mut groups: Vec<Vec<crate::diagnostics::Diagnostic>> = Vec::new();
        for tab in self
            .tabs
            .iter()
            .chain(self.split.iter().flat_map(|s| s.tabs.iter()))
        {
            if let Some(task) = &tab.task {
                groups.push(task.diagnostics.clone());
            }
        }
        crate::diagnostics::merge_problems(groups)
    }

    fn pane_tabs(&self, pane: usize) -> Option<&Vec<TermTab>> {
        if pane == 1 {
            self.split.as_ref().map(|s| &s.tabs)
        } else {
            Some(&self.tabs)
        }
    }

    fn set_spawn_failed(&mut self, pane: usize, failed: bool) {
        if pane == 1 {
            if let Some(split) = self.split.as_mut() {
                split.spawn_failed = failed;
            }
        } else {
            self.spawn_failed = failed;
        }
    }

    pub fn push_tab(&mut self, tab: TermTab) {
        let pane = self.focused_pane();
        self.push_tab_in(pane, tab);
    }

    pub fn push_tab_in(&mut self, pane: usize, tab: TermTab) {
        if pane == 1 {
            if let Some(split) = self.split.as_mut() {
                split.tabs.push(tab);
                split.active = split.tabs.len() - 1;
            } else {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
            }
        } else {
            self.tabs.push(tab);
            self.active = self.tabs.len() - 1;
        }
        self.visible = true;
    }

    pub fn select(&mut self, idx: usize) -> bool {
        let pane = self.focused_pane();
        self.select_in(pane, idx)
    }

    pub fn select_in(&mut self, pane: usize, idx: usize) -> bool {
        let tabs = if pane == 1 {
            match self.split.as_mut() {
                Some(split) => &mut split.tabs,
                None => return false,
            }
        } else {
            &mut self.tabs
        };
        if idx < tabs.len() {
            if pane == 1 {
                if let Some(split) = self.split.as_mut() {
                    split.active = idx;
                }
            } else {
                self.active = idx;
            }
            true
        } else {
            false
        }
    }

    pub fn next_tab(&mut self) {
        let pane = self.focused_pane();
        self.next_tab_in(pane);
    }

    pub fn next_tab_in(&mut self, pane: usize) {
        if pane == 1 {
            if let Some(split) = self.split.as_mut() {
                if split.tabs.len() > 1 {
                    split.active = (split.active + 1) % split.tabs.len();
                }
            }
        } else if self.tabs.len() > 1 {
            self.active = (self.active + 1) % self.tabs.len();
        }
    }

    pub fn prev_tab(&mut self) {
        let pane = self.focused_pane();
        self.prev_tab_in(pane);
    }

    pub fn prev_tab_in(&mut self, pane: usize) {
        if pane == 1 {
            if let Some(split) = self.split.as_mut() {
                if split.tabs.len() > 1 {
                    split.active = (split.active + split.tabs.len() - 1) % split.tabs.len();
                }
            }
        } else if self.tabs.len() > 1 {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        }
    }

    /// Close one tab. The neighbouring tab takes its place when it was active.
    pub fn close_tab(&mut self, idx: usize) -> bool {
        let pane = self.focused_pane();
        self.close_tab_in(pane, idx)
    }

    pub fn close_tab_in(&mut self, pane: usize, idx: usize) -> bool {
        if pane == 1 {
            let Some(split) = self.split.as_mut() else {
                return false;
            };
            if idx >= split.tabs.len() {
                return false;
            }
            let mut tab = split.tabs.remove(idx);
            tab.term.stop();
            if split.active > idx {
                split.active -= 1;
            }
            if split.active >= split.tabs.len() {
                split.active = split.tabs.len().saturating_sub(1);
            }
            if split.tabs.is_empty() {
                self.close_split();
            }
            true
        } else {
            if idx >= self.tabs.len() {
                return false;
            }
            let mut tab = self.tabs.remove(idx);
            tab.term.stop();
            if self.active > idx {
                self.active -= 1;
            }
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            }
            true
        }
    }

    /// Close the whole panel: stop every shell and drop the tab list.
    pub fn close(&mut self) {
        for tab in self.tabs.iter_mut() {
            tab.term.stop();
        }
        self.tabs.clear();
        self.active = 0;
        self.spawn_failed = false;
        self.search.close();
        self.close_split();
        self.visible = false;
    }

    /// Restart every session in `cwd`, keeping each tab's caption.
    pub fn restart(&mut self, cwd: &std::path::Path) {
        let shell = self.shell.clone();
        restart_tabs(&mut self.tabs, cwd, shell.as_deref(), self.visible);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
        if let Some(split) = self.split.as_mut() {
            restart_tabs(&mut split.tabs, cwd, shell.as_deref(), true);
            if split.active >= split.tabs.len() {
                split.active = split.tabs.len().saturating_sub(1);
            }
        }
    }

    pub fn clear_active(&mut self) {
        let pane = self.focused_pane();
        self.clear_in(pane);
    }

    pub fn clear_in(&mut self, pane: usize) {
        let term = if pane == 1 {
            self.split
                .as_mut()
                .and_then(|s| s.tabs.get_mut(s.active))
                .map(|t| &mut t.term)
        } else {
            self.tabs.get_mut(self.active).map(|t| &mut t.term)
        };
        if let Some(term) = term {
            term.clear();
        }
    }

    pub fn active_term(&self) -> Option<&Terminal> {
        let pane = self.focused_pane();
        self.term_in(pane)
    }

    pub fn term_in(&self, pane: usize) -> Option<&Terminal> {
        if pane == 1 {
            let split = self.split.as_ref()?;
            split.tabs.get(split.active).map(|t| &t.term)
        } else {
            self.tabs.get(self.active).map(|t| &t.term)
        }
    }

    pub fn output(&mut self) -> &str {
        let pane = self.focused_pane();
        if pane == 1 {
            match self.split.as_mut().and_then(|s| s.tabs.get_mut(s.active)) {
                Some(tab) => tab.output(),
                None => "",
            }
        } else {
            match self.tabs.get_mut(self.active) {
                Some(tab) => tab.output(),
                None => "",
            }
        }
    }

    /// Send a line to the focused pane's active session. Returns false when
    /// that pane has no session.
    pub fn run_active(&mut self, line: &str) -> bool {
        let pane = self.focused_pane();
        self.run_in(pane, line)
    }

    pub fn run_in(&mut self, pane: usize, line: &str) -> bool {
        let term = if pane == 1 {
            self.split
                .as_mut()
                .and_then(|s| s.tabs.get_mut(s.active))
                .map(|t| &mut t.term)
        } else {
            self.tabs.get_mut(self.active).map(|t| &mut t.term)
        };
        match term {
            Some(term) => {
                term.run(line);
                true
            }
            None => false,
        }
    }

    /// Re-send the last command line the focused pane ran.
    pub fn run_last(&mut self) -> bool {
        let pane = self.focused_pane();
        let last = self
            .pane_tab_mut(pane)
            .and_then(|tab| tab.term.last_command());
        match last {
            Some(cmd) if !cmd.trim().is_empty() => self.run_in(pane, &cmd),
            _ => false,
        }
    }

    /// The output of the last command in the focused pane, when there is any.
    pub fn last_output(&mut self) -> Option<String> {
        let pane = self.focused_pane();
        let tab = self.pane_tab_mut(pane)?;
        let output = tab.output().to_string();
        let analysis = tab.term.analyze_output(&output);
        (!analysis.last_output.is_empty()).then_some(analysis.last_output)
    }

    /// Scroll the focused pane to the previous or next detected prompt.
    pub fn jump_prompt(&mut self, step: PromptStep) -> bool {
        let pane = self.focused_pane();
        let Some(tab) = self.pane_tab_mut(pane) else {
            return false;
        };
        let output = tab.output().to_string();
        let prompts: Vec<usize> = crate::terminal::detect_prompts(&output)
            .into_iter()
            .map(|p| p.line)
            .collect();
        match crate::terminal::step_prompt(&prompts, tab.prompt_cursor, step) {
            Some((index, line)) => {
                tab.prompt_cursor = Some(index);
                tab.prompt_jump = Some(line);
                true
            }
            None => false,
        }
    }

    /// Drop any prompt-jump parking after a fresh command is typed.
    pub fn reset_prompt_jump(&mut self) {
        let pane = self.focused_pane();
        if let Some(tab) = self.pane_tab_mut(pane) {
            tab.prompt_jump = None;
            tab.prompt_cursor = None;
        }
    }

    fn pane_tab_mut(&mut self, pane: usize) -> Option<&mut TermTab> {
        if pane == 1 {
            self.split.as_mut().and_then(|s| s.tabs.get_mut(s.active))
        } else {
            self.tabs.get_mut(self.active)
        }
    }

    /// Split the panel: a second pane with its own session appears beside the
    /// first. Returns false when no shell could be started.
    pub fn open_split(&mut self, cwd: &std::path::Path) -> bool {
        if self.split.is_some() {
            self.focus = 1;
            self.visible = true;
            return true;
        }
        let base = crate::terminal::resolve_shell(self.shell.as_deref()).name;
        let taken: Vec<&str> = self.tabs.iter().map(|t| t.term.title.as_str()).collect();
        let title = unique_title(&base, &taken);
        match Terminal::spawn_with_shell(cwd, Some(&title), self.shell.as_deref()) {
            Ok(term) => {
                self.split = Some(SplitPane {
                    tabs: vec![TermTab::new(term)],
                    active: 0,
                    search: TermSearch::default(),
                    spawn_failed: false,
                });
                self.focus = 1;
                self.visible = true;
                true
            }
            Err(_) => false,
        }
    }

    /// Close the split pane and return to a single terminal.
    pub fn close_split(&mut self) {
        if let Some(mut split) = self.split.take() {
            for tab in split.tabs.iter_mut() {
                tab.term.stop();
            }
        }
        if self.focus == 1 {
            self.focus = 0;
        }
    }

    pub fn toggle_split(&mut self, cwd: &std::path::Path) -> bool {
        if self.split.is_some() {
            self.close_split();
            false
        } else {
            self.open_split(cwd)
        }
    }

    pub fn search_in_mut(&mut self, pane: usize) -> &mut TermSearch {
        if pane == 1 {
            if self.split.is_none() {
                self.split = Some(SplitPane::default());
            }
            &mut self.split.as_mut().unwrap().search
        } else {
            &mut self.search
        }
    }

    pub fn toggle_search(&mut self, pane: usize) {
        let search = self.search_in_mut(pane);
        if search.open {
            search.close();
        } else {
            search.open();
        }
    }
}

fn spawn_task_terminal(
    cwd: &std::path::Path,
    title: &str,
    command: &str,
    shell: Option<&str>,
) -> Result<Terminal, String> {
    let profile = crate::terminal::resolve_shell(shell);
    let (program, args) = crate::tasks::task_invocation(&profile, command);
    let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    let mut term = Terminal::spawn_program(cwd, title, &program, &args)?;
    term.shell = profile.id;
    term.shell_name = profile.name;
    Ok(term)
}

fn restart_tabs(tabs: &mut Vec<TermTab>, cwd: &std::path::Path, shell: Option<&str>, refill: bool) {
    for tab in tabs.iter_mut() {
        tab.term.stop();
    }
    let titles: Vec<String> = tabs.iter().map(|t| t.term.title.clone()).collect();
    let mut fresh = Vec::with_capacity(titles.len());
    for title in titles {
        if let Ok(term) = Terminal::spawn_with_shell(cwd, Some(&title), shell) {
            fresh.push(TermTab::new(term));
        }
    }
    if fresh.is_empty() && refill {
        if let Ok(term) = Terminal::spawn_with_shell(cwd, None, shell) {
            fresh.push(TermTab::new(term));
        }
    }
    *tabs = fresh;
}

/// First unused shell name: `powershell`, then `powershell 2`, `powershell 3`, …
pub fn next_shell_title(tabs: &[TermTab]) -> String {
    let base = crate::terminal::default_title();
    let taken: Vec<&str> = tabs.iter().map(|t| t.term.title.as_str()).collect();
    unique_title(&base, &taken)
}

/// `base` when no tab holds it, else `base 2`, `base 3`, …
pub fn unique_title(base: &str, taken: &[&str]) -> String {
    if !taken.iter().any(|t| *t == base) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !taken.iter().any(|t| *t == candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Width of the right-docked terminal panel: the stored width, clamped so
/// the editor keeps at least 320px beside it.
pub fn right_dock_width(available_width: f32, desired: f32) -> f32 {
    let desired = if desired <= 0.0 { 420.0 } else { desired };
    desired.clamp(260.0, (available_width - 320.0).max(260.0))
}

/// Height of the bottom-docked terminal panel: the stored height, clamped so
/// the editor keeps at least 180px above it.
pub fn bottom_dock_height(available_height: f32, desired: f32) -> f32 {
    desired.clamp(150.0, (available_height - 180.0).max(150.0))
}

pub struct TerminalOutcome {
    pub close: bool,
    pub restart: bool,
    pub clear: bool,
    /// Negative when the header is dragged up (panel should grow).
    pub resize_delta: f32,
    pub toggle_size: bool,
    /// Header buttons: open a fresh shell tab, or the Run Task picker.
    pub new_tab: bool,
    pub run_task: bool,
    /// Split the terminal panel into two panes, or close the split.
    pub split_toggle: bool,
    /// Header button: re-send the last executed command.
    pub run_last: bool,
    /// A tab was picked or its close button clicked.
    pub select_tab: Option<usize>,
    pub close_tab: Option<usize>,
    /// A link in the output was clicked.
    pub open_link: Option<crate::links::LinkTarget>,
    /// The "Show in Problems" footer link of a finished task was clicked.
    pub show_problems: bool,
}

struct PaneOutcome {
    open_link: Option<crate::links::LinkTarget>,
    show_problems: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut Ui, state: &mut TerminalUi, theme: &Theme) -> TerminalOutcome {
    let mut out = TerminalOutcome {
        close: false,
        restart: false,
        clear: false,
        resize_delta: 0.0,
        toggle_size: false,
        new_tab: false,
        run_task: false,
        split_toggle: false,
        run_last: false,
        select_tab: None,
        close_tab: None,
        open_link: None,
        show_problems: false,
    };
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, theme.panel);
    if state.dock_right {
        ui.painter().line_segment(
            [area.left_top(), area.left_bottom()],
            Stroke::new(1.0, theme.border),
        );
    } else {
        ui.painter().line_segment(
            [area.left_top(), area.right_top()],
            Stroke::new(1.0, theme.border),
        );
    }

    let pointer_in = ui.rect_contains_pointer(area);
    let ctrl_f = ui.input(|i| {
        i.modifiers.command && !i.modifiers.shift && !i.modifiers.alt && i.key_pressed(egui::Key::F)
    });
    if ctrl_f && (pointer_in || state.input_focused) {
        let pane = state.focused_pane();
        state.toggle_search(pane);
        ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::F);
        });
    }

    let tab_h = 34.0;
    let tab_rect = Rect::from_min_max(area.left_top(), pos2(area.right(), area.top() + tab_h));
    ui.painter().line_segment(
        [tab_rect.left_bottom(), tab_rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    let split_open = state.split.is_some();
    // Terminal tabs, exactly like VS Code's panel tab strip. While split, each
    // pane draws its own strip and the header keeps only the actions.
    let actions_w = 9.0 * 24.0 + 22.0;
    let strip_rect = Rect::from_min_max(
        pos2(tab_rect.left() + 8.0, tab_rect.top()),
        pos2(
            (tab_rect.right() - actions_w).max(tab_rect.left() + 90.0),
            tab_rect.bottom(),
        ),
    );
    if !split_open {
        let mut strip = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(strip_rect)
                .layout(Layout::left_to_right(Align::Max)),
        );
        strip.set_clip_rect(strip_rect);
        strip.spacing_mut().item_spacing.x = 2.0;
        let tab_count = state.tabs.len();
        for i in 0..tab_count {
            let active = i == state.active;
            let title = state.tabs[i].term.title.clone();
            let tip = tab_tooltip(&mut state.tabs[i], state.integration);
            let (clicked, closed) =
                tab_item(&mut strip, 0, i, &title, &tip, active, tab_h - 6.0, theme);
            if closed {
                out.close_tab = Some(i);
            } else if clicked {
                out.select_tab = Some(i);
            }
        }
    } else {
        ui.painter().text(
            pos2(tab_rect.left() + 14.0, tab_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "TERMINAL · SPLIT",
            theme::ui_medium(11.0),
            theme.text_faint,
        );
    }

    let mut actions = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(strip_rect.right() + 4.0, tab_rect.top()),
                tab_rect.right_bottom(),
            ))
            .layout(Layout::right_to_left(Align::Center)),
    );
    actions.add_space(space::M);
    if crate::ui::icon_button(&mut actions, Icon::Close, 24.0, "Close panel", theme).clicked() {
        out.close = true;
    }
    let expand_icon = if state.height > 300.0 {
        Icon::ChevronDown
    } else {
        Icon::ChevronUp
    };
    if crate::ui::icon_button(
        &mut actions,
        expand_icon,
        24.0,
        "Expand / restore panel",
        theme,
    )
    .clicked()
    {
        out.toggle_size = true;
    }
    if crate::ui::icon_button(&mut actions, Icon::Refresh, 24.0, "Restart shell", theme).clicked() {
        out.restart = true;
    }
    if crate::ui::icon_button(&mut actions, Icon::Trash, 24.0, "Clear", theme).clicked() {
        out.clear = true;
    }
    if crate::ui::icon_button(&mut actions, Icon::Play, 24.0, "Run task", theme).clicked() {
        out.run_task = true;
    }
    if crate::ui::icon_button(&mut actions, Icon::History, 24.0, "Run last command", theme)
        .clicked()
    {
        out.run_last = true;
    }
    let split_tip = if split_open {
        "Close split terminal"
    } else {
        "Split terminal"
    };
    let split_icon = if split_open {
        Icon::Collapse
    } else {
        Icon::PanelRight
    };
    if crate::ui::icon_button(&mut actions, split_icon, 24.0, split_tip, theme).clicked() {
        out.split_toggle = true;
    }
    let search_open = state.search_in_mut(state.focused_pane()).open;
    let search_tip = if search_open {
        "Close terminal search"
    } else {
        "Find in terminal (Ctrl+F)"
    };
    if crate::ui::icon_button(&mut actions, Icon::Search, 24.0, search_tip, theme).clicked() {
        let pane = state.focused_pane();
        state.toggle_search(pane);
    }
    if crate::ui::icon_button(&mut actions, Icon::Plus, 24.0, "New terminal", theme).clicked() {
        out.new_tab = true;
    }

    let body_rect = Rect::from_min_max(
        pos2(area.left(), tab_rect.bottom()),
        pos2(area.right(), area.bottom()),
    );
    ui.painter().rect_filled(body_rect, 0.0, theme.bg);

    if state.tabs.is_empty() && state.split.is_none() {
        let mut body = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        body.set_min_width(body_rect.width());
        body.set_width(body_rect.width());
        body.add_space(space::S);
        let message = if state.spawn_failed {
            "Shell unavailable."
        } else {
            "No terminals open."
        };
        body.label(RichText::new(message).size(11.5).color(theme.text_faint));
        if crate::ui::secondary_button(&mut body, "New Terminal", theme).clicked() {
            out.new_tab = true;
        }
        return out;
    }

    state.input_focused = false;
    let TerminalUi {
        tabs,
        active,
        search,
        split,
        focus,
        spawn_failed,
        input_focused,
        shell,
        integration,
        ..
    } = state;

    if !split_open {
        let outcome = show_pane(
            ui,
            body_rect,
            tabs,
            active,
            search,
            spawn_failed,
            PaneArgs {
                pane: 0,
                focused: true,
                show_tabs: false,
                shell: shell.as_deref(),
                focus,
                input_focused,
                integration: *integration,
            },
            theme,
        );
        out.open_link = outcome.open_link;
        out.show_problems = outcome.show_problems;
        return out;
    }

    let wide = body_rect.width() >= 720.0;
    let (pane0, pane1) = if wide {
        let mid = body_rect.center().x;
        (
            Rect::from_min_max(body_rect.min, pos2(mid - 0.5, body_rect.max.y)),
            Rect::from_min_max(pos2(mid + 0.5, body_rect.min.y), body_rect.max),
        )
    } else {
        let mid = body_rect.center().y;
        (
            Rect::from_min_max(body_rect.min, pos2(body_rect.max.x, mid - 0.5)),
            Rect::from_min_max(pos2(body_rect.min.x, mid + 0.5), body_rect.max),
        )
    };
    if wide {
        ui.painter().line_segment(
            [
                pos2(body_rect.center().x, body_rect.top()),
                pos2(body_rect.center().x, body_rect.bottom()),
            ],
            Stroke::new(1.0, theme.border),
        );
    } else {
        ui.painter().line_segment(
            [
                pos2(body_rect.left(), body_rect.center().y),
                pos2(body_rect.right(), body_rect.center().y),
            ],
            Stroke::new(1.0, theme.border),
        );
    }
    ui.painter().rect_filled(pane0, 0.0, theme.bg);
    ui.painter().rect_filled(pane1, 0.0, theme.bg);

    let focused0 = *focus == 0;
    let outcome0 = show_pane(
        ui,
        pane0,
        tabs,
        active,
        search,
        spawn_failed,
        PaneArgs {
            pane: 0,
            focused: focused0,
            show_tabs: true,
            shell: shell.as_deref(),
            focus,
            input_focused,
            integration: *integration,
        },
        theme,
    );
    let mut outcome1 = PaneOutcome {
        open_link: None,
        show_problems: false,
    };
    if let Some(part) = split.as_mut() {
        outcome1 = show_pane(
            ui,
            pane1,
            &mut part.tabs,
            &mut part.active,
            &mut part.search,
            &mut part.spawn_failed,
            PaneArgs {
                pane: 1,
                focused: !focused0,
                show_tabs: true,
                shell: shell.as_deref(),
                focus,
                input_focused,
                integration: *integration,
            },
            theme,
        );
    }
    out.open_link = outcome0.open_link.or(outcome1.open_link);
    out.show_problems = outcome0.show_problems || outcome1.show_problems;

    if state.split.as_ref().is_some_and(|s| s.tabs.is_empty()) {
        state.close_split();
    }

    out
}

struct PaneArgs<'a> {
    pane: usize,
    focused: bool,
    show_tabs: bool,
    shell: Option<&'a str>,
    focus: &'a mut usize,
    input_focused: &'a mut bool,
    integration: bool,
}

#[allow(clippy::too_many_arguments)]
fn show_pane(
    ui: &mut Ui,
    rect: Rect,
    tabs: &mut Vec<TermTab>,
    active: &mut usize,
    search: &mut TermSearch,
    spawn_failed: &mut bool,
    args: PaneArgs<'_>,
    theme: &Theme,
) -> PaneOutcome {
    let PaneArgs {
        pane,
        focused,
        show_tabs,
        shell,
        focus,
        input_focused,
        integration,
    } = args;
    let mut open_link = None;
    let mut top = rect.top();

    if show_tabs {
        let strip_rect = Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + 28.0));
        ui.painter().rect_filled(strip_rect, 0.0, theme.panel);
        ui.painter().line_segment(
            [strip_rect.left_bottom(), strip_rect.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );
        if focused {
            ui.painter().line_segment(
                [strip_rect.left_top(), strip_rect.right_top()],
                Stroke::new(1.5, theme.accent),
            );
        }
        let strip_inner = Rect::from_min_max(
            pos2(strip_rect.left() + 6.0, strip_rect.top()),
            pos2(strip_rect.right() - 30.0, strip_rect.bottom()),
        );
        let mut strip = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(strip_inner)
                .layout(Layout::left_to_right(Align::Max)),
        );
        strip.set_clip_rect(strip_inner);
        strip.spacing_mut().item_spacing.x = 2.0;
        let mut select = None;
        let mut close = None;
        let count = tabs.len();
        for i in 0..count {
            let title = tabs[i].term.title.clone();
            let tip = tab_tooltip(&mut tabs[i], integration);
            let (clicked, closed) =
                tab_item(&mut strip, pane, i, &title, &tip, i == *active, 22.0, theme);
            if closed {
                close = Some(i);
            } else if clicked {
                select = Some(i);
            }
        }
        if let Some(i) = close {
            if i < tabs.len() {
                let mut tab = tabs.remove(i);
                tab.term.stop();
                if *active > i {
                    *active -= 1;
                }
                if *active >= tabs.len() {
                    *active = tabs.len().saturating_sub(1);
                }
            }
        } else if let Some(i) = select {
            if i < tabs.len() {
                *active = i;
                *focus = pane;
            }
        }
        let plus_rect = Rect::from_min_max(
            pos2(strip_rect.right() - 28.0, strip_rect.top() + 2.0),
            pos2(strip_rect.right() - 4.0, strip_rect.bottom() - 2.0),
        );
        let mut plus_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(plus_rect)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        if crate::ui::icon_button(&mut plus_ui, Icon::Plus, 22.0, "New terminal", theme).clicked() {
            let cwd = tabs
                .get(*active)
                .or_else(|| tabs.last())
                .map(|t| t.term.cwd.clone())
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default();
            let base = crate::terminal::resolve_shell(shell).name;
            let taken: Vec<&str> = tabs.iter().map(|t| t.term.title.as_str()).collect();
            let title = unique_title(&base, &taken);
            match Terminal::spawn_with_shell(&cwd, Some(&title), shell) {
                Ok(term) => {
                    tabs.push(TermTab::new(term));
                    *active = tabs.len() - 1;
                    *spawn_failed = false;
                }
                Err(_) => *spawn_failed = true,
            }
        }
        top = strip_rect.bottom();
    }

    let content = Rect::from_min_max(pos2(rect.left(), top), rect.max);
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content)
            .layout(Layout::top_down(Align::Min)),
    );
    body.set_min_width(content.width());
    body.set_width(content.width());

    if tabs.is_empty() {
        body.add_space(space::S);
        let message = if *spawn_failed {
            "Shell unavailable."
        } else {
            "No terminals open."
        };
        body.label(RichText::new(message).size(11.5).color(theme.text_faint));
        if crate::ui::secondary_button(&mut body, "New Terminal", theme).clicked() {
            let cwd = std::env::current_dir().unwrap_or_default();
            let base = crate::terminal::resolve_shell(shell).name;
            if let Ok(term) = Terminal::spawn_with_shell(&cwd, Some(&base), shell) {
                tabs.push(TermTab::new(term));
                *active = 0;
                *spawn_failed = false;
            } else {
                *spawn_failed = true;
            }
        }
        return PaneOutcome {
            open_link,
            show_problems: false,
        };
    }
    if *active >= tabs.len() {
        *active = tabs.len() - 1;
    }

    let (output, cwd, shell_name, analysis, footer_text, is_task) = {
        let Some(tab) = tabs.get_mut(*active) else {
            return PaneOutcome {
                open_link,
                show_problems: false,
            };
        };
        let output = tab.output().to_string();
        let cwd = tab.term.cwd.to_string_lossy().to_string();
        let shell_name = if tab.term.shell_name.is_empty() {
            tab.term.title.clone()
        } else {
            tab.term.shell_name.clone()
        };
        let footer_text = tab.task.as_ref().filter(|task| task.finished).map(|task| {
            crate::problem_matcher::summary_line(task.exit_code, task.errors, task.warnings)
        });
        let is_task = tab.task.is_some();
        let analysis = if integration {
            tab.term.analyze_output(&output)
        } else {
            Analysis::default()
        };
        (output, cwd, shell_name, analysis, footer_text, is_task)
    };
    let jump_line = tabs.get(*active).and_then(|t| t.prompt_jump());
    let matches = search.matches(&output);
    search.clamp(matches.len());

    if search.open {
        let bar_rect = Rect::from_min_max(content.min, pos2(content.right(), content.top() + 28.0));
        ui.painter().rect_filled(bar_rect, 0.0, theme.panel);
        ui.painter().line_segment(
            [bar_rect.left_bottom(), bar_rect.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar_rect.shrink2(vec2(space::M, 3.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        bar.spacing_mut().item_spacing.x = 6.0;
        let (irect, _) = bar.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
        icons::paint(bar.painter(), irect, Icon::Search, theme.text_faint, 1.1);
        let field_id = format!("terminal-search-{pane}");
        let field_w = (bar.available_width() - 120.0).clamp(80.0, 240.0);
        let (field_rect, _) = bar.allocate_exact_size(vec2(field_w, 22.0), Sense::hover());
        let edit = crate::ui::input(
            &mut bar,
            field_rect,
            &mut search.query,
            crate::ui::Field::new(&field_id, 12.0, theme)
                .mono()
                .hint("Find in terminal"),
        );
        if search.focus {
            edit.request_focus();
            search.focus = false;
        }
        if edit.changed() {
            search.current = 0;
        }
        let count_label = if search.query.is_empty() {
            String::new()
        } else if matches.is_empty() {
            "No matches".to_string()
        } else {
            format!("{} of {}", search.current + 1, matches.len())
        };
        if !count_label.is_empty() {
            bar.label(
                RichText::new(count_label)
                    .size(10.5)
                    .color(theme.text_faint),
            );
        }
        if crate::ui::icon_button(&mut bar, Icon::ChevronUp, 20.0, "Previous match", theme)
            .clicked()
        {
            search.prev(matches.len());
        }
        if crate::ui::icon_button(&mut bar, Icon::ChevronDown, 20.0, "Next match", theme).clicked()
        {
            search.next(matches.len());
        }
        if crate::ui::icon_button(&mut bar, Icon::Close, 20.0, "Close search", theme).clicked() {
            search.close();
        }
        if edit.has_focus() {
            let (enter, shift, esc) = ui.input(|i| {
                (
                    i.key_pressed(Key::Enter),
                    i.modifiers.shift,
                    i.key_pressed(Key::Escape),
                )
            });
            if enter {
                if shift {
                    search.prev(matches.len());
                } else {
                    search.next(matches.len());
                }
            }
            if esc {
                search.close();
            }
        }
    }
    let content = Rect::from_min_max(
        pos2(
            content.left(),
            content.top() + if search.open { 28.0 } else { 0.0 },
        ),
        content.max,
    );
    let footer_h = if footer_text.is_some() { 26.0 } else { 0.0 };
    let main_rect = Rect::from_min_max(
        content.min,
        pos2(
            content.right(),
            (content.max.y - footer_h).max(content.min.y),
        ),
    );
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(main_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    body.set_min_width(main_rect.width());
    body.set_width(main_rect.width());

    let click = ui.interact(
        main_rect,
        ui.scope_id().with(("terminal-pane-focus", pane)),
        Sense::click(),
    );

    let row_h = 17.0;
    let scroll_id = if pane == 0 {
        "terminal-output".to_string()
    } else {
        format!("terminal-output-{pane}")
    };
    let current_match = if search.open && !matches.is_empty() {
        Some(matches[search.current])
    } else {
        None
    };
    let scroll_offset = match current_match {
        Some((start, _)) => {
            let before = &output[..start];
            let lines = before.matches('\n').count();
            let line_chars = before
                .rsplit('\n')
                .next()
                .map(|l| l.chars().count())
                .unwrap_or(0);
            let cols = ((main_rect.width() / 7.2).max(20.0)) as usize;
            let rows = lines + line_chars / cols;
            (rows as f32 * row_h - main_rect.height() * 0.4).max(0.0)
        }
        None => match jump_line {
            Some(line) => (line as f32 * row_h - main_rect.height() * 0.35).max(0.0),
            None => {
                (output.lines().count() as f32 * row_h - main_rect.height() + row_h * 4.0)
                    .max(0.0)
            }
        },
    };
    let stick_to_bottom = current_match.is_none() && jump_line.is_none();
    let scroll = crate::ui::vscroll(&mut body, &scroll_id)
        .auto_shrink([false, false])
        .max_height(main_rect.height())
        .stick_to_bottom(stick_to_bottom)
        .vertical_scroll_offset(scroll_offset);
    let mut edit_focus = false;
    let term = &mut tabs[*active].term;
    egui::Frame::new()
        .inner_margin(Margin::symmetric(space::M as i8, space::XS as i8))
        .show(&mut body, |ui| {
            scroll.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                if output.is_empty() {
                    ui.label(
                        RichText::new(shell_name.clone())
                            .size(11.5)
                            .color(theme.text_disabled),
                    );
                    ui.add_space(6.0);
                } else {
                    let width = ui.available_width();
                    let base = egui::TextFormat {
                        font_id: theme::mono_font(12.0),
                        color: theme.text_dim,
                        ..Default::default()
                    };
                    let (job, links) = highlighted_job(
                        &output,
                        base,
                        theme.accent,
                        width,
                        &matches,
                        current_match.map(|_| search.current),
                        theme,
                        &analysis.decorations,
                        integration,
                    );
                    let galley = ui.painter().layout_job(job);
                    let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
                    if let Some(target) = crate::links::overlay_links(
                        ui,
                        resp.rect.min,
                        &galley,
                        &links,
                        theme,
                        "terminal-link",
                    ) {
                        open_link = Some(target);
                    }
                }
                if !is_task {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
                        let font = theme::mono_font(12.5);
                        ui.label(
                            RichText::new(prompt_badge(&shell_name))
                                .font(font.clone())
                                .color(theme.accent),
                        );
                        ui.label(RichText::new(" ").font(font.clone()).color(theme.text_dim));
                        let shown_cwd = analysis
                            .cwd
                            .clone()
                            .filter(|c| !c.is_empty())
                            .unwrap_or_else(|| cwd.clone());
                        ui.label(
                            RichText::new(crate::design::ellipsize(&shown_cwd, 420.0, 6.0))
                                .font(font.clone())
                                .color(theme.text_dim),
                        );
                        ui.label(RichText::new("> ").font(font.clone()).color(theme.text_dim));
                        let (line, _) = ui.allocate_exact_size(
                            vec2((ui.available_width() - 12.0).max(40.0), 18.0),
                            Sense::hover(),
                        );
                        let input_id = format!("terminal-input-{pane}");
                        let edit = crate::ui::input(
                            ui,
                            line,
                            &mut term.input,
                            crate::ui::Field::new(&input_id, 12.5, theme).mono(),
                        );
                        if term.focus {
                            edit.request_focus();
                            term.focus = false;
                        }
                        edit_focus = edit.has_focus() || edit.lost_focus();
                    });
                }
                ui.add_space(space::S);
            });
        });

    if click.clicked() && !focused {
        *focus = pane;
        term.focus = true;
    }
    if edit_focus {
        *input_focused = true;
        *focus = pane;
        let (up, down, enter) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
            )
        });
        if up {
            term.history_up();
        }
        if down {
            term.history_down();
        }
        if enter {
            let line = term.input.clone();
            term.input.clear();
            term.run(&line);
            tabs[*active].prompt_jump = None;
            tabs[*active].prompt_cursor = None;
        }
    }

    let mut show_problems = false;
    if let Some(text) = footer_text {
        let footer_rect =
            Rect::from_min_max(pos2(content.left(), content.max.y - footer_h), content.max);
        ui.painter().rect_filled(footer_rect, 0.0, theme.panel);
        ui.painter().line_segment(
            [footer_rect.left_top(), footer_rect.right_top()],
            Stroke::new(1.0, theme.border_soft),
        );
        ui.painter().text(
            pos2(footer_rect.left() + space::M, footer_rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::design::ellipsize(&text, (footer_rect.width() - 156.0).max(60.0), 6.2),
            theme::mono_font(11.0),
            theme.text_dim,
        );
        let button = footer_button_rect(footer_rect);
        let resp = ui.interact(
            button,
            ui.scope_id().with(("task-show-problems", pane)),
            Sense::click(),
        );
        let color = if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            theme.accent
        } else {
            theme.text_dim
        };
        ui.painter().text(
            button.center(),
            egui::Align2::CENTER_CENTER,
            "Show in Problems",
            theme::ui_medium(11.0),
            color,
        );
        if resp.clicked() {
            show_problems = true;
        }
    }

    PaneOutcome {
        open_link,
        show_problems,
    }
}

/// The clickable "Show in Problems" link laid out at the right of a task
/// footer.
pub fn footer_button_rect(footer: Rect) -> Rect {
    let width = 132.0f32.min(footer.width() * 0.5);
    Rect::from_min_max(
        pos2(
            (footer.right() - width - 8.0).max(footer.left()),
            footer.top() + 3.0,
        ),
        pos2(footer.right() - 8.0, footer.bottom() - 3.0),
    )
}

/// Hover text for a terminal tab: its title, plus the tracked working
/// directory when shell integration or prompts have reported one.
fn tab_tooltip(tab: &mut TermTab, integration: bool) -> String {
    let title = tab.title().to_string();
    if !integration {
        return title;
    }
    let output = tab.output().to_string();
    match tab.term.analyze_output(&output).cwd {
        Some(cwd) if !cwd.is_empty() => format!("{title}\n{cwd}"),
        _ => title,
    }
}

/// The two-letter prompt badge, e.g. `PS` for PowerShell or `$` elsewhere.
fn prompt_badge(shell: &str) -> &'static str {
    let lower = shell.to_ascii_lowercase();
    if lower.contains("powershell") || lower == "pwsh" {
        "PS"
    } else if lower.contains("cmd") {
        ">"
    } else {
        "$"
    }
}

/// Colour of a command decoration dot in the terminal gutter.
fn status_color(status: CommandStatus, theme: &Theme) -> egui::Color32 {
    match status {
        CommandStatus::Success => theme.green,
        CommandStatus::Failure => theme.red,
        CommandStatus::Unknown => theme.text_faint,
    }
}

/// Lay out scrollback text with links coloured and search matches highlighted.
/// With `gutter` on, each line opens with a two-character cell holding a
/// coloured dot for the command that ran on it. Returns the galley job and the
/// link character ranges (gutter cells count toward character offsets).
#[allow(clippy::too_many_arguments)]
fn highlighted_job(
    text: &str,
    base: egui::TextFormat,
    link_color: egui::Color32,
    wrap_width: f32,
    matches: &[(usize, usize)],
    current: Option<usize>,
    theme: &Theme,
    decorations: &[CommandDecoration],
    gutter: bool,
) -> (egui::text::LayoutJob, Vec<crate::links::CharLink>) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width.max(40.0);
    let spans = crate::links::detect(text);
    let mut char_links: Vec<crate::links::CharLink> = Vec::new();
    let mut chars_so_far = 0usize;
    let mut line_start = 0usize;
    let mut line_index = 0usize;
    loop {
        if gutter {
            let (mut format, dot) = match decorations.iter().find(|d| d.line == line_index) {
                Some(deco) => {
                    let mut format = base.clone();
                    format.color = status_color(deco.status, theme);
                    (format, "\u{25cf} ")
                }
                None => (base.clone(), "  "),
            };
            format.background = theme.bg;
            job.append(dot, 0.0, format);
            chars_so_far += dot.chars().count();
        }
        let line_end = match text[line_start..].find('\n') {
            Some(rel) => line_start + rel + 1,
            None => text.len(),
        };
        let mut cuts: Vec<usize> = Vec::with_capacity(2 + spans.len() * 2 + matches.len() * 2);
        cuts.push(line_start);
        cuts.push(line_end);
        for span in &spans {
            for cut in [span.start, span.end] {
                if cut > line_start && cut < line_end {
                    cuts.push(cut);
                }
            }
        }
        for (start, end) in matches {
            for cut in [*start, *end] {
                if cut > line_start && cut < line_end {
                    cuts.push(cut);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if b <= a || !text.is_char_boundary(a) || !text.is_char_boundary(b) {
                continue;
            }
            let piece = &text[a..b];
            let count = piece.chars().count();
            let mut format = base.clone();
            let mut link_at = None;
            for (li, span) in spans.iter().enumerate() {
                if span.start <= a && b <= span.end {
                    link_at = Some(li);
                    break;
                }
            }
            if link_at.is_some() {
                format.color = link_color;
            }
            let mut match_at = None;
            for (mi, (start, end)) in matches.iter().enumerate() {
                if *start <= a && b <= *end {
                    match_at = Some(mi);
                    break;
                }
            }
            if let Some(mi) = match_at {
                if current == Some(mi) {
                    format.background = theme.accent;
                    format.color = theme.bg;
                } else {
                    format.background = theme.accent.gamma_multiply(0.32);
                }
            }
            job.append(piece, 0.0, format);
            if let Some(li) = link_at {
                let target = spans[li].target.clone();
                match char_links.last_mut() {
                    Some(last) if last.target == target && last.chars.end == chars_so_far => {
                        last.chars.end += count;
                    }
                    _ => char_links.push(crate::links::CharLink {
                        chars: chars_so_far..chars_so_far + count,
                        target,
                    }),
                }
            }
            chars_so_far += count;
        }
        if line_end >= text.len() {
            break;
        }
        line_start = line_end;
        line_index += 1;
    }
    (job, char_links)
}

/// One tab in a pane's strip: icon, caption and its own close button.
#[allow(clippy::too_many_arguments)]
fn tab_item(
    ui: &mut Ui,
    salt: usize,
    index: usize,
    title: &str,
    tip: &str,
    active: bool,
    height: f32,
    theme: &Theme,
) -> (bool, bool) {
    let width = (title.chars().count() as f32 * 6.6 + 58.0).clamp(104.0, 210.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let fill = if active {
        theme.bg
    } else if resp.hovered() {
        theme.surface
    } else {
        theme.panel
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if active {
        ui.painter().line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0, theme.accent),
        );
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(12.0)),
        Icon::Terminal,
        if active {
            theme.accent
        } else {
            theme.text_faint
        },
        1.1,
    );
    let text_color = if active { theme.text } else { theme.text_dim };
    ui.painter().text(
        pos2(rect.left() + 27.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(title, width - 48.0, 6.4),
        theme::ui_medium(11.5),
        text_color,
    );
    let close_rect = Rect::from_center_size(
        pos2(rect.right() - 13.0, rect.center().y),
        Vec2::splat(16.0),
    );
    let close = ui.interact(
        close_rect,
        ui.scope_id()
            .with(("terminal-tab-close", salt, index, title)),
        Sense::click(),
    );
    let close_color = if close.hovered() {
        theme.text
    } else {
        theme.text_faint
    };
    if close.hovered() {
        ui.painter()
            .rect_filled(close_rect, egui::CornerRadius::same(3), theme.surface_hi);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(close_rect.center(), Vec2::splat(11.0)),
        Icon::Close,
        close_color,
        1.0,
    );
    if resp.hovered() && !close.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let resp = resp.on_hover_text(tip);
    (resp.clicked(), close.clicked())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn stub(cwd: &Path, title: &str) -> TermTab {
        #[cfg(windows)]
        let term = Terminal::spawn_program(cwd, title, "cmd", &["/C", "exit"]);
        #[cfg(not(windows))]
        let term = Terminal::spawn_program(cwd, title, "/bin/sh", &["-c", "exit"]);
        TermTab::new(term.expect("stub process starts"))
    }

    #[test]
    fn tabs_create_close_and_switch_keep_neighbours() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(stub(&cwd, "shell one"));
        ui.push_tab(stub(&cwd, "shell two"));
        ui.push_tab(stub(&cwd, "shell three"));
        assert_eq!(ui.tabs.len(), 3);
        assert_eq!(ui.active, 2, "a new tab becomes active");
        assert!(ui.visible);

        assert!(ui.select(0));
        assert_eq!(ui.active_term().unwrap().title, "shell one");
        assert!(!ui.select(9), "out-of-range selection is refused");

        ui.next_tab();
        assert_eq!(ui.active, 1);
        ui.prev_tab();
        assert_eq!(ui.active, 0);

        assert!(ui.close_tab(2));
        assert_eq!(ui.tabs.len(), 2);
        assert_eq!(ui.active, 0);

        assert!(ui.close_tab(0));
        assert_eq!(ui.tabs.len(), 1);
        assert_eq!(ui.active, 0);
        assert_eq!(ui.active_term().unwrap().title, "shell two");

        assert!(ui.close_tab(0));
        assert!(ui.tabs.is_empty());
        assert_eq!(ui.active, 0);
        assert!(ui.active_term().is_none());
        assert!(!ui.close_tab(0));
    }

    #[test]
    fn closing_the_active_middle_tab_selects_the_next_one() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(stub(&cwd, "a"));
        ui.push_tab(stub(&cwd, "b"));
        ui.push_tab(stub(&cwd, "c"));
        ui.select(1);
        ui.close_tab(1);
        assert_eq!(ui.active_term().unwrap().title, "c");
        ui.select(0);
        ui.close_tab(0);
        assert_eq!(ui.active_term().unwrap().title, "c");
    }

    #[test]
    fn shell_titles_increment_past_existing_names() {
        let cwd = std::env::temp_dir();
        let base = crate::terminal::default_title();
        let mut tabs = Vec::new();
        assert_eq!(next_shell_title(&tabs), base);
        tabs.push(stub(&cwd, &base));
        assert_eq!(next_shell_title(&tabs), format!("{base} 2"));
        tabs.push(stub(&cwd, &format!("{base} 2")));
        assert_eq!(next_shell_title(&tabs), format!("{base} 3"));
    }

    #[test]
    fn split_opens_second_pane_with_its_own_tabs_and_closes_cleanly() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(stub(&cwd, "primary"));
        assert!(!ui.split_open());
        assert_eq!(ui.focused_pane(), 0);

        assert!(ui.open_split(&cwd));
        assert!(ui.split_open());
        assert_eq!(ui.focused_pane(), 1);
        assert_eq!(ui.split.as_ref().unwrap().tabs.len(), 1);
        assert_eq!(ui.tabs.len(), 1, "primary tabs stay untouched");

        assert!(ui.new_tab(&cwd));
        assert_eq!(
            ui.split.as_ref().unwrap().tabs.len(),
            2,
            "new tabs land in the focused pane"
        );
        assert_eq!(ui.tabs.len(), 1);

        ui.focus_pane(0);
        assert_eq!(ui.focused_pane(), 0);
        assert!(ui.new_tab(&cwd));
        assert_eq!(ui.tabs.len(), 2, "primary pane grows when it is focused");
        assert_eq!(ui.split.as_ref().unwrap().tabs.len(), 2);

        ui.close_split();
        assert!(!ui.split_open());
        assert_eq!(ui.focused_pane(), 0);
        assert_eq!(ui.tabs.len(), 2);
    }

    #[test]
    fn split_input_routes_to_the_focused_pane() {
        let cwd = std::env::temp_dir();
        #[cfg(windows)]
        let stub_program = ("cmd", vec!["/Q"]);
        #[cfg(not(windows))]
        let stub_program = ("/bin/sh", vec![]);
        let make = |title: &str| {
            Terminal::spawn_program(&cwd, title, stub_program.0, &stub_program.1)
                .expect("stub session")
        };
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(TermTab::new(make("primary")));
        ui.split = Some(SplitPane {
            tabs: vec![TermTab::new(make("split"))],
            active: 0,
            search: TermSearch::default(),
            spawn_failed: false,
        });
        ui.focus_pane(1);
        assert!(ui.run_active("echo split-line"));
        let split_out = ui.split.as_mut().unwrap().tabs[0].output().to_string();
        assert!(split_out.contains("echo split-line"));
        let primary_out = ui.tabs[0].output().to_string();
        assert!(!primary_out.contains("echo split-line"));

        ui.focus_pane(0);
        assert!(ui.run_active("echo primary-line"));
        let primary_out = ui.tabs[0].output().to_string();
        assert!(primary_out.contains("echo primary-line"));
        let split_out = ui.split.as_mut().unwrap().tabs[0].output().to_string();
        assert!(!split_out.contains("echo primary-line"));
    }

    #[test]
    fn closing_last_split_tab_restores_single_pane() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(stub(&cwd, "primary"));
        assert!(ui.open_split(&cwd));
        assert_eq!(ui.focused_pane(), 1);
        assert!(ui.close_tab(0));
        assert!(!ui.split_open());
        assert_eq!(ui.focused_pane(), 0);
        assert_eq!(ui.tabs.len(), 1);
    }

    #[test]
    fn search_navigation_wraps_and_clamps() {
        let mut search = TermSearch::default();
        assert!(!search.open);
        search.open();
        assert!(search.open);
        search.next(3);
        assert_eq!(search.current, 1);
        search.next(3);
        assert_eq!(search.current, 2);
        search.next(3);
        assert_eq!(search.current, 0, "next wraps to the first match");
        search.prev(3);
        assert_eq!(search.current, 2, "previous wraps to the last match");
        search.clamp(1);
        assert_eq!(search.current, 0);
        search.clamp(0);
        assert_eq!(search.current, 0);
        search.close();
        assert!(!search.open);
        assert!(search.query.is_empty());
    }

    #[test]
    fn search_matches_uses_the_query_against_scrollback() {
        let output = "line one\nwarning: unused\nline three warning: again\n";
        let mut search = TermSearch::default();
        search.open();
        search.query = "WARNING".to_string();
        let hits = search.matches(output);
        assert_eq!(hits.len(), 2);
        for (start, end) in &hits {
            assert_eq!(output[*start..*end].to_ascii_lowercase(), "warning");
        }
        search.query = "zzz".to_string();
        assert!(search.matches(output).is_empty());
    }

    #[test]
    fn same_task_reuses_its_tab_and_different_tasks_get_their_own() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        assert!(ui.open_task_reuse(&cwd, "Build", "echo one", true));
        assert_eq!(ui.tabs.len(), 1);
        assert_eq!(ui.tabs[0].task.as_ref().unwrap().label, "Build");
        assert!(ui.open_task_reuse(&cwd, "Serve", "echo two", true));
        assert_eq!(ui.tabs.len(), 2);
        assert_eq!(ui.active, 1);
        assert!(ui.open_task_reuse(&cwd, "Build", "echo three", true));
        assert_eq!(ui.tabs.len(), 2, "the same task reuses its tab");
        assert_eq!(ui.active, 0);
        assert_eq!(ui.tabs[0].term.title, "Build");
        assert_eq!(ui.tabs[0].task.as_ref().unwrap().label, "Build");
        assert!(
            !ui.tabs[0].task.as_ref().unwrap().finished,
            "restarted task is fresh"
        );
        assert!(ui.open_task_reuse(&cwd, "Build", "echo four", false));
        assert_eq!(ui.tabs.len(), 3, "reuse off opens a new tab");
    }

    #[test]
    fn task_output_scanning_replaces_diagnostics_and_merges_into_problems() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(stub(&cwd, "gcc"));
        let state = TaskState::new("gcc", "gcc", &cwd);
        ui.tabs[0].task = Some(state);
        ui.tabs[0].term.inject_output("main.c:2:5: error: bad\n");
        let changed = ui.tabs[0].poll_task();
        assert!(changed);
        assert_eq!(ui.tabs[0].task.as_ref().unwrap().errors, 1);
        assert_eq!(ui.task_problems().len(), 1);
        assert_eq!(ui.task_problems()[0].source.as_deref(), Some("gcc"));

        ui.tabs[0]
            .term
            .inject_output("main.c:3:1: warning: meh\nmain.c:9:2: error: worse\n");
        ui.tabs[0].poll_task();
        let task = ui.tabs[0].task.as_ref().unwrap();
        assert_eq!(task.errors, 2);
        assert_eq!(task.warnings, 1);
        assert_eq!(ui.task_problems().len(), 3);
    }

    #[test]
    fn footer_button_sits_at_the_right_of_the_footer() {
        let footer = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 26.0));
        let button = footer_button_rect(footer);
        assert!(button.right() <= footer.right());
        assert!(button.left() > footer.center().x);
        assert!(footer.contains_rect(button));
    }

    #[test]
    fn toggling_search_uses_the_focused_pane() {
        let cwd = std::env::temp_dir();
        let mut ui = TerminalUi::new(190.0);
        ui.push_tab(stub(&cwd, "primary"));
        ui.open_split(&cwd);
        assert_eq!(ui.focused_pane(), 1);
        ui.toggle_search(1);
        assert!(ui.split.as_ref().unwrap().search.open);
        assert!(!ui.search.open);
        ui.focus_pane(0);
        ui.toggle_search(0);
        assert!(ui.search.open);
        ui.toggle_search(0);
        assert!(!ui.search.open);
    }
}
