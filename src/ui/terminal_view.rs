use egui::{pos2, vec2, Align, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2};

use crate::icons::{self, Icon};
use crate::terminal::Terminal;
use crate::theme::{self, space, Theme};

/// One terminal session: its process, its scrollback cache and its tab title.
pub struct TermTab {
    pub term: Terminal,
    cached_rev: u64,
    cached: String,
}

impl TermTab {
    pub fn new(term: Terminal) -> Self {
        Self {
            term,
            cached_rev: u64::MAX,
            cached: String::new(),
        }
    }

    pub fn title(&self) -> &str {
        &self.term.title
    }

    pub fn output(&mut self) -> &str {
        let (rev, text) = self.term.snapshot();
        if rev != self.cached_rev {
            self.cached = text;
            self.cached_rev = rev;
        }
        &self.cached
    }
}

#[derive(Default)]
pub struct TerminalUi {
    pub tabs: Vec<TermTab>,
    pub active: usize,
    pub visible: bool,
    pub height: f32,
    spawn_failed: bool,
}

impl TerminalUi {
    pub fn new(height: f32) -> Self {
        Self {
            height: height.clamp(150.0, 240.0),
            ..Default::default()
        }
    }

    pub fn open(&mut self, cwd: &std::path::Path) {
        if self.tabs.is_empty() {
            match Terminal::spawn(cwd) {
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
        let title = next_shell_title(&self.tabs);
        match Terminal::spawn_titled(cwd, &title) {
            Ok(term) => {
                self.push_tab(TermTab::new(term));
                self.spawn_failed = false;
                true
            }
            Err(_) => {
                self.spawn_failed = true;
                false
            }
        }
    }

    /// Open a terminal tab that runs `command` in `cwd` straight away.
    pub fn open_task(&mut self, cwd: &std::path::Path, title: &str, command: &str) -> bool {
        match Terminal::spawn_titled(cwd, title) {
            Ok(mut term) => {
                term.run(command);
                self.push_tab(TermTab::new(term));
                self.spawn_failed = false;
                true
            }
            Err(_) => {
                self.spawn_failed = true;
                false
            }
        }
    }

    pub fn push_tab(&mut self, tab: TermTab) {
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.visible = true;
    }

    pub fn select(&mut self, idx: usize) -> bool {
        if idx < self.tabs.len() {
            self.active = idx;
            true
        } else {
            false
        }
    }

    pub fn next_tab(&mut self) {
        if self.tabs.len() > 1 {
            self.active = (self.active + 1) % self.tabs.len();
        }
    }

    pub fn prev_tab(&mut self) {
        if self.tabs.len() > 1 {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        }
    }

    /// Close one tab. The neighbouring tab takes its place when it was active.
    pub fn close_tab(&mut self, idx: usize) -> bool {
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

    /// Close the whole panel: stop every shell and drop the tab list.
    pub fn close(&mut self) {
        for tab in self.tabs.iter_mut() {
            tab.term.stop();
        }
        self.tabs.clear();
        self.active = 0;
        self.spawn_failed = false;
        self.visible = false;
    }

    /// Restart every session in `cwd`, keeping each tab's caption.
    pub fn restart(&mut self, cwd: &std::path::Path) {
        for tab in self.tabs.iter_mut() {
            tab.term.stop();
        }
        let titles: Vec<String> = self.tabs.iter().map(|t| t.term.title.clone()).collect();
        let mut fresh = Vec::with_capacity(titles.len());
        for title in titles {
            if let Ok(term) = Terminal::spawn_titled(cwd, &title) {
                fresh.push(TermTab::new(term));
            }
        }
        if fresh.is_empty() && self.visible {
            if let Ok(term) = Terminal::spawn(cwd) {
                fresh.push(TermTab::new(term));
            }
        }
        self.tabs = fresh;
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
    }

    pub fn clear_active(&mut self) {
        if let Some(tab) = self.tabs.get(self.active) {
            tab.term.clear();
        }
    }

    pub fn active_term(&self) -> Option<&Terminal> {
        self.tabs.get(self.active).map(|t| &t.term)
    }

    pub fn output(&mut self) -> &str {
        match self.tabs.get_mut(self.active) {
            Some(tab) => tab.output(),
            None => "",
        }
    }
}

/// First unused shell name: `powershell`, then `powershell 2`, `powershell 3`, …
pub fn next_shell_title(tabs: &[TermTab]) -> String {
    let base = crate::terminal::default_title();
    let taken = |name: &str| tabs.iter().any(|t| t.term.title == name);
    if !taken(&base) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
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
    /// A tab was picked or its close button clicked.
    pub select_tab: Option<usize>,
    pub close_tab: Option<usize>,
    /// A link in the output was clicked.
    pub open_link: Option<crate::links::LinkTarget>,
}

pub fn show(ui: &mut Ui, state: &mut TerminalUi, theme: &Theme) -> TerminalOutcome {
    let mut out = TerminalOutcome {
        close: false,
        restart: false,
        clear: false,
        resize_delta: 0.0,
        toggle_size: false,
        new_tab: false,
        run_task: false,
        select_tab: None,
        close_tab: None,
        open_link: None,
    };
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, theme.panel);
    ui.painter().line_segment(
        [area.left_top(), area.right_top()],
        Stroke::new(1.0, theme.border),
    );

    let tab_h = 34.0;
    let tab_rect = Rect::from_min_max(area.left_top(), pos2(area.right(), area.top() + tab_h));
    ui.painter().line_segment(
        [tab_rect.left_bottom(), tab_rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    // Terminal tabs, exactly like VS Code's panel tab strip.
    let actions_w = 6.0 * 24.0 + 22.0;
    let strip_rect = Rect::from_min_max(
        pos2(tab_rect.left() + 8.0, tab_rect.top()),
        pos2(
            (tab_rect.right() - actions_w).max(tab_rect.left() + 90.0),
            tab_rect.bottom(),
        ),
    );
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
        let (clicked, closed) = tab_item(&mut strip, i, &title, active, tab_h - 6.0, theme);
        if closed {
            out.close_tab = Some(i);
        } else if clicked {
            out.select_tab = Some(i);
        }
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
    if crate::ui::icon_button(&mut actions, Icon::Plus, 24.0, "New terminal", theme).clicked() {
        out.new_tab = true;
    }

    let body_rect = Rect::from_min_max(
        pos2(area.left(), tab_rect.bottom()),
        pos2(area.right(), area.bottom()),
    );
    ui.painter().rect_filled(body_rect, 0.0, theme.bg);
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    body.set_min_width(body_rect.width());
    body.set_width(body_rect.width());

    if state.tabs.is_empty() {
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

    let Some(tab) = state.tabs.get_mut(state.active) else {
        return out;
    };
    let output = tab.output().to_string();
    let cwd = tab.term.cwd.to_string_lossy().to_string();

    let row_h = 17.0;
    let scroll = crate::ui::vscroll(&mut body, "terminal-output")
        .auto_shrink([false, false])
        .max_height(body_rect.height())
        .stick_to_bottom(true)
        .vertical_scroll_offset(
            (output.lines().count() as f32 * row_h - body_rect.height() + row_h * 4.0).max(0.0),
        );
    let mut edit_focus = false;
    let term = &mut tab.term;
    egui::Frame::new()
        .inner_margin(Margin::symmetric(space::M as i8, space::XS as i8))
        .show(&mut body, |ui| {
            scroll.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                if output.is_empty() {
                    ui.label(
                        RichText::new("Windows PowerShell")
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
                    let (job, links) =
                        crate::links::linkified_job(&output, base, theme.accent, width);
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
                        out.open_link = Some(target);
                    }
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
                    let font = theme::mono_font(12.5);
                    ui.label(RichText::new("PS").font(font.clone()).color(theme.accent));
                    ui.label(RichText::new(" ").font(font.clone()).color(theme.text_dim));
                    ui.label(
                        RichText::new(crate::design::ellipsize(&cwd, 420.0, 6.0))
                            .font(font.clone())
                            .color(theme.text_dim),
                    );
                    ui.label(RichText::new("> ").font(font.clone()).color(theme.text_dim));
                    let (line, _) = ui.allocate_exact_size(
                        vec2((ui.available_width() - 12.0).max(40.0), 18.0),
                        Sense::hover(),
                    );
                    let edit = crate::ui::input(
                        ui,
                        line,
                        &mut term.input,
                        crate::ui::Field::new("terminal-input", 12.5, theme).mono(),
                    );
                    if term.focus {
                        edit.request_focus();
                        term.focus = false;
                    }
                    edit_focus = edit.has_focus() || edit.lost_focus();
                });
                ui.add_space(space::S);
            });
        });

    if edit_focus {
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
        }
    }

    out
}

/// One tab in the terminal strip: icon, caption and its own close button.
fn tab_item(
    ui: &mut Ui,
    index: usize,
    title: &str,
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
        ui.scope_id().with(("terminal-tab-close", index, title)),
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
}
