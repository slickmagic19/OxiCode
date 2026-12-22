use crate::lang;
use crate::theme::{self, space, Theme};
use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Ui};

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(String),
    Heading(usize, String),
    Code {
        lang: String,
        code: String,
    },
    Bullet {
        indent: usize,
        text: String,
    },
    Number {
        indent: usize,
        num: String,
        text: String,
    },
    Quote(String),
    Rule,
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InlineStyle {
    Plain,
    Code,
    Bold,
    Italic,
    Link,
}

/// Split markdown into block-level elements.
pub fn parse_blocks(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0usize;
    let mut para = String::new();

    fn flush(para: &mut String, blocks: &mut Vec<Block>) {
        if !para.trim().is_empty() {
            blocks.push(Block::Paragraph(para.trim().to_string()));
        }
        para.clear();
    }

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            flush(&mut para, &mut blocks);
            let lang = trimmed.trim_start_matches('`').trim().to_string();
            let mut code = String::new();
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            i += 1; // skip closing fence (or run off the end while streaming)
            blocks.push(Block::Code { lang, code });
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut para, &mut blocks);
            i += 1;
            continue;
        }
        if trimmed.starts_with('#') {
            flush(&mut para, &mut blocks);
            let level = trimmed.chars().take_while(|c| *c == '#').count().min(6);
            let text = trimmed[level..].trim().to_string();
            blocks.push(Block::Heading(level, text));
            i += 1;
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Rule);
            i += 1;
            continue;
        }
        if trimmed.starts_with('>') {
            flush(&mut para, &mut blocks);
            let mut quote = String::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                quote.push_str(lines[i].trim_start().trim_start_matches('>').trim_start());
                quote.push('\n');
                i += 1;
            }
            blocks.push(Block::Quote(quote.trim_end().to_string()));
            continue;
        }
        if trimmed.starts_with('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            flush(&mut para, &mut blocks);
            let headers = split_table_row(trimmed);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                let row = split_table_row(lines[i].trim_start());
                if !row.is_empty() {
                    rows.push(row);
                }
                i += 1;
            }
            blocks.push(Block::Table { headers, rows });
            continue;
        }
        let indent = (line.len() - trimmed.len()) / 2;
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Bullet {
                indent,
                text: rest.to_string(),
            });
            i += 1;
            continue;
        }
        if let Some((num, rest)) = split_number(trimmed) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Number {
                indent,
                num,
                text: rest,
            });
            i += 1;
            continue;
        }
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(trimmed);
        i += 1;
    }
    flush(&mut para, &mut blocks);
    blocks
}

fn split_table_row(line: &str) -> Vec<String> {
    let line = line.trim().trim_start_matches('|').trim_end_matches('|');
    line.split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') {
        return false;
    }
    let cells = split_table_row(trimmed);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let c = c.trim();
            !c.is_empty()
                && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                && c.chars().any(|ch| ch == '-')
        })
}

fn clean_cell(text: &str) -> String {
    text.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .replace(r"\|", "|")
        .trim()
        .to_string()
}

fn split_number(line: &str) -> Option<(String, String)> {
    let digits: String = line.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = &line[digits.len()..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if !rest.starts_with(' ') {
        return None;
    }
    Some((digits, rest.trim_start().to_string()))
}

/// Split one line into styled inline runs.
pub fn parse_inline(text: &str) -> Vec<(String, InlineStyle)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(String, InlineStyle)> = Vec::new();
    let mut plain = String::new();
    let mut i = 0usize;

    fn flush(out: &mut Vec<(String, InlineStyle)>, plain: &mut String) {
        if !plain.is_empty() {
            out.push((std::mem::take(plain), InlineStyle::Plain));
        }
    }

    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = (i + 1..chars.len()).find(|k| chars[*k] == '`') {
                flush(&mut out, &mut plain);
                out.push((chars[i + 1..end].iter().collect(), InlineStyle::Code));
                i = end + 1;
                continue;
            }
        }
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            if let Some(end) = (i + 2..chars.len().saturating_sub(1))
                .find(|k| chars[*k] == '*' && chars[*k + 1] == '*')
            {
                flush(&mut out, &mut plain);
                out.push((chars[i + 2..end].iter().collect(), InlineStyle::Bold));
                i = end + 2;
                continue;
            }
        }
        if chars[i] == '[' {
            if let Some(close) = (i + 1..chars.len()).find(|k| chars[*k] == ']') {
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(paren) = (close + 2..chars.len()).find(|k| chars[*k] == ')') {
                        flush(&mut out, &mut plain);
                        out.push((chars[i + 1..close].iter().collect(), InlineStyle::Link));
                        i = paren + 1;
                        continue;
                    }
                }
            }
        }
        if chars[i] == '*' && i + 1 < chars.len() {
            if let Some(end) = (i + 1..chars.len()).find(|k| chars[*k] == '*') {
                if end > i + 1 {
                    flush(&mut out, &mut plain);
                    out.push((chars[i + 1..end].iter().collect(), InlineStyle::Italic));
                    i = end + 1;
                    continue;
                }
            }
        }
        plain.push(chars[i]);
        i += 1;
    }
    flush(&mut out, &mut plain);
    out
}

pub fn render(ui: &mut Ui, text: &str, theme: &Theme, base_size: f32, wrap_w: f32) {
    let content_w = wrap_w.max(120.0);
    ui.set_max_width(content_w);
    let blocks = parse_blocks(text);
    for (idx, block) in blocks.iter().enumerate() {
        // Separators hang *between* blocks, never after the last one: a trailing
        // gap would show up as a heavy bottom margin on cards and bubbles.
        let last = idx + 1 == blocks.len();
        match block {
            Block::Paragraph(p) => {
                render_inline(ui, p, theme, base_size, Color32::TRANSPARENT, wrap_w);
            }
            Block::Heading(level, text) => {
                let size = match level {
                    1 => base_size + 6.0,
                    2 => base_size + 3.5,
                    3 => base_size + 1.5,
                    _ => base_size + 0.5,
                };
                if idx > 0 {
                    ui.add_space(space::S);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::ui_medium(size))
                            .color(theme.text),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
            }
            Block::Code {
                lang: lang_name,
                code,
            } => {
                if idx > 0 {
                    ui.add_space(2.0);
                }
                code_block(ui, lang_name, code, theme, content_w);
            }
            Block::Bullet { indent, text } => {
                ui.horizontal_top(|ui| {
                    ui.add_space(*indent as f32 * 16.0 + 2.0);
                    ui.label(RichText::new("•").size(base_size).color(theme.text_faint));
                    ui.add_space(space::S);
                    let w = (wrap_w - *indent as f32 * 16.0 - 24.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| render_inline(ui, text, theme, base_size, Color32::TRANSPARENT, w),
                    );
                });
            }
            Block::Number { indent, num, text } => {
                ui.horizontal_top(|ui| {
                    ui.add_space(*indent as f32 * 16.0 + 2.0);
                    ui.label(
                        RichText::new(format!("{num}."))
                            .size(base_size)
                            .color(theme.text_faint),
                    );
                    ui.add_space(space::S);
                    let w = (wrap_w - *indent as f32 * 16.0 - 24.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| render_inline(ui, text, theme, base_size, Color32::TRANSPARENT, w),
                    );
                });
            }
            Block::Quote(text) => {
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin {
                        left: 10,
                        right: 0,
                        top: 2,
                        bottom: 2,
                    })
                    .show(ui, |ui| {
                        let rect = ui.max_rect();
                        ui.painter().rect_filled(
                            egui::Rect::from_min_max(
                                rect.min,
                                egui::pos2(rect.left() + 2.0, rect.bottom()),
                            ),
                            CornerRadius::same(1),
                            theme.accent_line,
                        );
                        render_inline(
                            ui,
                            text,
                            theme,
                            base_size,
                            Color32::TRANSPARENT,
                            wrap_w - 20.0,
                        );
                    });
            }
            Block::Table { headers, rows } => {
                if idx > 0 {
                    ui.add_space(space::S);
                }
                table(ui, headers, rows, theme, wrap_w);
                if !last {
                    ui.add_space(space::S);
                }
            }
            Block::Rule => {
                ui.add_space(4.0);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(rect, 0.0, theme.border);
                ui.add_space(4.0);
            }
        }
        if matches!(block, Block::Paragraph(_)) && !last {
            ui.add_space(space::S);
        }
    }
}

/// Row height shared by every inline run, code included.
pub fn base_row_height(size: f32) -> f32 {
    (size * 1.55).round()
}

pub fn render_inline(
    ui: &mut Ui,
    text: &str,
    theme: &Theme,
    base_size: f32,
    background: Color32,
    wrap_w: f32,
) {
    let runs = parse_inline(text);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_w.max(80.0);
    let font = theme::ui_font(base_size);
    let mono = theme::mono_font(base_size - 0.5);
    for (text, style) in runs {
        if text.is_empty() {
            continue;
        }
        let (font_id, color, bg) = match style {
            InlineStyle::Plain => (font.clone(), theme.text, background),
            InlineStyle::Code => (mono.clone(), theme.accent_text, theme.accent_soft),
            InlineStyle::Bold => (theme::ui_medium(base_size + 0.3), theme.text, background),
            InlineStyle::Italic => (font.clone(), theme.text_dim, background),
            InlineStyle::Link => (font.clone(), theme.syn_link, background),
        };
        // One line height for every run: a taller inline-code box would lift
        // the snippet off the surrounding baseline.
        let line_h = base_row_height(base_size);
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id,
                color,
                background: bg,
                line_height: Some(line_h),
                italics: style == InlineStyle::Italic,
                underline: if style == InlineStyle::Link {
                    Stroke::new(1.0, theme.syn_link)
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            },
        );
    }
    ui.add(
        egui::Label::new(job)
            .wrap_mode(egui::TextWrapMode::Wrap)
            .selectable(true),
    );
}

fn code_block(ui: &mut Ui, lang_name: &str, code: &str, theme: &Theme, width: f32) {
    let code_id = ui.auto_id_with("code");
    let detected = if lang_name.is_empty() {
        lang::Lang::Plain
    } else {
        lang::detect_name(&format!("x.{}", lang_name.trim()))
    };
    egui::Frame::new()
        .fill(theme.panel_soft)
        .stroke(Stroke::new(1.0, theme.border))
        .corner_radius(CornerRadius::same(theme::space::RADIUS_M))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_max_width(width);
            ui.set_min_width(width);
            ui.horizontal(|ui| {
                ui.add_space(space::M);
                ui.label(
                    RichText::new(
                        if lang_name.is_empty() {
                            detected.label()
                        } else {
                            lang_name
                        }
                        .to_uppercase(),
                    )
                    .size(9.5)
                    .color(theme.text_faint)
                    .extra_letter_spacing(0.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(space::S);
                    if crate::ui::icon_button(ui, crate::icons::Icon::Copy, 24.0, "Copy", theme)
                        .clicked()
                    {
                        ui.ctx().copy_text(code.trim_end().to_string());
                    }
                });
            });
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = (width - 30.0).max(120.0);
            let font = theme::mono_font(12.0);
            let all_spans = crate::highlight::highlight_snippet(detected, code);
            let total_lines = code.lines().count();
            for (line_idx, line) in code.lines().enumerate() {
                let spans = all_spans.get(line_idx).cloned().unwrap_or_default();
                let chars: Vec<char> = line.chars().collect();
                let mut cursor = 0usize;
                for span in &spans {
                    if span.start >= chars.len() || span.end <= cursor {
                        continue;
                    }
                    let start = span.start.max(cursor);
                    let end = span.end.min(chars.len());
                    if start > cursor {
                        let plain: String = chars[cursor..start].iter().collect();
                        job.append(
                            &plain,
                            0.0,
                            egui::TextFormat {
                                font_id: font.clone(),
                                color: theme.text,
                                ..Default::default()
                            },
                        );
                    }
                    let text: String = chars[start..end].iter().collect();
                    job.append(
                        &text,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: theme::syntax_color(theme, span.tok),
                            line_height: Some(18.0),
                            ..Default::default()
                        },
                    );
                    cursor = end;
                }
                if cursor < chars.len() {
                    let rest: String = chars[cursor..].iter().collect();
                    job.append(
                        &rest,
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: theme.text,
                            ..Default::default()
                        },
                    );
                }
                if line_idx + 1 < total_lines {
                    job.append(
                        "\n",
                        0.0,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color: theme.text,
                            ..Default::default()
                        },
                    );
                }
            }
            egui::Frame::new()
                .inner_margin(Margin {
                    left: space::M as i8,
                    right: space::S as i8,
                    top: 2,
                    bottom: space::M as i8,
                })
                .show(ui, |ui| {
                    ui.set_max_width(width - 2.0);
                    crate::ui::vscroll(ui, ("code", code_id))
                        .max_height(420.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(job).selectable(true));
                        });
                });
        });
    ui.add_space(4.0);
}

fn table(ui: &mut Ui, headers: &[String], rows: &[Vec<String>], theme: &Theme, wrap_w: f32) {
    let cols = headers.len().max(1);
    let pad_x = 10.0;
    let pad_y = 6.0;
    let max_col = (wrap_w * 0.62).max(140.0);
    let body_font = theme::ui_font(12.0);
    let head_font = theme::ui_medium(12.0);

    let mut cells: Vec<Vec<std::sync::Arc<egui::Galley>>> = Vec::with_capacity(rows.len() + 1);
    let header_galleys = headers
        .iter()
        .map(|h| {
            ui.painter().layout(
                clean_cell(h),
                head_font.clone(),
                theme.text,
                max_col - pad_x * 2.0,
            )
        })
        .collect();
    cells.push(header_galleys);
    for row in rows {
        let mut line = Vec::with_capacity(cols);
        for c in 0..cols {
            let text = row.get(c).cloned().unwrap_or_default();
            line.push(ui.painter().layout(
                clean_cell(&text),
                body_font.clone(),
                theme.text_dim,
                max_col - pad_x * 2.0,
            ));
        }
        cells.push(line);
    }

    let mut widths = vec![72.0f32; cols];
    for row in &cells {
        for (c, galley) in row.iter().enumerate() {
            widths[c] = widths[c].max((galley.size().x + pad_x * 2.0).min(max_col));
        }
    }
    let heights: Vec<f32> = cells
        .iter()
        .map(|row| row.iter().map(|g| g.size().y).fold(0.0f32, f32::max) + pad_y * 2.0)
        .collect();
    let total_w = widths.iter().sum::<f32>() + cols as f32 + 1.0;
    let total_h = heights.iter().sum::<f32>() + 1.0;

    let paint = |ui: &mut egui::Ui| {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(total_w.max(40.0), total_h.max(20.0)),
            egui::Sense::hover(),
        );
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(space::RADIUS_M), theme.surface);
        let header_h = heights[0];
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), header_h)),
            CornerRadius {
                nw: space::RADIUS_M,
                ne: space::RADIUS_M,
                sw: 0,
                se: 0,
            },
            theme.surface_hi,
        );

        let mut y = rect.top();
        let mut x;
        for (r, row) in cells.iter().enumerate() {
            x = rect.left();
            for (c, galley) in row.iter().enumerate() {
                let cell_rect =
                    egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(widths[c], heights[r]));
                painter.galley(
                    egui::pos2(cell_rect.left() + pad_x, cell_rect.top() + pad_y),
                    galley.clone(),
                    theme.text,
                );
                x += widths[c];
                if c + 1 < cols {
                    painter.line_segment(
                        [egui::pos2(x, y + 4.0), egui::pos2(x, y + heights[r] - 4.0)],
                        Stroke::new(1.0, theme.border_soft),
                    );
                }
            }
            y += heights[r];
            if r + 1 < cells.len() {
                painter.line_segment(
                    [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                    Stroke::new(1.0, theme.border_soft),
                );
            }
        }
        painter.rect_stroke(
            rect,
            CornerRadius::same(space::RADIUS_M),
            Stroke::new(1.0, theme.border),
            egui::StrokeKind::Inside,
        );
    };
    if total_w <= wrap_w - 2.0 {
        paint(ui);
    } else {
        crate::ui::hscroll(ui, ("md-table-wide", total_w as i32, heights.len()))
            .max_width(wrap_w)
            .show(ui, |ui| paint(ui));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_code_fences() {
        let blocks = parse_blocks("Here:\n```rust\nlet x = 1;\n```\nafter");
        assert_eq!(blocks.len(), 3);
        match &blocks[1] {
            Block::Code { lang, code } => {
                assert_eq!(lang, "rust");
                assert_eq!(code, "let x = 1;\n");
            }
            other => panic!("expected code, got {other:?}"),
        }
    }

    #[test]
    fn unclosed_fence_while_streaming() {
        let blocks = parse_blocks("```ts\nconst a = 1;");
        assert!(matches!(&blocks[0], Block::Code { lang, .. } if lang == "ts"));
    }

    #[test]
    fn headings_lists_quotes_rules() {
        let blocks = parse_blocks("# Title\n\n- one\n- two\n\n1. first\n> quoted\n\n---");
        assert!(matches!(blocks[0], Block::Heading(1, _)));
        assert!(matches!(blocks[1], Block::Bullet { .. }));
        assert!(matches!(blocks[2], Block::Bullet { .. }));
        assert!(matches!(blocks[3], Block::Number { .. }));
        assert!(matches!(blocks[4], Block::Quote(_)));
        assert!(matches!(blocks[5], Block::Rule));
    }

    #[test]
    fn parses_tables() {
        let blocks = parse_blocks(
            "Before

| File | Role |
| --- | :---: |
| `main.rs` | entry |
| server.ts | router |

After",
        );
        assert_eq!(blocks.len(), 3);
        match &blocks[1] {
            Block::Table { headers, rows } => {
                assert_eq!(headers, &vec!["File".to_string(), "Role".to_string()]);
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0][0], "`main.rs`");
            }
            other => panic!("expected table, got {other:?}"),
        }
    }

    #[test]
    fn tables_require_separator() {
        let blocks = parse_blocks(
            "| a | b |
| 1 | 2 |",
        );
        assert!(matches!(&blocks[0], Block::Paragraph(_)));
    }

    #[test]
    fn paragraphs_join_soft_wraps() {
        let blocks = parse_blocks("line one\nline two\n\nnext");
        assert_eq!(
            blocks,
            vec![
                Block::Paragraph("line one line two".into()),
                Block::Paragraph("next".into())
            ]
        );
    }

    #[test]
    fn inline_styles() {
        let runs = parse_inline("a `code` **bold** *it* [site](https://x.dev)");
        assert!(runs
            .iter()
            .any(|(t, s)| t == "code" && *s == InlineStyle::Code));
        assert!(runs
            .iter()
            .any(|(t, s)| t == "bold" && *s == InlineStyle::Bold));
        assert!(runs
            .iter()
            .any(|(t, s)| t == "it" && *s == InlineStyle::Italic));
        assert!(runs
            .iter()
            .any(|(t, s)| t == "site" && *s == InlineStyle::Link));
    }

    #[test]
    fn unmatched_markers_stay_plain() {
        let runs = parse_inline("a * b and `open");
        let joined: String = runs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, "a * b and `open");
        assert!(runs.iter().all(|(_, s)| *s == InlineStyle::Plain));
    }
}
