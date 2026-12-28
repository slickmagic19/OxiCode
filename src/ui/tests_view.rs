//! Tests panel: the Test Explorer tree (files -> tests with live status), the
//! running or most recent test command, its live output and the pass/fail
//! summary, plus the gutter glyphs the editor paints beside a test function.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::icons::{self, Icon};
use crate::test_runner::{filter_tree, MarkState, Summary, TestFile, TestFn, TestTree};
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

/// What the explorer pane needs: the discovered workspace tree plus its UI
/// state (filter text, collapsed files, watch mode indicator).
pub struct ExplorerState<'a> {
    pub tree: &'a TestTree,
    pub filter: &'a mut String,
    pub collapsed: &'a mut HashSet<PathBuf>,
    pub watch: bool,
    pub watch_waiting: bool,
}

/// A run requested from the explorer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestRequest {
    Test {
        path: PathBuf,
        name: String,
        line: usize,
    },
    File {
        path: PathBuf,
    },
    All,
}

#[derive(Default)]
pub struct TestsOutput {
    pub close: bool,
    pub stop: bool,
    pub clear: bool,
    pub toggle_watch: bool,
    pub refresh: bool,
    pub run: Option<TestRequest>,
    pub jump: Option<(PathBuf, usize)>,
    pub open_link: Option<crate::links::LinkTarget>,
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
    header_button_style(ui, rect, id, icon, false, theme)
}

fn header_button_style(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    icon: Icon,
    active: bool,
    theme: &Theme,
) -> bool {
    let hit = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    if hit.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(4),
            if active {
                theme.accent_soft
            } else {
                theme.wash(14)
            },
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme.accent_soft);
    }
    let color = if active {
        theme.accent
    } else if hit.hovered() {
        theme.text
    } else {
        theme.text_dim
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(11.0, 11.0)),
        icon,
        color,
        1.2,
    );
    hit.clicked()
}

pub fn show(ui: &mut Ui, view: &TestsView, theme: &Theme) -> TestsOutput {
    show_inner(ui, view, None, theme)
}

/// Draw the Tests panel with the Test Explorer tree on the left and the run
/// output on the right.
pub fn show_explorer(
    ui: &mut Ui,
    view: &TestsView,
    explorer: &mut ExplorerState,
    theme: &Theme,
) -> TestsOutput {
    show_inner(ui, view, Some(explorer), theme)
}

fn show_inner(
    ui: &mut Ui,
    view: &TestsView,
    explorer: Option<&mut ExplorerState>,
    theme: &Theme,
) -> TestsOutput {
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
    let (watch_on, watch_waiting) = explorer
        .as_deref()
        .map(|e| (e.watch, e.watch_waiting))
        .unwrap_or((false, false));
    if watch_on {
        let summary_w = ui
            .painter()
            .layout_no_wrap(summary.clone(), theme::ui_font(11.0), theme.text)
            .size()
            .x;
        let label = if watch_waiting {
            "● watch · rerun pending"
        } else {
            "● watch on"
        };
        ui.painter().text(
            pos2(head.left() + 78.0 + summary_w + 14.0, head.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::ui_medium(10.0),
            theme.accent,
        );
    }

    let mut right = head.right() - 8.0;
    let close = Rect::from_center_size(pos2(right - 10.0, head.center().y), vec2(20.0, 20.0));
    if header_button(ui, close, "tests-close", Icon::Close, theme) {
        out.close = true;
    }
    right -= 24.0;
    if view.running || watch_on {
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
        right -= 24.0;
    }
    if explorer.is_some() {
        let watch = Rect::from_center_size(pos2(right - 10.0, head.center().y), vec2(20.0, 20.0));
        if header_button_style(ui, watch, "tests-watch", Icon::Clock, watch_on, theme) {
            out.toggle_watch = true;
        }
        right -= 24.0;
        let run_all = Rect::from_center_size(pos2(right - 10.0, head.center().y), vec2(20.0, 20.0));
        if header_button(ui, run_all, "tests-run-all", Icon::Play, theme) {
            out.run = Some(TestRequest::All);
        }
    }
    ui.painter().line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );

    let viewport = ui.max_rect();
    let body = Rect::from_min_max(pos2(viewport.left(), head.bottom()), viewport.max);
    let mut output_rect = body;
    if let Some(exp) = explorer {
        let width = (body.width() * 0.3)
            .clamp(220.0, 300.0)
            .min(body.width() * 0.5);
        let pane = Rect::from_min_max(body.min, pos2(body.left() + width, body.bottom()));
        output_rect = Rect::from_min_max(pos2(pane.right(), body.top()), body.max);
        draw_explorer(ui, pane, exp, theme, &mut out);
        ui.painter().line_segment(
            [pane.right_top(), pane.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );
    }
    out.open_link = draw_output(ui, output_rect, view, theme);
    out
}

fn draw_output(
    ui: &mut Ui,
    rect: Rect,
    view: &TestsView,
    theme: &Theme,
) -> Option<crate::links::LinkTarget> {
    if view.command.is_empty() {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        child.add_space(18.0);
        child.label(
            RichText::new("Run a test from the explorer, gutter or command palette")
                .size(11.5)
                .color(theme.text_dim),
        );
        child.add_space(4.0);
        child.label(
            RichText::new("Ctrl+Shift+R runs the test at the cursor")
                .size(11.0)
                .color(theme.text_faint),
        );
        return None;
    }

    let cmd_row = Rect::from_min_size(rect.min, vec2(rect.width(), 22.0));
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

    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 26.0), rect.max);
    ui.painter().rect_filled(body, 0.0, theme.bg);
    ui.painter().line_segment(
        [body.left_top(), body.right_top()],
        Stroke::new(1.0, theme.border_soft),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body.shrink2(vec2(0.0, 2.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let font = theme::mono_font(11.5);
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("tests-output-scroll")
        .auto_shrink([false, false])
        .stick_to_bottom(view.running)
        .show(&mut child, |ui| {
            ui.add_space(4.0);
            for (idx, line) in view.output.iter().enumerate() {
                let color = line_color(line, theme);
                let base = egui::TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                };
                let (job, links) = crate::links::linkified_job(
                    line,
                    base,
                    theme.accent,
                    ui.available_width().max(40.0),
                );
                let galley = ui.painter().layout_job(job);
                let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
                if let Some(target) = crate::links::overlay_links(
                    ui,
                    resp.rect.min,
                    &galley,
                    &links,
                    theme,
                    &format!("tests-link-{idx}"),
                ) {
                    clicked = Some(target);
                }
            }
        });
    clicked
}

fn draw_explorer(
    ui: &mut Ui,
    rect: Rect,
    exp: &mut ExplorerState,
    theme: &Theme,
    out: &mut TestsOutput,
) {
    let inner = rect.shrink2(vec2(8.0, 6.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let filter = &mut *exp.filter;
    child.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let field_w = (ui.available_width() - 26.0).max(40.0);
        crate::ui::field(
            ui,
            field_w,
            filter,
            crate::ui::Field::new("tests-explorer-filter", 11.0, theme).hint("Filter tests…"),
            theme,
        );
        if crate::ui::icon_button(ui, Icon::Refresh, 22.0, "Rescan tests", theme).clicked() {
            out.refresh = true;
        }
    });
    child.add_space(4.0);
    let visible = filter_tree(exp.tree, exp.filter);
    let filtering = !exp.filter.trim().is_empty();
    let collapsed = &mut *exp.collapsed;
    let empty_tree = exp.tree.files.is_empty();
    egui::ScrollArea::vertical()
        .id_salt("tests-explorer-scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            if empty_tree {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("No tests found in this workspace")
                        .size(11.0)
                        .color(theme.text_faint),
                );
                return;
            }
            if visible.files.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("No tests match the filter")
                        .size(11.0)
                        .color(theme.text_faint),
                );
                return;
            }
            for file in &visible.files {
                draw_file_row(ui, file, collapsed, filtering, theme, out);
            }
            ui.add_space(6.0);
        });
}

fn draw_file_row(
    ui: &mut Ui,
    file: &TestFile,
    collapsed: &mut HashSet<PathBuf>,
    filtering: bool,
    theme: &Theme,
    out: &mut TestsOutput,
) {
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    let play_rect =
        Rect::from_center_size(pos2(row.right() - 12.0, row.center().y), vec2(18.0, 18.0));
    let main_rect = Rect::from_min_max(row.min, pos2(row.right() - 24.0, row.max.y));
    let main = ui.interact(
        main_rect,
        ui.scope_id().with(("tests-file", &file.path)),
        Sense::click(),
    );
    let play = ui.interact(
        play_rect,
        ui.scope_id().with(("tests-file-play", &file.path)),
        Sense::click(),
    );
    if main.hovered() || play.hovered() {
        ui.painter()
            .rect_filled(row, CornerRadius::same(4), theme.wash(12));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let is_collapsed = !filtering && collapsed.contains(&file.path);
    let chevron = if is_collapsed {
        Icon::ChevronRight
    } else {
        Icon::ChevronDown
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(row.left() + 9.0, row.center().y), vec2(10.0, 10.0)),
        chevron,
        theme.text_dim,
        1.3,
    );
    let count = file.tests.len().to_string();
    let count_galley = ui
        .painter()
        .layout_no_wrap(count, theme::ui_font(10.0), theme.text_faint);
    let count_x = play_rect.left() - 6.0 - count_galley.size().x;
    ui.painter().galley(
        pos2(count_x, row.center().y - count_galley.size().y * 0.5),
        count_galley,
        theme.text_faint,
    );
    let text_rect = Rect::from_min_max(
        pos2(row.left() + 20.0, row.top()),
        pos2(count_x - 6.0, row.bottom()),
    );
    let galley = ui.painter().with_clip_rect(text_rect).layout_no_wrap(
        file.rel.clone(),
        theme::ui_medium(11.0),
        theme.text,
    );
    ui.painter().with_clip_rect(text_rect).galley(
        pos2(text_rect.left(), row.center().y - galley.size().y * 0.5),
        galley,
        theme.text,
    );
    icons::paint(
        ui.painter(),
        play_rect.shrink(4.0),
        Icon::Play,
        if play.hovered() {
            theme.accent
        } else {
            theme.text_dim
        },
        1.3,
    );
    if main.clicked() && !filtering && !collapsed.remove(&file.path) {
        collapsed.insert(file.path.clone());
    }
    if play.clicked() {
        out.run = Some(TestRequest::File {
            path: file.path.clone(),
        });
    }
    if is_collapsed {
        return;
    }
    for t in &file.tests {
        draw_test_row(ui, file, t, theme, out);
    }
}

fn paint_status(
    painter: &egui::Painter,
    center: egui::Pos2,
    state: Option<MarkState>,
    theme: &Theme,
) {
    match state {
        Some(MarkState::Passed) => {
            painter.circle_filled(center, 4.5, theme.green);
            icons::paint(
                painter,
                Rect::from_center_size(center, vec2(9.0, 9.0)),
                Icon::Check,
                theme.bg,
                1.3,
            );
        }
        Some(MarkState::Failed) => {
            painter.circle_filled(center, 4.5, theme.red);
            icons::paint(
                painter,
                Rect::from_center_size(center, vec2(9.0, 9.0)),
                Icon::Close,
                theme.bg,
                1.3,
            );
        }
        Some(MarkState::Running) => {
            painter.circle_stroke(center, 4.0, Stroke::new(1.4, theme.yellow));
            painter.circle_filled(center, 1.6, theme.yellow);
        }
        None => {
            painter.circle_stroke(center, 3.2, Stroke::new(1.2, theme.text_faint));
        }
    }
}

fn draw_test_row(ui: &mut Ui, file: &TestFile, t: &TestFn, theme: &Theme, out: &mut TestsOutput) {
    let width = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
    let play_rect =
        Rect::from_center_size(pos2(row.right() - 12.0, row.center().y), vec2(18.0, 18.0));
    let main_rect = Rect::from_min_max(
        pos2(row.left(), row.top()),
        pos2(row.right() - 24.0, row.bottom()),
    );
    let main = ui.interact(
        main_rect,
        ui.scope_id().with(("tests-test", &file.path, t.line)),
        Sense::click(),
    );
    let play = ui.interact(
        play_rect,
        ui.scope_id().with(("tests-test-play", &file.path, t.line)),
        Sense::click(),
    );
    if main.hovered() || play.hovered() {
        ui.painter()
            .rect_filled(row, CornerRadius::same(4), theme.wash(10));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let state = crate::test_runner::mark_for(&file.path, t.line);
    paint_status(
        ui.painter(),
        pos2(row.left() + 18.0, row.center().y),
        state,
        theme,
    );
    let name_rect = Rect::from_min_max(
        pos2(row.left() + 32.0, row.top()),
        pos2(row.right() - 28.0, row.bottom()),
    );
    let color = match state {
        Some(MarkState::Failed) => theme.red,
        _ => theme.text,
    };
    let galley = ui.painter().with_clip_rect(name_rect).layout_no_wrap(
        t.name.clone(),
        theme::ui_font(11.0),
        color,
    );
    ui.painter().with_clip_rect(name_rect).galley(
        pos2(name_rect.left(), row.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    icons::paint(
        ui.painter(),
        play_rect.shrink(4.0),
        Icon::Play,
        if play.hovered() {
            theme.accent
        } else {
            theme.text_faint
        },
        1.3,
    );
    if main.clicked() {
        out.jump = Some((file.path.clone(), t.line));
    }
    if play.clicked() {
        out.run = Some(TestRequest::Test {
            path: file.path.clone(),
            name: t.name.clone(),
            line: t.line,
        });
    }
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
