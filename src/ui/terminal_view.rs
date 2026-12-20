use egui::{Margin, RichText, Stroke, Ui, Vec2};

use crate::terminal::Terminal;
use crate::theme::{self, space, Theme};

#[derive(Default)]
pub struct TerminalUi {
    pub term: Option<Terminal>,
    pub visible: bool,
    pub height: f32,
    cached_rev: u64,
    cached: String,
}

impl TerminalUi {
    pub fn new(height: f32) -> Self {
        Self {
            height: height.clamp(150.0, 240.0),
            ..Default::default()
        }
    }

    pub fn open(&mut self, cwd: &std::path::Path) {
        if self.term.is_none() {
            match Terminal::spawn(cwd) {
                Ok(term) => self.term = Some(term),
                Err(_) => self.term = None,
            }
        }
        self.visible = true;
    }

    pub fn close(&mut self) {
        if let Some(term) = self.term.as_mut() {
            term.stop();
        }
        self.term = None;
        self.visible = false;
    }

    pub fn restart(&mut self, cwd: &std::path::Path) {
        let focus = true;
        if let Some(term) = self.term.as_mut() {
            term.stop();
        }
        self.term = Terminal::spawn(cwd).ok();
        if let Some(term) = self.term.as_mut() {
            term.focus = focus;
        }
    }

    pub fn output(&mut self) -> &str {
        let Some(term) = self.term.as_ref() else {
            return "";
        };
        let (rev, text) = term.snapshot();
        if rev != self.cached_rev {
            self.cached = text;
            self.cached_rev = rev;
        }
        &self.cached
    }
}

pub struct TerminalOutcome {
    pub close: bool,
    pub restart: bool,
    pub clear: bool,
    /// Negative when the header is dragged up (panel should grow).
    pub resize_delta: f32,
    pub toggle_size: bool,
}

pub fn show(ui: &mut Ui, state: &mut TerminalUi, theme: &Theme) -> TerminalOutcome {
    let mut out = TerminalOutcome {
        close: false,
        restart: false,
        clear: false,
        resize_delta: 0.0,
        toggle_size: false,
    };
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, theme.panel);
    ui.painter().line_segment(
        [area.left_top(), area.right_top()],
        Stroke::new(1.0, theme.border),
    );

    let tab_h = 34.0;
    let tab_rect = egui::Rect::from_min_max(
        area.left_top(),
        egui::pos2(area.right(), area.top() + tab_h),
    );
    ui.painter().line_segment(
        [tab_rect.left_bottom(), tab_rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    // Active terminal tab, exactly like VS Code's panel tab strip.
    let label = "powershell";
    let tab_w = (label.chars().count() as f32 * 7.0 + 54.0).clamp(120.0, 220.0);
    let active_tab = egui::Rect::from_min_max(
        egui::pos2(tab_rect.left() + 8.0, tab_rect.top() + 6.0),
        egui::pos2(tab_rect.left() + 8.0 + tab_w, tab_rect.bottom()),
    );
    ui.painter().rect_filled(active_tab, 0.0, theme.bg);
    ui.painter().line_segment(
        [active_tab.left_top(), active_tab.right_top()],
        Stroke::new(1.0, theme.accent),
    );
    let (icon_rect, _) = ui.allocate_exact_size(Vec2::ZERO, egui::Sense::hover());
    let _ = icon_rect;
    ui.painter().text(
        egui::pos2(active_tab.left() + 12.0, active_tab.center().y),
        egui::Align2::LEFT_CENTER,
        ">_",
        theme::mono_font(11.0),
        theme.accent,
    );
    ui.painter().text(
        egui::pos2(active_tab.left() + 38.0, active_tab.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        theme::ui_medium(11.5),
        theme.text,
    );

    let mut actions = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(
                egui::pos2(tab_rect.left() + tab_w + 40.0, tab_rect.top()),
                tab_rect.right_bottom(),
            ))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    actions.add_space(space::M);
    if crate::ui::icon_button(
        &mut actions,
        crate::icons::Icon::Close,
        24.0,
        "Close panel",
        theme,
    )
    .clicked()
    {
        out.close = true;
    }
    let expand_icon = if state.height > 300.0 {
        crate::icons::Icon::ChevronDown
    } else {
        crate::icons::Icon::ChevronUp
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
    if crate::ui::icon_button(
        &mut actions,
        crate::icons::Icon::Refresh,
        24.0,
        "Restart shell",
        theme,
    )
    .clicked()
    {
        out.restart = true;
    }
    if crate::ui::icon_button(
        &mut actions,
        crate::icons::Icon::Trash,
        24.0,
        "Clear",
        theme,
    )
    .clicked()
    {
        out.clear = true;
    }

    let output = state.output().to_string();
    let cwd = state
        .term
        .as_ref()
        .map(|t| t.cwd.to_string_lossy().to_string())
        .unwrap_or_default();

    let body_rect = egui::Rect::from_min_max(
        egui::pos2(area.left(), tab_rect.bottom()),
        egui::pos2(area.right(), area.bottom()),
    );
    ui.painter().rect_filled(body_rect, 0.0, theme.bg);
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body.set_min_width(body_rect.width());
    body.set_width(body_rect.width());

    let Some(term) = state.term.as_mut() else {
        body.add_space(space::S);
        body.label(
            RichText::new("Shell unavailable.")
                .size(11.5)
                .color(theme.text_faint),
        );
        return out;
    };

    let row_h = 17.0;
    let scroll = crate::ui::vscroll(&mut body, "terminal-output")
        .auto_shrink([false, false])
        .max_height(body_rect.height())
        .stick_to_bottom(true)
        .vertical_scroll_offset(
            (output.lines().count() as f32 * row_h - body_rect.height() + row_h * 4.0).max(0.0),
        );
    let mut edit_focus = false;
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
                    ui.add(
                        egui::Label::new(
                            RichText::new(&output)
                                .font(theme::mono_font(12.0))
                                .color(theme.text_dim),
                        )
                        .selectable(true)
                        .wrap_mode(egui::TextWrapMode::Wrap),
                    );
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
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut term.input)
                            .id_salt("terminal-input")
                            .frame(egui::Frame::NONE)
                            .desired_width((ui.available_width() - 12.0).max(40.0))
                            .margin(Vec2::new(0.0, 0.0))
                            .align(egui::Align2::LEFT_CENTER)
                            .text_color(theme.text)
                            .font(egui::TextStyle::Monospace),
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
