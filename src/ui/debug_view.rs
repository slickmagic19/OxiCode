//! The Debug panel: breakpoints, call stack, variables, watch expressions and
//! the Debug Console, with a toolbar for start/continue/step/pause/stop.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::dap::{
    console_color, Breakpoint, ConsoleKind, ConsoleLine, DebugStatus, Scope, StackFrame,
    ThreadInfo, Variable,
};
use crate::icons::{self, Icon};
use crate::theme::{self, Theme};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui};

/// What the debug panel draws for the current session.
pub struct DebugView<'a> {
    pub status: DebugStatus,
    pub stopped_reason: Option<&'a str>,
    pub engine: Option<&'a str>,
    pub breakpoints: &'a [Breakpoint],
    pub threads: &'a [ThreadInfo],
    pub frames: &'a [StackFrame],
    pub scopes: &'a [Scope],
    pub variables: &'a HashMap<i64, Vec<Variable>>,
    pub watch: &'a [(String, String)],
    pub console: &'a [ConsoleLine],
    pub message: Option<&'a str>,
    pub selected_frame: Option<i64>,
}

impl<'a> DebugView<'a> {
    fn is_live(&self) -> bool {
        matches!(
            self.status,
            DebugStatus::Starting | DebugStatus::Running | DebugStatus::Stopped
        )
    }
}

/// UI-only state of the debug panel: expanded variables, focus and drafts.
#[derive(Default)]
pub struct DebugUi {
    /// Variables references expanded in the Variables tree.
    pub expanded: HashSet<i64>,
    pub watch_input: String,
    pub watch_focus: bool,
    pub console_input: String,
    pub console_focus: bool,
    pub console_history: Vec<String>,
    pub history_pos: Option<usize>,
}

impl DebugUi {
    /// Forget the expansion state when a new stop replaces the old tree.
    pub fn reset_for_new_stop(&mut self) {
        self.expanded.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugAction {
    Start,
    Continue,
    StepOver,
    StepInto,
    StepOut,
    Pause,
    Stop,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct DebugOutput {
    pub close: bool,
    pub action: Option<DebugAction>,
    /// 0-based line of a breakpoint dot clicked in the list or gutter.
    pub toggle_breakpoint: Option<(PathBuf, u32)>,
    /// 0-based line to enable/disable.
    pub set_breakpoint_enabled: Option<(PathBuf, u32, bool)>,
    /// 0-based line of a breakpoint to delete.
    pub remove_breakpoint: Option<(PathBuf, u32)>,
    /// Jump to `path:line` (1-based line, from a stack frame or breakpoint).
    pub jump: Option<(PathBuf, u32)>,
    pub select_frame: Option<i64>,
    /// A variables reference that was just expanded and is not loaded yet.
    pub load_variables: Option<i64>,
    pub add_watch: Option<String>,
    pub remove_watch: Option<usize>,
    pub evaluate: Option<String>,
    pub clear_console: bool,
    pub create_launch_json: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Start,
    Continue,
    StepOver,
    StepInto,
    StepOut,
    Pause,
    Stop,
    Close,
}

fn paint_glyph(painter: &egui::Painter, rect: Rect, glyph: Glyph, color: Color32) {
    let c = rect.center();
    match glyph {
        Glyph::Start | Glyph::Continue => icons::paint(
            painter,
            Rect::from_center_size(c, vec2(11.0, 11.0)),
            Icon::Play,
            color,
            1.2,
        ),
        Glyph::Stop => icons::paint(
            painter,
            Rect::from_center_size(c, vec2(10.0, 10.0)),
            Icon::Stop,
            color,
            1.2,
        ),
        Glyph::Close => icons::paint(
            painter,
            Rect::from_center_size(c, vec2(10.0, 10.0)),
            Icon::Close,
            color,
            1.3,
        ),
        Glyph::Pause => {
            let h = 9.0;
            let bar = Rect::from_center_size(pos2(c.x - 2.6, c.y), vec2(2.4, h));
            painter.rect_filled(bar, CornerRadius::same(1), color);
            let bar2 = Rect::from_center_size(pos2(c.x + 2.6, c.y), vec2(2.4, h));
            painter.rect_filled(bar2, CornerRadius::same(1), color);
        }
        Glyph::StepOver => {
            let tri = vec![
                pos2(c.x - 4.5, c.y - 4.0),
                pos2(c.x - 4.5, c.y + 4.0),
                pos2(c.x + 0.5, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
            painter.line_segment(
                [pos2(c.x + 3.5, c.y - 4.0), pos2(c.x + 3.5, c.y + 4.0)],
                Stroke::new(1.6, color),
            );
        }
        Glyph::StepInto => {
            painter.line_segment(
                [pos2(c.x, c.y - 4.5), pos2(c.x, c.y + 1.0)],
                Stroke::new(1.6, color),
            );
            let tri = vec![
                pos2(c.x - 4.0, c.y + 0.5),
                pos2(c.x + 4.0, c.y + 0.5),
                pos2(c.x, c.y + 4.5),
            ];
            painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        Glyph::StepOut => {
            painter.line_segment(
                [pos2(c.x, c.y - 1.0), pos2(c.x, c.y + 4.5)],
                Stroke::new(1.6, color),
            );
            let tri = vec![
                pos2(c.x - 4.0, c.y - 0.5),
                pos2(c.x + 4.0, c.y - 0.5),
                pos2(c.x, c.y - 4.5),
            ];
            painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
        }
    }
}

fn tool_button(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    glyph: Glyph,
    enabled: bool,
    theme: &Theme,
) -> bool {
    let hit = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let hovered = enabled && hit.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme.wash(14));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = if enabled {
        if hovered {
            theme.text
        } else {
            theme.text_dim
        }
    } else {
        theme.text_disabled
    };
    paint_glyph(ui.painter(), rect, glyph, color);
    enabled && hit.clicked()
}

fn status_text(view: &DebugView) -> String {
    match view.status {
        DebugStatus::Stopped => match view.stopped_reason.filter(|r| !r.is_empty()) {
            Some(reason) => format!("paused · {reason}"),
            None => "paused".to_string(),
        },
        other => other.label().to_string(),
    }
}

fn status_color(status: DebugStatus, theme: &Theme) -> Color32 {
    match status {
        DebugStatus::Stopped => theme.yellow,
        DebugStatus::Running => theme.green,
        DebugStatus::Starting => theme.accent,
        DebugStatus::Terminated | DebugStatus::Idle => theme.text_faint,
    }
}

pub fn show(ui: &mut Ui, view: &DebugView, state: &mut DebugUi, theme: &Theme) -> DebugOutput {
    let mut out = DebugOutput::default();
    let head = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 30.0));
    ui.allocate_rect(head, Sense::hover());

    ui.painter().text(
        pos2(head.left() + 12.0, head.center().y),
        Align2::LEFT_CENTER,
        "DEBUG",
        theme::ui_medium(11.0),
        theme.text_dim,
    );
    let status = status_text(view);
    ui.painter().text(
        pos2(head.left() + 62.0, head.center().y),
        Align2::LEFT_CENTER,
        &status,
        theme::ui_font(11.0),
        status_color(view.status, theme),
    );
    let status_w = ui
        .painter()
        .layout_no_wrap(status.clone(), theme::ui_font(11.0), theme.text)
        .size()
        .x;
    if let Some(engine) = view.engine {
        ui.painter().text(
            pos2(head.left() + 62.0 + status_w + 10.0, head.center().y),
            Align2::LEFT_CENTER,
            format!("· {engine}"),
            theme::ui_font(10.5),
            theme.text_faint,
        );
    }

    let stopped = view.status == DebugStatus::Stopped;
    let running = matches!(view.status, DebugStatus::Running | DebugStatus::Starting);
    let live = view.is_live();
    let mut x = head.right() - 10.0;
    let btn = |x: f32| Rect::from_center_size(pos2(x, head.center().y), vec2(22.0, 22.0));
    if tool_button(ui, btn(x), "debug-close", Glyph::Close, true, theme) {
        out.close = true;
    }
    x -= 24.0;
    if tool_button(ui, btn(x), "debug-stop", Glyph::Stop, live, theme) {
        out.action = Some(DebugAction::Stop);
    }
    x -= 24.0;
    if tool_button(ui, btn(x), "debug-pause", Glyph::Pause, running, theme) {
        out.action = Some(DebugAction::Pause);
    }
    x -= 24.0;
    if tool_button(ui, btn(x), "debug-step-out", Glyph::StepOut, stopped, theme) {
        out.action = Some(DebugAction::StepOut);
    }
    x -= 24.0;
    if tool_button(
        ui,
        btn(x),
        "debug-step-into",
        Glyph::StepInto,
        stopped,
        theme,
    ) {
        out.action = Some(DebugAction::StepInto);
    }
    x -= 24.0;
    if tool_button(
        ui,
        btn(x),
        "debug-step-over",
        Glyph::StepOver,
        stopped,
        theme,
    ) {
        out.action = Some(DebugAction::StepOver);
    }
    x -= 24.0;
    let start_enabled = !running;
    if behind(&head, x) {
        let glyph = if stopped {
            Glyph::Continue
        } else {
            Glyph::Start
        };
        if tool_button(ui, btn(x), "debug-start", glyph, start_enabled, theme) {
            out.action = Some(if stopped {
                DebugAction::Continue
            } else {
                DebugAction::Start
            });
        }
    }

    ui.painter().line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    let viewport = ui.max_rect();
    let mut body = Rect::from_min_max(pos2(viewport.left(), head.bottom()), viewport.max);
    if body.height() < 10.0 || body.width() < 10.0 {
        return out;
    }

    // A prompt or error strip sits above the columns.
    if let Some(message) = view.message {
        let strip = Rect::from_min_size(body.min, vec2(body.width(), 26.0));
        ui.painter().rect_filled(strip, 0.0, theme.surface);
        ui.painter().line_segment(
            [strip.left_bottom(), strip.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );
        let text_clip = Rect::from_min_max(
            pos2(strip.left() + 10.0, strip.top()),
            pos2(strip.right() - 130.0, strip.bottom()),
        );
        let galley = ui.painter().with_clip_rect(text_clip).layout_no_wrap(
            message.to_string(),
            theme::ui_font(11.0),
            theme.yellow,
        );
        ui.painter().with_clip_rect(text_clip).galley(
            pos2(text_clip.left(), strip.center().y - galley.size().y * 0.5),
            galley,
            theme.yellow,
        );
        if strip.width() > 360.0 && message.to_ascii_lowercase().contains("launch.json") {
            let button = Rect::from_min_size(
                pos2(strip.right() - 126.0, strip.top() + 3.0),
                vec2(116.0, 20.0),
            );
            let hit = ui.interact(
                button,
                ui.scope_id().with("debug-create-launch"),
                Sense::click(),
            );
            let hovered = hit.hovered();
            ui.painter().rect_filled(
                button,
                CornerRadius::same(4),
                if hovered {
                    theme.accent_hover
                } else {
                    theme.accent
                },
            );
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.painter().text(
                button.center(),
                Align2::CENTER_CENTER,
                "Create launch.json",
                theme::ui_medium(10.5),
                Color32::WHITE,
            );
            if hit.clicked() {
                out.create_launch_json = true;
            }
        }
        body = Rect::from_min_max(pos2(body.left(), strip.bottom()), body.max);
    }

    if body.height() < 10.0 || body.width() < 10.0 {
        return out;
    }

    let console_h = (body.height() * 0.34).clamp(64.0, 120.0);
    let columns_h = (body.height() - console_h - 1.0).max(0.0);
    let top = Rect::from_min_max(body.min, pos2(body.right(), body.top() + columns_h));
    let console_rect = Rect::from_min_max(pos2(body.left(), top.bottom() + 1.0), body.max);

    let left_w = (top.width() * 0.30)
        .clamp(200.0, 300.0)
        .min(top.width() * 0.45);
    let mid_w = (top.width() * 0.28)
        .clamp(170.0, 270.0)
        .min((top.width() - left_w) * 0.6);
    let left_rect = Rect::from_min_max(top.min, pos2(top.left() + left_w, top.bottom()));
    let mid_rect = Rect::from_min_max(
        pos2(left_rect.right(), top.top()),
        pos2(left_rect.right() + mid_w, top.bottom()),
    );
    let right_rect = Rect::from_min_max(pos2(mid_rect.right(), top.top()), top.max);

    draw_left(ui, left_rect, view, state, theme, &mut out);
    ui.painter().line_segment(
        [left_rect.right_top(), left_rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    draw_call_stack(ui, mid_rect, view, theme, &mut out);
    ui.painter().line_segment(
        [mid_rect.right_top(), mid_rect.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    draw_variables(ui, right_rect, view, state, theme, &mut out);
    ui.painter().line_segment(
        [console_rect.left_top(), console_rect.right_top()],
        Stroke::new(1.0, theme.border_soft),
    );
    draw_console(ui, console_rect, view, state, theme, &mut out);
    out
}

fn behind(head: &Rect, x: f32) -> bool {
    x - 11.0 > head.left() + 150.0
}

fn child_ui(ui: &mut Ui, rect: Rect) -> Ui {
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    )
}

fn section_header(ui: &mut Ui, title: &str, count: Option<usize>, theme: &Theme) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let painter = ui.painter();
    painter.text(
        pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        theme::ui_medium(10.0),
        theme.text_faint,
    );
    if let Some(count) = count {
        let w = painter
            .layout_no_wrap(title.to_string(), theme::ui_medium(10.0), theme.text_faint)
            .size()
            .x;
        painter.text(
            pos2(rect.left() + 2.0 + w + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            count.to_string(),
            theme::ui_font(10.0),
            theme.text_disabled,
        );
    }
    rect
}

fn hint_row(ui: &mut Ui, text: &str, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 2.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::ui_font(10.5),
        theme.text_faint,
    );
}

fn short_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn draw_left(
    ui: &mut Ui,
    rect: Rect,
    view: &DebugView,
    state: &mut DebugUi,
    theme: &Theme,
    out: &mut DebugOutput,
) {
    let inner = rect.shrink2(vec2(8.0, 6.0));
    let mut child = child_ui(ui, inner);
    egui::ScrollArea::vertical()
        .id_salt("debug-left-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            section_header(ui, "BREAKPOINTS", Some(view.breakpoints.len()), theme);
            if view.breakpoints.is_empty() {
                hint_row(
                    ui,
                    "Click the gutter or press F9 to add a breakpoint",
                    theme,
                );
            }
            for bp in view.breakpoints {
                let (row, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                let resp = crate::ui::pointer(resp);
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(row, CornerRadius::same(3), theme.wash(10));
                }
                let dot_rect = Rect::from_center_size(
                    pos2(row.left() + 10.0, row.center().y),
                    vec2(16.0, 16.0),
                );
                let dot_hit = crate::ui::pointer(ui.interact(
                    dot_rect,
                    ui.scope_id().with(("bp-dot", bp.path.clone(), bp.line)),
                    Sense::click(),
                ));
                let center = dot_rect.center();
                match (bp.enabled, bp.verified) {
                    (true, Some(false)) => {
                        ui.painter()
                            .circle_stroke(center, 4.0, Stroke::new(1.6, theme.red));
                    }
                    (true, _) => {
                        ui.painter().circle_filled(center, 4.5, theme.red);
                    }
                    (false, _) => {
                        ui.painter().circle_stroke(
                            center,
                            4.0,
                            Stroke::new(1.4, theme.text_disabled),
                        );
                    }
                }
                let label = format!("{}:{}", short_name(&bp.path), bp.line + 1);
                let text_clip = Rect::from_min_max(
                    pos2(row.left() + 22.0, row.top()),
                    pos2(row.right() - 24.0, row.bottom()),
                );
                let color = if bp.enabled {
                    theme.text_dim
                } else {
                    theme.text_disabled
                };
                ui.painter().with_clip_rect(text_clip).text(
                    pos2(text_clip.left(), row.center().y),
                    Align2::LEFT_CENTER,
                    &label,
                    theme::mono_font(11.0),
                    color,
                );
                let remove_rect = Rect::from_center_size(
                    pos2(row.right() - 11.0, row.center().y),
                    vec2(18.0, 18.0),
                );
                let remove_hit = ui.interact(
                    remove_rect,
                    ui.scope_id().with(("bp-remove", bp.path.clone(), bp.line)),
                    Sense::click(),
                );
                let hovered = remove_hit.hovered();
                if hovered {
                    ui.painter()
                        .rect_filled(remove_rect, CornerRadius::same(3), theme.wash(14));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(remove_rect.center(), vec2(9.0, 9.0)),
                    Icon::Close,
                    if hovered {
                        theme.text
                    } else {
                        theme.text_faint
                    },
                    1.2,
                );
                if dot_hit.clicked() {
                    out.set_breakpoint_enabled = Some((bp.path.clone(), bp.line, !bp.enabled));
                } else if remove_hit.clicked() {
                    out.remove_breakpoint = Some((bp.path.clone(), bp.line));
                } else if resp.clicked() {
                    out.jump = Some((bp.path.clone(), bp.line + 1));
                }
            }

            ui.add_space(6.0);
            section_header(ui, "WATCH", None, theme);
            if view.watch.is_empty() {
                hint_row(ui, "No watch expressions", theme);
            }
            for (idx, (expr, value)) in view.watch.iter().enumerate() {
                let (row, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                let remove_rect = Rect::from_center_size(
                    pos2(row.right() - 8.0, row.center().y),
                    vec2(16.0, 16.0),
                );
                let remove_hit = ui.interact(
                    remove_rect,
                    ui.scope_id().with(("watch-remove", idx)),
                    Sense::click(),
                );
                let hovered = remove_hit.hovered();
                if hovered {
                    ui.painter()
                        .rect_filled(remove_rect, CornerRadius::same(3), theme.wash(14));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(remove_rect.center(), vec2(8.0, 8.0)),
                    Icon::Close,
                    if hovered {
                        theme.text
                    } else {
                        theme.text_disabled
                    },
                    1.1,
                );
                if remove_hit.clicked() {
                    out.remove_watch = Some(idx);
                }
                let clip = Rect::from_min_max(
                    pos2(row.left() + 2.0, row.top()),
                    pos2(row.right() - 22.0, row.bottom()),
                );
                let shown = if value.is_empty() {
                    expr.clone()
                } else {
                    format!("{expr} = {value}")
                };
                let color = if value.starts_with("<error") {
                    theme.red
                } else {
                    theme.text_dim
                };
                ui.painter().with_clip_rect(clip).text(
                    pos2(clip.left(), row.center().y),
                    Align2::LEFT_CENTER,
                    &shown,
                    theme::mono_font(10.5),
                    color,
                );
            }
            let width = ui.available_width();
            let resp = crate::ui::field(
                ui,
                width,
                &mut state.watch_input,
                crate::ui::Field::new("debug-watch-input", 10.5, theme)
                    .hint("Add watch expression…"),
                theme,
            );
            if state.watch_focus {
                resp.request_focus();
                state.watch_focus = false;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let expr = state.watch_input.trim().to_string();
                if !expr.is_empty() {
                    out.add_watch = Some(expr);
                    state.watch_input.clear();
                }
            }
        });
}

fn draw_call_stack(
    ui: &mut Ui,
    rect: Rect,
    view: &DebugView,
    theme: &Theme,
    out: &mut DebugOutput,
) {
    let inner = rect.shrink2(vec2(8.0, 6.0));
    let mut child = child_ui(ui, inner);
    section_header(&mut child, "CALL STACK", Some(view.frames.len()), theme);
    egui::ScrollArea::vertical()
        .id_salt("debug-stack-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            if view.frames.is_empty() {
                let hint = if view.status == DebugStatus::Stopped {
                    "No stack frames"
                } else {
                    "Paused frames appear here"
                };
                hint_row(ui, hint, theme);
                return;
            }
            if view.threads.len() > 1 {
                for thread in view.threads {
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
                    ui.painter().text(
                        pos2(row.left() + 2.0, row.center().y),
                        Align2::LEFT_CENTER,
                        &thread.name,
                        theme::ui_medium(10.0),
                        theme.text_faint,
                    );
                }
            }
            for frame in view.frames {
                let (row, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                let selected = view.selected_frame == Some(frame.id);
                if selected {
                    ui.painter()
                        .rect_filled(row, CornerRadius::same(3), theme.accent_soft);
                } else if resp.hovered() {
                    ui.painter()
                        .rect_filled(row, CornerRadius::same(3), theme.wash(10));
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let clip = Rect::from_min_max(
                    pos2(row.left() + 4.0, row.top()),
                    pos2(row.right() - 4.0, row.bottom()),
                );
                let label = match &frame.path {
                    Some(path) => format!("{}  {}:{}", frame.name, short_name(path), frame.line),
                    None => format!("{}  :{}", frame.name, frame.line),
                };
                ui.painter().with_clip_rect(clip).text(
                    pos2(clip.left(), row.center().y),
                    Align2::LEFT_CENTER,
                    &label,
                    theme::mono_font(11.0),
                    if selected { theme.text } else { theme.text_dim },
                );
                if resp.clicked() {
                    out.select_frame = Some(frame.id);
                    if let Some(path) = &frame.path {
                        out.jump = Some((path.clone(), frame.line));
                    }
                }
            }
        });
}

fn draw_variables(
    ui: &mut Ui,
    rect: Rect,
    view: &DebugView,
    state: &mut DebugUi,
    theme: &Theme,
    out: &mut DebugOutput,
) {
    let inner = rect.shrink2(vec2(8.0, 6.0));
    let mut child = child_ui(ui, inner);
    section_header(&mut child, "VARIABLES", Some(view.scopes.len()), theme);
    egui::ScrollArea::vertical()
        .id_salt("debug-variables-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            if view.scopes.is_empty() {
                let hint = if view.status == DebugStatus::Stopped {
                    "No variable scopes"
                } else {
                    "Variables appear here when paused"
                };
                hint_row(ui, hint, theme);
                return;
            }
            for scope in view.scopes {
                draw_scope_row(ui, scope, 0, view, state, theme, out);
            }
        });
}

fn chevron_rect(row: Rect) -> Rect {
    Rect::from_center_size(pos2(row.left() + 7.0, row.center().y), vec2(12.0, 12.0))
}

fn draw_scope_row(
    ui: &mut Ui,
    scope: &Scope,
    depth: usize,
    view: &DebugView,
    state: &mut DebugUi,
    theme: &Theme,
    out: &mut DebugOutput,
) {
    let reference = scope.variables_reference;
    let open = state.expanded.contains(&reference);
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
    let resp = crate::ui::pointer(resp);
    if resp.hovered() {
        ui.painter()
            .rect_filled(row, CornerRadius::same(3), theme.wash(10));
    }
    let chev = chevron_rect(row);
    if reference != 0 {
        icons::paint(
            ui.painter(),
            chev.shrink(2.0),
            if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            theme.text_faint,
            1.3,
        );
    }
    ui.painter().text(
        pos2(row.left() + 20.0, row.center().y),
        Align2::LEFT_CENTER,
        &scope.name,
        theme::ui_medium(11.0),
        theme.text_dim,
    );
    if resp.clicked() && reference != 0 {
        toggle_expanded(reference, view, state, out);
        return;
    }
    if !open || reference == 0 {
        return;
    }
    match view.variables.get(&reference) {
        None => hint_row(ui, "Loading…", theme),
        Some(vars) if vars.is_empty() => hint_row(ui, "No variables", theme),
        Some(vars) => draw_variable_list(ui, vars, depth + 1, view, state, theme, out),
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_variable_list(
    ui: &mut Ui,
    vars: &[Variable],
    depth: usize,
    view: &DebugView,
    state: &mut DebugUi,
    theme: &Theme,
    out: &mut DebugOutput,
) {
    let indent = 14.0 + depth as f32 * 12.0;
    for var in vars {
        let reference = var.variables_reference;
        let open = reference != 0 && state.expanded.contains(&reference);
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
        let resp = crate::ui::pointer(resp);
        if resp.hovered() {
            ui.painter()
                .rect_filled(row, CornerRadius::same(3), theme.wash(8));
        }
        if reference != 0 {
            let chev = Rect::from_center_size(
                pos2(row.left() + indent - 6.0, row.center().y),
                vec2(12.0, 12.0),
            );
            icons::paint(
                ui.painter(),
                chev.shrink(2.0),
                if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                theme.text_faint,
                1.3,
            );
        }
        let clip = Rect::from_min_max(
            pos2(row.left() + indent + 4.0, row.top()),
            pos2(row.right() - 4.0, row.bottom()),
        );
        let label = format!("{} = {}", var.name, var.value);
        ui.painter().with_clip_rect(clip).text(
            pos2(clip.left(), row.center().y),
            Align2::LEFT_CENTER,
            &label,
            theme::mono_font(10.5),
            if open { theme.text } else { theme.text_dim },
        );
        if resp.clicked() && reference != 0 {
            toggle_expanded(reference, view, state, out);
        }
        if open && reference != 0 {
            match view.variables.get(&reference) {
                None => {
                    let (hint, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 19.0), Sense::hover());
                    ui.painter().text(
                        pos2(hint.left() + indent + 12.0, hint.center().y),
                        Align2::LEFT_CENTER,
                        "Loading…",
                        theme::ui_font(10.0),
                        theme.text_faint,
                    );
                }
                Some(children) if !children.is_empty() => {
                    if depth < 4 {
                        draw_variable_list(ui, children, depth + 1, view, state, theme, out);
                    }
                }
                Some(_) => {}
            }
        }
    }
}

fn toggle_expanded(reference: i64, view: &DebugView, state: &mut DebugUi, out: &mut DebugOutput) {
    if state.expanded.contains(&reference) {
        state.expanded.remove(&reference);
    } else {
        state.expanded.insert(reference);
        if !view.variables.contains_key(&reference) {
            out.load_variables = Some(reference);
        }
    }
}

fn draw_console(
    ui: &mut Ui,
    rect: Rect,
    view: &DebugView,
    state: &mut DebugUi,
    theme: &Theme,
    out: &mut DebugOutput,
) {
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 22.0));
    ui.painter().text(
        pos2(head.left() + 10.0, head.center().y),
        Align2::LEFT_CENTER,
        "DEBUG CONSOLE",
        theme::ui_medium(10.0),
        theme.text_faint,
    );
    let clear =
        Rect::from_center_size(pos2(head.right() - 14.0, head.center().y), vec2(20.0, 18.0));
    let clear_hit = crate::ui::pointer(ui.interact(
        clear,
        ui.scope_id().with("debug-console-clear"),
        Sense::click(),
    ));
    if clear_hit.hovered() {
        ui.painter()
            .rect_filled(clear, CornerRadius::same(3), theme.wash(14));
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(clear.center(), vec2(10.0, 10.0)),
        Icon::Trash,
        if clear_hit.hovered() {
            theme.text
        } else {
            theme.text_faint
        },
        1.2,
    );
    if clear_hit.clicked() {
        out.clear_console = true;
    }

    let input_h = 28.0;
    let log_rect = Rect::from_min_max(
        pos2(rect.left(), head.bottom()),
        pos2(rect.right(), (rect.bottom() - input_h).max(head.bottom())),
    );
    let mut log_ui = child_ui(ui, log_rect.shrink2(vec2(8.0, 2.0)));
    egui::ScrollArea::vertical()
        .id_salt("debug-console-scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(&mut log_ui, |ui| {
            if view.console.is_empty() {
                ui.label(
                    RichText::new("Debug adapter output and evaluated expressions appear here")
                        .size(10.5)
                        .color(theme.text_faint),
                );
                return;
            }
            for line in view.console {
                let color = console_color(line.kind, theme);
                let prefix = match line.kind {
                    ConsoleKind::Input => "",
                    ConsoleKind::Error => "! ",
                    _ => "",
                };
                ui.add(egui::Label::new(
                    RichText::new(format!("{prefix}{}", line.text))
                        .font(theme::mono_font(10.5))
                        .color(color),
                ));
            }
        });

    let input_rect = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.bottom() - input_h + 1.0),
        pos2(rect.right() - 8.0, rect.bottom() - 1.0),
    );
    let mut input_ui = child_ui(ui, input_rect);
    let width = input_ui.available_width();
    let field = crate::ui::Field::new("debug-console-input", 10.5, theme)
        .hint("Evaluate expression… (Enter)");
    let resp = crate::ui::field(&mut input_ui, width, &mut state.console_input, field, theme);
    if state.console_focus {
        resp.request_focus();
        state.console_focus = false;
    }
    if resp.has_focus() {
        let up = input_ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
        let down = input_ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
        if up && !state.console_history.is_empty() {
            let pos = match state.history_pos {
                Some(0) => 0,
                Some(p) => p.saturating_sub(1),
                None => state.console_history.len() - 1,
            };
            state.history_pos = Some(pos);
            state.console_input = state.console_history[pos].clone();
        } else if down {
            if let Some(pos) = state.history_pos {
                if pos + 1 < state.console_history.len() {
                    state.history_pos = Some(pos + 1);
                    state.console_input = state.console_history[pos + 1].clone();
                } else {
                    state.history_pos = None;
                    state.console_input.clear();
                }
            }
        }
    }
    if resp.lost_focus() && input_ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let expr = state.console_input.trim().to_string();
        if !expr.is_empty() {
            out.evaluate = Some(expr.clone());
            state.console_history.push(expr);
            state.history_pos = None;
            state.console_input.clear();
        }
        state.console_focus = true;
    }
}
