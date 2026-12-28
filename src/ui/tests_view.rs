//! Tests panel: the running or most recent test command, its live output and
//! the pass/fail summary, plus the gutter glyphs the editor paints beside a
//! test function.

use crate::icons::{self, Icon};
use crate::test_runner::{MarkState, Summary};
use crate::theme::{self, Theme};
use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Stroke, Ui};

/// What the results panel draws for one test run.
pub struct TestsView<'a> {
    pub label: &'a str,
    pub command: &'a str,
    pub running: bool,
    pub stopped: bool,
    pub success: Option<bool>,
    pub exit_code: Option<i32>,
    pub summary: Summary,
    pub output: &'a [String],
}

#[derive(Default)]
pub struct TestsOutput {
    pub close: bool,
    pub stop: bool,
    pub clear: bool,
}

/// Headline beside the panel title: running state or the parsed counts.
pub fn summary_text(view: &TestsView) -> String {
    if view.running {
        return "running…".to_string();
    }
    if view.command.is_empty() {
        return "No test run yet".to_string();
    }
    if view.stopped {
        return "stopped".to_string();
    }
    let s = view.summary;
    if s.passed > 0 || s.failed > 0 || s.ignored > 0 {
        let mut parts = vec![
            format!("✓ {} passed", s.passed),
            format!("✗ {} failed", s.failed),
        ];
        if s.ignored > 0 {
            parts.push(format!("{} ignored", s.ignored));
        }
        return parts.join(" · ");
    }
    match view.success {
        Some(true) => "✓ passed".to_string(),
        Some(false) => match view.exit_code {
            Some(code) if code != 0 => format!("✗ failed (exit {code})"),
            _ => "✗ failed".to_string(),
        },
        None => "starting…".to_string(),
    }
}

fn summary_color(view: &TestsView, theme: &Theme) -> egui::Color32 {
    if view.running {
        return theme.text_dim;
    }
    if view.stopped {
        return theme.yellow;
    }
    if view.command.is_empty() {
        return theme.text_faint;
    }
    if view.summary.failed > 0 || view.success == Some(false) {
        theme.red
    } else if view.success == Some(true) || view.summary.passed > 0 {
        theme.green
    } else {
        theme.text_faint
    }
}

/// A small square button in the panel header.
fn header_button(ui: &mut Ui, rect: Rect, id: &str, icon: Icon, theme: &Theme) -> bool {
    let hit = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    if hit.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme.wash(14));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(11.0, 11.0)),
        icon,
        if hit.hovered() {
            theme.text
        } else {
            theme.text_dim
        },
        1.2,
    );
    hit.clicked()
}

pub fn show(ui: &mut Ui, view: &TestsView, theme: &Theme) -> TestsOutput {
    let mut out = TestsOutput::default();
    let head = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 30.0));
    ui.allocate_rect(head, Sense::hover());
    ui.painter().text(
        pos2(head.left() + 12.0, head.center().y),
        Align2::LEFT_CENTER,
        "TESTS",
        theme::ui_medium(11.0),
        theme.text_dim,
    );
    let summary = summary_text(view);
    ui.painter().text(
        pos2(head.left() + 78.0, head.center().y),
        Align2::LEFT_CENTER,
        &summary,
        theme::ui_font(11.0),
        summary_color(view, theme),
    );

    let mut right = head.right() - 8.0;
    let close = Rect::from_center_size(pos2(right - 10.0, head.center().y), vec2(20.0, 20.0));
    if header_button(ui, close, "tests-close", Icon::Close, theme) {
        out.close = true;
    }
    right -= 24.0;
    if view.running {
        let stop = Rect::from_center_size(pos2(right - 10.0, head.center().y), vec2(20.0, 20.0));
        if header_button(ui, stop, "tests-stop", Icon::Stop, theme) {
            out.stop = true;
        }
        right -= 24.0;
    }
    if !view.command.is_empty() {
        let clear = Rect::from_center_size(pos2(right - 10.0, head.center().y), vec2(20.0, 20.0));
        if header_button(ui, clear, "tests-clear", Icon::Trash, theme) {
            out.clear = true;
        }
    }
    ui.painter().line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    if view.command.is_empty() {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Run a test from the editor gutter or the command palette")
                    .size(11.5)
                    .color(theme.text_dim),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Ctrl+Shift+R runs the test at the cursor")
                    .size(11.0)
                    .color(theme.text_faint),
            );
        });
        return out;
    }

    let cmd_row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 22.0));
    ui.allocate_rect(cmd_row, Sense::hover());
    let label_text = if view.label.is_empty() {
        "Test run".to_string()
    } else {
        format!("▶ {}", view.label)
    };
    ui.painter().text(
        pos2(cmd_row.left() + 12.0, cmd_row.center().y),
        Align2::LEFT_CENTER,
        &label_text,
        theme::ui_medium(11.0),
        theme.text,
    );
    let label_w = ui
        .painter()
        .layout_no_wrap(label_text.clone(), theme::ui_medium(11.0), theme.text)
        .size()
        .x;
    let cmd_clip = Rect::from_min_max(
        pos2(cmd_row.left() + 20.0 + label_w, cmd_row.top()),
        pos2(cmd_row.right() - 8.0, cmd_row.bottom()),
    );
    let monofont = theme::mono_font(11.0);
    let cmd_galley = ui.painter().with_clip_rect(cmd_clip).layout_no_wrap(
        view.command.to_string(),
        monofont,
        theme.text_dim,
    );
    ui.painter().with_clip_rect(cmd_clip).galley(
        pos2(
            cmd_clip.left(),
            cmd_row.center().y - cmd_galley.size().y * 0.5,
        ),
        cmd_galley,
        theme.text_dim,
    );

    let body = Rect::from_min_max(
        pos2(ui.cursor().left(), ui.cursor().top() + 4.0),
        ui.max_rect().max,
    );
    ui.painter().rect_filled(body, 0.0, theme.bg);
    ui.painter().line_segment(
        [body.left_top(), body.right_top()],
        Stroke::new(1.0, theme.border_soft),
    );
    ui.allocate_rect(
        Rect::from_min_size(body.min, vec2(0.0, 0.0)),
        Sense::hover(),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body.shrink2(vec2(0.0, 2.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let font = theme::mono_font(11.5);
    egui::ScrollArea::vertical()
        .id_salt("tests-output-scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(view.running)
        .show(&mut child, |ui| {
            ui.add_space(4.0);
            let wrap = |line: &str| -> String {
                // Long lines wrap inside the panel instead of running off it.
                line.to_string()
            };
            for line in view.output {
                let color = line_color(line, theme);
                ui.add(
                    egui::Label::new(RichText::new(wrap(line)).font(font.clone()).color(color))
                        .wrap(),
                );
            }
        });
    out
}

/// Colour one output line: failures red, passing test lines green, noise dim.
pub fn line_color(line: &str, theme: &Theme) -> egui::Color32 {
    let t = line.trim();
    if t.contains("FAILED")
        || t.starts_with("error")
        || t.contains("panicked at")
        || t.starts_with("--- FAIL")
        || t.contains("test result: FAILED")
    {
        theme.red
    } else if t.contains("test result: ok")
        || t.starts_with("--- PASS")
        || (t.starts_with("test ") && t.ends_with("... ok"))
        || t.ends_with("... ok")
    {
        theme.green
    } else if t.starts_with("Running ") || t.starts_with("Compiling ") || t.starts_with("Finished ")
    {
        theme.text_dim
    } else if t.is_empty() {
        theme.text_faint
    } else {
        theme.text
    }
}

/// Gutter glyph for a test function: a play triangle when it has not run, a
/// green dot once it passed, red when it failed, an accent ring while it runs.
pub fn paint_marker(
    painter: &egui::Painter,
    rect: Rect,
    state: Option<MarkState>,
    hovered: bool,
    theme: &Theme,
) {
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(3), theme.wash(16));
    }
    let center = rect.center();
    match state {
        Some(MarkState::Passed) => {
            painter.circle_filled(center, 5.0, theme.green);
            icons::paint(painter, rect.shrink(4.5), Icon::Check, theme.bg, 1.4);
        }
        Some(MarkState::Failed) => {
            painter.circle_filled(center, 5.0, theme.red);
            icons::paint(painter, rect.shrink(4.5), Icon::Close, theme.bg, 1.4);
        }
        Some(MarkState::Running) => {
            painter.circle_stroke(center, 4.0, Stroke::new(1.4, theme.yellow));
            painter.circle_filled(center, 1.6, theme.yellow);
        }
        None => {
            let color = if hovered {
                theme.accent
            } else {
                theme.text_faint
            };
            icons::paint(painter, rect.shrink(3.5), Icon::Play, color, 1.4);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view<'a>(
        command: &'a str,
        running: bool,
        success: Option<bool>,
        summary: Summary,
    ) -> TestsView<'a> {
        TestsView {
            label: "adds_two",
            command,
            running,
            stopped: false,
            success,
            exit_code: Some(0),
            summary,
            output: &[],
        }
    }

    #[test]
    fn summary_text_reports_running_passing_and_failing() {
        assert_eq!(
            summary_text(&view("", false, None, Summary::default())),
            "No test run yet"
        );
        assert_eq!(
            summary_text(&view("cargo test adds", true, None, Summary::default())),
            "running…"
        );
        assert_eq!(
            summary_text(&view(
                "cargo test adds",
                false,
                Some(true),
                Summary {
                    passed: 2,
                    failed: 0,
                    ignored: 0
                }
            )),
            "✓ 2 passed · ✗ 0 failed"
        );
        assert_eq!(
            summary_text(&view(
                "cargo test",
                false,
                Some(false),
                Summary {
                    passed: 1,
                    failed: 1,
                    ignored: 0
                }
            )),
            "✓ 1 passed · ✗ 1 failed"
        );
        assert_eq!(
            summary_text(&view("cargo test", false, Some(true), Summary::default())),
            "✓ passed"
        );
    }

    #[test]
    fn output_lines_are_coloured_by_outcome() {
        let theme = crate::theme::DARK;
        assert_eq!(line_color("test a ... FAILED", &theme), theme.red);
        assert_eq!(
            line_color("test result: FAILED. 1 passed; 1 failed", &theme),
            theme.red
        );
        assert_eq!(
            line_color("test result: ok. 2 passed; 0 failed", &theme),
            theme.green
        );
        assert_eq!(line_color("test a ... ok", &theme), theme.green);
        assert_eq!(line_color("random text", &theme), theme.text);
    }
}
