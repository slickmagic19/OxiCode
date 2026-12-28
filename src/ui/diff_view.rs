//! Side-by-side comparison window for the Explorer's "Compare with…".
//!
//! The diff is a plain line-level LCS, rendered as two columns with tinted
//! rows so additions and deletions read at a glance without pulling in a
//! diffing crate.

use egui::{pos2, vec2, Color32, CornerRadius, Margin, RichText, Sense, Stroke};

use crate::icons::Icon;
use crate::theme::{self, space, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Equal,
    Delete,
    Insert,
    Replace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    pub left: Option<(usize, String)>,
    pub right: Option<(usize, String)>,
    pub kind: RowKind,
}

pub struct CompareState {
    pub open: bool,
    pub left_title: String,
    pub right_title: String,
    pub rows: Vec<DiffRow>,
    pub additions: usize,
    pub removals: usize,
}

impl Default for CompareState {
    fn default() -> Self {
        Self {
            open: false,
            left_title: String::new(),
            right_title: String::new(),
            rows: Vec::new(),
            additions: 0,
            removals: 0,
        }
    }
}

impl CompareState {
    pub fn build(
        left_title: impl Into<String>,
        right_title: impl Into<String>,
        left: &str,
        right: &str,
    ) -> Self {
        let rows = diff_rows(left, right);
        let additions = rows
            .iter()
            .filter(|r| matches!(r.kind, RowKind::Insert | RowKind::Replace) && r.right.is_some())
            .count();
        let removals = rows
            .iter()
            .filter(|r| matches!(r.kind, RowKind::Delete | RowKind::Replace) && r.left.is_some())
            .count();
        Self {
            open: true,
            left_title: left_title.into(),
            right_title: right_title.into(),
            rows,
            additions,
            removals,
        }
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    if text.is_empty() {
        lines.clear();
    }
    lines
        .into_iter()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// Line-level diff between two texts. Adjacent delete/insert pairs fold into
/// one side-by-side `Replace` row.
pub fn diff_rows(left: &str, right: &str) -> Vec<DiffRow> {
    let a = split_lines(left);
    let b = split_lines(right);
    let (n, m) = (a.len(), b.len());
    // Very large files fall back to a plain delete-all/insert-all listing
    // instead of allocating an enormous table.
    if n.saturating_mul(m) > 4_000_000 {
        let mut rows = Vec::with_capacity(n + m);
        for (i, line) in a.iter().enumerate() {
            rows.push(DiffRow {
                left: Some((i + 1, (*line).to_string())),
                right: None,
                kind: RowKind::Delete,
            });
        }
        for (j, line) in b.iter().enumerate() {
            rows.push(DiffRow {
                left: None,
                right: Some((j + 1, (*line).to_string())),
                kind: RowKind::Insert,
            });
        }
        return rows;
    }

    let w = m + 1;
    let mut lcs = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i * w + j] = if a[i] == b[j] {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }

    enum Op {
        Equal(usize, usize),
        Delete(usize),
        Insert(usize),
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(Op::Equal(i, j));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
            ops.push(Op::Delete(i));
            i += 1;
        } else {
            ops.push(Op::Insert(j));
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Delete(i));
        i += 1;
    }
    while j < m {
        ops.push(Op::Insert(j));
        j += 1;
    }

    let mut rows = Vec::with_capacity(ops.len());
    let mut idx = 0;
    while idx < ops.len() {
        match &ops[idx] {
            Op::Equal(li, ri) => {
                rows.push(DiffRow {
                    left: Some((*li + 1, a[*li].to_string())),
                    right: Some((*ri + 1, b[*ri].to_string())),
                    kind: RowKind::Equal,
                });
                idx += 1;
            }
            Op::Delete(_) => {
                // Pair the next inserted line, if any, into a replaced row.
                if let Some(Op::Insert(ri)) = ops.get(idx + 1) {
                    let Op::Delete(li) = ops[idx] else {
                        unreachable!()
                    };
                    rows.push(DiffRow {
                        left: Some((li + 1, a[li].to_string())),
                        right: Some((*ri + 1, b[*ri].to_string())),
                        kind: RowKind::Replace,
                    });
                    idx += 2;
                } else {
                    let Op::Delete(li) = ops[idx] else {
                        unreachable!()
                    };
                    rows.push(DiffRow {
                        left: Some((li + 1, a[li].to_string())),
                        right: None,
                        kind: RowKind::Delete,
                    });
                    idx += 1;
                }
            }
            Op::Insert(ri) => {
                rows.push(DiffRow {
                    left: None,
                    right: Some((*ri + 1, b[*ri].to_string())),
                    kind: RowKind::Insert,
                });
                idx += 1;
            }
        }
    }
    rows
}

fn tint(rgba: (u8, u8, u8), alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba.0, rgba.1, rgba.2, alpha)
}

/// Draw the comparison window. Returns `true` when the person closed it.
pub fn show(ctx: &egui::Context, state: &mut CompareState, theme: &Theme) -> bool {
    if !state.open {
        return false;
    }
    let mut close = false;
    let screen = ctx.content_rect();
    let width = 980.0f32.min(screen.width() - 48.0);
    let height = 640.0f32.min(screen.height() - 90.0);

    egui::Area::new(egui::Id::unique("compare-scrim"))
        .order(crate::ui::SCRIM_ORDER)
        .fixed_pos(screen.left_top())
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
            if resp.clicked() {
                close = true;
            }
        });

    egui::Area::new(egui::Id::unique("compare-window"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos2(
            screen.center().x - width / 2.0,
            (screen.center().y - height / 2.0).max(screen.top() + 16.0),
        ))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme.panel)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(space::RADIUS_L))
                .inner_margin(Margin::ZERO)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 16],
                    blur: 40,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.add_space(space::M);
                        ui.label(
                            RichText::new("COMPARE")
                                .size(10.5)
                                .color(theme.text_faint)
                                .extra_letter_spacing(0.6),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}  ↔  {}",
                                state.left_title, state.right_title
                            ))
                            .size(11.5)
                            .color(theme.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(space::S);
                            if crate::ui::icon_button(ui, Icon::Close, 22.0, "Close", theme)
                                .clicked()
                            {
                                close = true;
                            }
                            ui.label(
                                RichText::new(format!("+{}  −{}", state.additions, state.removals))
                                    .size(10.5)
                                    .color(theme.text_dim),
                            );
                        });
                    });
                    crate::ui::hline(ui, theme);
                    if state.rows.iter().all(|r| r.kind == RowKind::Equal) {
                        ui.add_space(space::L);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("The two files are identical")
                                    .size(12.0)
                                    .color(theme.text_dim),
                            );
                        });
                        ui.add_space(space::L);
                    } else {
                        let head_h = 24.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let half = width / 2.0;
                            for (title, color) in [
                                (state.left_title.as_str(), theme.text_dim),
                                (state.right_title.as_str(), theme.text_dim),
                            ] {
                                let (rect, _) = ui.allocate_exact_size(
                                    vec2(half, head_h),
                                    Sense::hover(),
                                );
                                ui.painter().text(
                                    pos2(rect.left() + space::M, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    title,
                                    theme::ui_medium(11.0),
                                    color,
                                );
                                ui.painter().line_segment(
                                    [rect.right_top(), rect.right_bottom()],
                                    Stroke::new(1.0, theme.border_soft),
                                );
                            }
                        });
                        crate::ui::hline(ui, theme);
                        crate::ui::vscroll(ui, "compare-body")
                            .max_height(height - 84.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(width - 2.0);
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let half = (width - 2.0) / 2.0;
                                let row_h = 17.0;
                                for row in &state.rows {
                                    let (rect, _) = ui.allocate_exact_size(
                                        vec2(half * 2.0, row_h),
                                        Sense::hover(),
                                    );
                                    let left_rect = egui::Rect::from_min_size(
                                        rect.min,
                                        vec2(half, row_h),
                                    );
                                    let right_rect = egui::Rect::from_min_size(
                                        pos2(rect.left() + half, rect.top()),
                                        vec2(half, row_h),
                                    );
                                    let left_bg = match row.kind {
                                        RowKind::Delete | RowKind::Replace => {
                                            tint((0xf4, 0x45, 0x3a), 26)
                                        }
                                        _ => Color32::TRANSPARENT,
                                    };
                                    let right_bg = match row.kind {
                                        RowKind::Insert | RowKind::Replace => {
                                            tint((0x30, 0xd1, 0x58), 26)
                                        }
                                        _ => Color32::TRANSPARENT,
                                    };
                                    if left_bg != Color32::TRANSPARENT {
                                        ui.painter().rect_filled(left_rect, 0.0, left_bg);
                                    }
                                    if right_bg != Color32::TRANSPARENT {
                                        ui.painter().rect_filled(right_rect, 0.0, right_bg);
                                    }
                                    ui.painter().line_segment(
                                        [left_rect.right_top(), left_rect.right_bottom()],
                                        Stroke::new(1.0, theme.border_soft),
                                    );
                                    draw_cell(
                                        ui.painter(),
                                        left_rect,
                                        row.left.as_ref(),
                                        match row.kind {
                                            RowKind::Delete | RowKind::Replace => {
                                                tint((0xf4, 0x45, 0x3a), 235)
                                            }
                                            _ => theme.text_dim,
                                        },
                                        theme,
                                    );
                                    draw_cell(
                                        ui.painter(),
                                        right_rect,
                                        row.right.as_ref(),
                                        match row.kind {
                                            RowKind::Insert | RowKind::Replace => {
                                                tint((0x30, 0xd1, 0x58), 235)
                                            }
                                            _ => theme.text_dim,
                                        },
                                        theme,
                                    );
                                }
                            });
                    }
                    crate::ui::hline(ui, theme);
                    ui.horizontal(|ui| {
                        ui.add_space(space::M);
                        ui.label(
                            RichText::new("Line-level diff · Esc closes")
                                .size(10.0)
                                .color(theme.text_disabled),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(space::M);
                            ui.label(
                                RichText::new(format!("{} lines", state.rows.len()))
                                    .size(10.0)
                                    .color(theme.text_disabled),
                            );
                        });
                    });
                    ui.add_space(space::XS);
                });
        });

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if close {
        state.open = false;
    }
    close
}

fn draw_cell(
    painter: &egui::Painter,
    rect: egui::Rect,
    cell: Option<&(usize, String)>,
    color: Color32,
    theme: &Theme,
) {
    let Some((line, text)) = cell else {
        return;
    };
    let num = format!("{line:>4}");
    painter.text(
        pos2(rect.left() + space::M, rect.center().y),
        egui::Align2::LEFT_CENTER,
        num,
        theme::mono_font(10.5),
        theme.text_disabled,
    );
    let left = rect.left() + space::M + 34.0;
    let available = (rect.right() - left - space::S).max(24.0);
    let label = crate::design::ellipsize(text, available, 6.2);
    painter.text(
        pos2(left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        theme::mono_font(11.0),
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_texts_are_all_equal_rows() {
        let rows = diff_rows("a\nb\nc\n", "a\nb\nc\n");
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.kind == RowKind::Equal));
        assert_eq!(rows[0].left, Some((1, "a".to_string())));
        assert_eq!(rows[2].right, Some((3, "c".to_string())));
    }

    #[test]
    fn additions_and_deletions_are_marked() {
        let rows = diff_rows("one\ntwo\n", "one\nthree\ntwo\n");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].kind, RowKind::Equal);
        assert_eq!(rows[1].kind, RowKind::Insert);
        assert_eq!(rows[1].right, Some((2, "three".to_string())));
        assert_eq!(rows[1].left, None);
        assert_eq!(rows[2].kind, RowKind::Equal);
    }

    #[test]
    fn changed_line_pairs_into_a_replace_row() {
        let rows = diff_rows("alpha\nbeta\n", "alpha\ngamma\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].kind, RowKind::Replace);
        assert_eq!(rows[1].left, Some((2, "beta".to_string())));
        assert_eq!(rows[1].right, Some((2, "gamma".to_string())));
        let state = CompareState::build("a.txt", "b.txt", "alpha\nbeta\n", "alpha\ngamma\n");
        assert_eq!(state.additions, 1);
        assert_eq!(state.removals, 1);
    }

    #[test]
    fn deletion_only_is_marked_delete() {
        let rows = diff_rows("keep\ndrop\n", "keep\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].kind, RowKind::Delete);
        assert_eq!(rows[1].left, Some((2, "drop".to_string())));
        assert_eq!(rows[1].right, None);
    }

    #[test]
    fn empty_texts_produce_no_rows() {
        assert!(diff_rows("", "").is_empty());
        let rows = diff_rows("", "new\n");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, RowKind::Insert);
    }
}
