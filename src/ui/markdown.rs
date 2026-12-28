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

/// One styled inline run; explicit Markdown links also carry their href.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineRun {
    pub text: String,
    pub style: InlineStyle,
    pub href: Option<String>,
}

/// Split one line into styled inline runs, keeping link targets.
pub fn parse_inline_runs(text: &str) -> Vec<InlineRun> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<InlineRun> = Vec::new();
    let mut plain = String::new();
    let mut i = 0usize;

    fn flush(out: &mut Vec<InlineRun>, plain: &mut String) {
        if !plain.is_empty() {
            out.push(InlineRun {
                text: std::mem::take(plain),
                style: InlineStyle::Plain,
                href: None,
            });
        }
    }

    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = (i + 1..chars.len()).find(|k| chars[*k] == '`') {
                flush(&mut out, &mut plain);
                out.push(InlineRun {
                    text: chars[i + 1..end].iter().collect(),
                    style: InlineStyle::Code,
                    href: None,
                });
                i = end + 1;
                continue;
            }
        }
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            if let Some(end) = (i + 2..chars.len().saturating_sub(1))
                .find(|k| chars[*k] == '*' && chars[*k + 1] == '*')
            {
                flush(&mut out, &mut plain);
                out.push(InlineRun {
                    text: chars[i + 2..end].iter().collect(),
                    style: InlineStyle::Bold,
                    href: None,
                });
                i = end + 2;
                continue;
            }
        }
        if chars[i] == '[' {
            if let Some(close) = (i + 1..chars.len()).find(|k| chars[*k] == ']') {
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(paren) = matching_paren(&chars, close + 2) {
                        flush(&mut out, &mut plain);
                        let href: String = chars[close + 2..paren].iter().collect();
                        let href = href.trim().trim_matches(['<', '>']).to_string();
                        out.push(InlineRun {
                            text: chars[i + 1..close].iter().collect(),
                            style: InlineStyle::Link,
                            href: (!href.is_empty()).then_some(href),
                        });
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
                    out.push(InlineRun {
                        text: chars[i + 1..end].iter().collect(),
                        style: InlineStyle::Italic,
                        href: None,
                    });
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

fn matching_paren(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Split one line into styled inline runs.
pub fn parse_inline(text: &str) -> Vec<(String, InlineStyle)> {
    parse_inline_runs(text)
        .into_iter()
        .map(|run| (run.text, run.style))
        .collect()
}

/// Resolve an explicit Markdown link href into a clickable target.
pub fn link_target_from_href(href: &str) -> Option<crate::links::LinkTarget> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(crate::links::LinkTarget::Url(href.to_string()));
    }
    let path = href.strip_prefix("file://").unwrap_or(href);
    let path = path.split('#').next().unwrap_or(path);
    if path.is_empty() {
        return None;
    }
    let detected = crate::links::detect(path);
    if let Some(span) = detected
        .iter()
        .find(|span| span.start == 0 && span.end == path.len())
    {
        return Some(span.target.clone());
    }
    let looks_like_path = !path.contains("://")
        && (path.contains('/') || path.contains('\\') || path.contains('.'))
        && !path.starts_with("mailto:");
    looks_like_path.then(|| crate::links::LinkTarget::File {
        path: path.to_string(),
        line: None,
        col: None,
    })
}

fn is_list(block: &Block) -> bool {
    matches!(block, Block::Bullet { .. } | Block::Number { .. })
}

pub fn render(
    ui: &mut Ui,
    text: &str,
    theme: &Theme,
    base_size: f32,
    wrap_w: f32,
) -> Option<crate::links::LinkTarget> {
    let content_w = wrap_w.max(120.0);
    ui.set_max_width(content_w);
    let blocks = parse_blocks(text);
    let mut clicked: Option<crate::links::LinkTarget> = None;
    for (idx, block) in blocks.iter().enumerate() {
        // Separators hang *between* blocks, never after the last one: a trailing
        // gap would show up as a heavy bottom margin on cards and bubbles.
        // Consecutive list items stay tight; every other boundary gets the
        // same modest gap, so a code block's bottom edge no longer stacks a
        // frame margin, a trailing spacer and the next block's padding.
        if idx > 0 {
            let prev = &blocks[idx - 1];
            let gap = if is_list(prev) && is_list(block) {
                0.0
            } else {
                space::S
            };
            if gap > 0.0 {
                ui.add_space(gap);
            }
        }
        match block {
            Block::Paragraph(p) => {
                let hit = render_inline(ui, p, theme, base_size, Color32::TRANSPARENT, wrap_w);
                if clicked.is_none() {
                    clicked = hit;
                }
            }
            Block::Heading(level, text) => {
                let size = match level {
                    1 => base_size + 6.0,
                    2 => base_size + 3.5,
                    3 => base_size + 1.5,
                    _ => base_size + 0.5,
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::ui_medium(size))
                            .line_height(Some(base_row_height(size)))
                            .color(theme.text),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap),
                );
            }
            Block::Code {
                lang: lang_name,
                code,
            } => {
                code_block(ui, lang_name, code, theme, content_w);
            }
            Block::Bullet { indent, text } => {
                let mut hit = None;
                ui.horizontal_top(|ui| {
                    ui.add_space(*indent as f32 * 16.0 + 2.0);
                    ui.label(
                        RichText::new("•")
                            .size(base_size)
                            .line_height(Some(base_row_height(base_size)))
                            .color(theme.text_faint),
                    );
                    ui.add_space(space::S);
                    let w = (wrap_w - *indent as f32 * 16.0 - 24.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            hit = render_inline(ui, text, theme, base_size, Color32::TRANSPARENT, w)
                        },
                    );
                });
                if clicked.is_none() {
                    clicked = hit;
                }
            }
            Block::Number { indent, num, text } => {
                let mut hit = None;
                ui.horizontal_top(|ui| {
                    ui.add_space(*indent as f32 * 16.0 + 2.0);
                    ui.label(
                        RichText::new(format!("{num}."))
                            .size(base_size)
                            .line_height(Some(base_row_height(base_size)))
                            .color(theme.text_faint),
                    );
                    ui.add_space(space::S);
                    let w = (wrap_w - *indent as f32 * 16.0 - 24.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            hit = render_inline(ui, text, theme, base_size, Color32::TRANSPARENT, w)
                        },
                    );
                });
                if clicked.is_none() {
                    clicked = hit;
                }
            }
            Block::Quote(text) => {
                let mut hit = None;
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
                        hit = render_inline(
                            ui,
                            text,
                            theme,
                            base_size,
                            Color32::TRANSPARENT,
                            wrap_w - 20.0,
                        );
                    });
                if clicked.is_none() {
                    clicked = hit;
                }
            }
            Block::Table { headers, rows } => {
                table(ui, headers, rows, theme, wrap_w);
            }
            Block::Rule => {
                ui.add_space(2.0);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(rect, 0.0, theme.border);
                ui.add_space(2.0);
            }
        }
    }
    clicked
}

/// Body prose line height as a multiple of the font size: roomy enough that
/// wrapped lines never touch, without reintroducing the bloated gaps round 2
/// removed between blocks.
pub const PROSE_LINE_FACTOR: f32 = 1.45;

/// Inner padding of an inline-code highlight chip, balanced on all four sides
/// around the glyph ink.
const CODE_CHIP_PAD_X: f32 = 2.0;
const CODE_CHIP_PAD_Y: f32 = 2.0;

/// Row height of body prose at `size`.
pub fn base_row_height(size: f32) -> f32 {
    (size * PROSE_LINE_FACTOR).round()
}

fn font_ascent_height(ui: &Ui, font: &egui::FontId) -> (f32, f32) {
    let probe = ui
        .painter()
        .layout_no_wrap("x".to_owned(), font.clone(), Color32::WHITE);
    probe
        .rows
        .first()
        .and_then(|row| row.glyphs.first())
        .map(|g| (g.font_ascent, g.font_height))
        .unwrap_or((font.size * 0.8, font.size * 1.2))
}

pub fn render_inline(
    ui: &mut Ui,
    text: &str,
    theme: &Theme,
    base_size: f32,
    background: Color32,
    wrap_w: f32,
) -> Option<crate::links::LinkTarget> {
    let runs = parse_inline_runs(text);
    let font = theme::ui_font(base_size);
    let mono = theme::mono_font(base_size - 0.5);
    let bold = theme::ui_medium(base_size + 0.3);

    // Egui centres each run in its own line height, so giving every run the
    // same value would leave the shorter monospace font (and Inter Medium) on
    // a slightly different baseline. Measure each font's metrics and hand it
    // the line height that lands its glyphs on the shared baseline while the
    // row keeps the target prose height.
    let target_lh = base_row_height(base_size);
    let mut biases: Vec<(egui::FontId, f32)> = Vec::new();
    for run in &runs {
        let f = match run.style {
            InlineStyle::Code => &mono,
            InlineStyle::Bold => &bold,
            _ => &font,
        };
        if biases.iter().any(|(id, _)| id == f) {
            continue;
        }
        let (ascent, height) = font_ascent_height(ui, f);
        biases.push((f.clone(), 2.0 * ascent - height));
    }
    let max_bias = biases
        .iter()
        .map(|(_, b)| *b)
        .fold(f32::NEG_INFINITY, f32::max);
    let line_height_for = |f: &egui::FontId| -> f32 {
        let bias = biases
            .iter()
            .find(|(id, _)| id == f)
            .map(|(_, b)| *b)
            .unwrap_or(max_bias);
        target_lh + bias - max_bias
    };

    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_w.max(80.0);
    let mut code_ranges: Vec<std::ops::Range<usize>> = Vec::new();
    let mut char_links: Vec<crate::links::CharLink> = Vec::new();
    let mut cursor_chars = 0usize;
    for run in runs {
        let InlineRun { text, style, href } = run;
        if text.is_empty() {
            continue;
        }
        let run_start = cursor_chars;
        let (font_id, color, bg) = match style {
            InlineStyle::Plain => (font.clone(), theme.text, background),
            InlineStyle::Code => (mono.clone(), theme.accent_text, Color32::TRANSPARENT),
            InlineStyle::Bold => (bold.clone(), theme.text, background),
            InlineStyle::Italic => (font.clone(), theme.text_dim, background),
            InlineStyle::Link => (font.clone(), theme.syn_link, background),
        };
        let chars = text.chars().count();
        if style == InlineStyle::Code {
            code_ranges.push(cursor_chars..cursor_chars + chars);
        }
        let line_height = line_height_for(&font_id);
        let append = |piece: &str, is_link: bool, job: &mut egui::text::LayoutJob| {
            let (color, underline) = if is_link {
                (theme.syn_link, Stroke::new(1.0, theme.syn_link))
            } else if style == InlineStyle::Link {
                (color, Stroke::new(1.0, theme.syn_link))
            } else {
                (color, Stroke::NONE)
            };
            job.append(
                piece,
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color,
                    background: bg,
                    line_height: Some(line_height),
                    italics: style == InlineStyle::Italic,
                    underline,
                    ..Default::default()
                },
            );
        };
        let spans = if style == InlineStyle::Link {
            Vec::new()
        } else {
            crate::links::detect(&text)
        };
        let mut byte_cursor = 0usize;
        for span in spans {
            if span.start > byte_cursor {
                append(&text[byte_cursor..span.start], false, &mut job);
                cursor_chars += text[byte_cursor..span.start].chars().count();
            }
            let piece = &text[span.start..span.end];
            let count = piece.chars().count();
            append(piece, true, &mut job);
            char_links.push(crate::links::CharLink {
                chars: cursor_chars..cursor_chars + count,
                target: span.target,
            });
            cursor_chars += count;
            byte_cursor = span.end;
        }
        if byte_cursor < text.len() {
            append(&text[byte_cursor..], false, &mut job);
            cursor_chars += text[byte_cursor..].chars().count();
        }
        if style == InlineStyle::Link {
            if let Some(target) = href.as_deref().and_then(link_target_from_href) {
                char_links.push(crate::links::CharLink {
                    chars: run_start..cursor_chars,
                    target,
                });
            }
        }
    }
    let galley = ui.painter().layout_job(job);
    if !code_ranges.is_empty() {
        let origin = ui.cursor().min;
        paint_code_chips(ui.painter(), origin, &galley, &code_ranges, theme);
    }
    let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
    crate::links::overlay_links(ui, resp.rect.min, &galley, &char_links, theme, "md-link")
}

/// Paints one balanced rounded chip behind every inline-code run in `galley`.
/// The chip is centred on the glyph ink itself (equal padding above and below),
/// so it reads as one box around the text instead of a font-metric block that
/// hangs below the baseline.
fn paint_code_chips(
    painter: &egui::Painter,
    origin: egui::Pos2,
    galley: &egui::epaint::text::Galley,
    code_ranges: &[std::ops::Range<usize>],
    theme: &Theme,
) {
    let mut char_idx = 0usize;
    for row in &galley.rows {
        let mut start: Option<usize> = None;
        for (i, _) in row.glyphs.iter().enumerate() {
            let is_code = code_ranges.iter().any(|r| r.contains(&char_idx));
            char_idx += 1;
            if is_code {
                if start.is_none() {
                    start = Some(i);
                }
            } else if let Some(s) = start.take() {
                code_chip(painter, origin, row.pos, &row.glyphs[s..i], theme);
            }
        }
        if let Some(s) = start {
            code_chip(painter, origin, row.pos, &row.glyphs[s..], theme);
        }
        if row.ends_with_newline {
            char_idx += 1;
        }
    }
}

fn code_chip(
    painter: &egui::Painter,
    origin: egui::Pos2,
    row_pos: egui::Pos2,
    glyphs: &[egui::epaint::text::Glyph],
    theme: &Theme,
) {
    let (Some(first), Some(last)) = (glyphs.first(), glyphs.last()) else {
        return;
    };
    let left = origin.x + row_pos.x + first.pos.x - CODE_CHIP_PAD_X;
    let right = origin.x + row_pos.x + last.pos.x + last.advance_width + CODE_CHIP_PAD_X;
    let mut top = f32::INFINITY;
    let mut bottom = f32::NEG_INFINITY;
    for g in glyphs {
        if g.uv_rect.is_nothing() {
            continue;
        }
        let y = origin.y + row_pos.y + g.pos.y + g.uv_rect.offset.y;
        top = top.min(y);
        bottom = bottom.max(y + g.uv_rect.size.y);
    }
    if !top.is_finite() {
        let fallback = origin.y + row_pos.y + first.pos.y - first.font_ascent;
        top = fallback;
        bottom = fallback + first.font_height;
    }
    let rect = egui::Rect::from_min_max(
        egui::pos2(left, top - CODE_CHIP_PAD_Y),
        egui::pos2(right, bottom + CODE_CHIP_PAD_Y),
    );
    painter.rect_filled(rect, CornerRadius::same(3), theme.accent_soft);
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
                    bottom: space::S as i8,
                })
                .show(ui, |ui| {
                    ui.set_max_width(width - 20.0);
                    crate::ui::vscroll(ui, ("code", code_id))
                        .max_height(420.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(job)
                                    .wrap_mode(egui::TextWrapMode::Wrap)
                                    .selectable(true),
                            );
                        });
                });
        });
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

    fn render_shapes(text: &str, width: f32) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(width + 40.0, 1600.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        render(ui, text, &crate::theme::DARK, 13.0, width);
                    },
                );
            });
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        shapes
    }

    fn text_galleys(shapes: &[egui::epaint::ClippedShape]) -> Vec<std::sync::Arc<egui::Galley>> {
        let mut out = Vec::new();
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<std::sync::Arc<egui::Galley>>) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push(t.galley.clone()),
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        for shape in shapes {
            walk(&shape.shape, &mut out);
        }
        out
    }

    #[test]
    fn inline_code_shares_the_prose_baseline_and_row_height() {
        let shapes = render_shapes("plain x `x` x tail", 300.0);
        let galleys = text_galleys(&shapes);
        let para = galleys
            .iter()
            .find(|g| g.text().contains("plain x"))
            .expect("paragraph galley");
        let mut code_seen = false;
        for row in &para.rows {
            let xs: Vec<_> = row.glyphs.iter().filter(|g| g.chr == 'x').collect();
            if xs.is_empty() {
                continue;
            }
            let prose_font_height = xs.iter().map(|g| g.font_height).fold(0.0f32, f32::max);
            for g in &xs {
                if g.font_height < prose_font_height - 0.1 {
                    code_seen = true;
                }
            }
            let top = xs.iter().map(|g| g.pos.y).fold(f32::INFINITY, f32::min);
            let bottom = xs.iter().map(|g| g.pos.y).fold(f32::NEG_INFINITY, f32::max);
            assert!(
                bottom - top <= 0.25,
                "inline code sits {}px off the prose baseline",
                bottom - top
            );
            assert!(
                (row.height() - base_row_height(13.0)).abs() <= 0.01,
                "inline row is {}px tall, expected {}px",
                row.height(),
                base_row_height(13.0)
            );
        }
        assert!(code_seen, "the inline code run was laid out");
    }

    #[test]
    fn prose_wraps_with_a_roomy_line_height() {
        let text = "This is a monorepo of Neckflix services, apps and shared packages; \
                    every workspace folder keeps its own build config, so the paragraph \
                    wraps across several lines with room to breathe.";
        let shapes = render_shapes(text, 220.0);
        let galleys = text_galleys(&shapes);
        let para = galleys
            .iter()
            .find(|g| g.text().contains("monorepo"))
            .expect("paragraph galley");
        assert!(para.rows.len() >= 3, "paragraph should wrap into rows");
        let target = base_row_height(13.0);
        for row in &para.rows {
            let ratio = row.height() / 13.0;
            assert!(
                ratio >= 1.35 && ratio <= 1.6,
                "prose line height is {ratio:.2}x the font size (row {:.2}px)",
                row.height()
            );
            assert!(
                (row.height() - target).abs() <= 0.01,
                "row is {:.2}px, expected {target}px",
                row.height()
            );
        }
        for pair in para.rows.windows(2) {
            let step = pair[1].pos.y - pair[0].pos.y;
            assert!(
                (step - pair[0].height()).abs() <= 0.01,
                "rows drift apart: step {step:.2}px for a {:.2}px row",
                pair[0].height()
            );
        }
    }

    fn background_rects(shapes: &[egui::epaint::ClippedShape], fill: Color32) -> Vec<egui::Rect> {
        let mut out = Vec::new();
        fn walk(shape: &egui::epaint::Shape, fill: Color32, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::epaint::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, fill, out);
                    }
                }
                _ => {}
            }
        }
        for shape in shapes {
            walk(&shape.shape, fill, &mut out);
        }
        out
    }

    fn text_shapes(
        shapes: &[egui::epaint::ClippedShape],
    ) -> Vec<(egui::Pos2, std::sync::Arc<egui::Galley>)> {
        let mut out = Vec::new();
        fn walk(
            shape: &egui::epaint::Shape,
            out: &mut Vec<(egui::Pos2, std::sync::Arc<egui::Galley>)>,
        ) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push((t.pos, t.galley.clone())),
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        for shape in shapes {
            walk(&shape.shape, &mut out);
        }
        out
    }

    #[test]
    fn inline_code_chip_is_balanced_on_the_glyph_row() {
        let shapes = render_shapes("plain x `x_path` and prose x around inline code", 520.0);
        let chips = background_rects(&shapes, crate::theme::DARK.accent_soft);
        assert_eq!(chips.len(), 1, "one chip for the one inline code span");
        let chip = chips[0];
        let (origin, galley) = text_shapes(&shapes)
            .into_iter()
            .find(|(_, g)| g.text().contains("plain x"))
            .expect("paragraph galley");
        let code_len = "x_path".chars().count();
        let mut ink: Option<(f32, f32, f32)> = None;
        let mut row_rect = egui::Rect::NOTHING;
        for row in &galley.rows {
            let row_text: String = row.glyphs.iter().map(|g| g.chr).collect();
            if !row_text.contains("x_path") {
                continue;
            }
            let code_start = row_text.find("x_path").expect("code text");
            let mut top = f32::INFINITY;
            let mut bottom = f32::NEG_INFINITY;
            let mut prose_baseline: Option<f32> = None;
            let mut code_baseline: Option<f32> = None;
            let base_y = origin.y + row.pos.y;
            for (i, g) in row.glyphs.iter().enumerate() {
                let abs_y = base_y + g.pos.y;
                if (code_start..code_start + code_len).contains(&i) {
                    if g.chr == 'x' {
                        code_baseline = Some(abs_y);
                    }
                    if !g.uv_rect.is_nothing() {
                        let y = abs_y + g.uv_rect.offset.y;
                        top = top.min(y);
                        bottom = bottom.max(y + g.uv_rect.size.y);
                    }
                } else if g.chr == 'x' && i < code_start && prose_baseline.is_none() {
                    prose_baseline = Some(abs_y);
                }
            }
            row_rect = egui::Rect::from_min_size(
                egui::pos2(origin.x, base_y),
                egui::vec2(galley.rect.width(), row.height()),
            );
            ink = Some((
                top,
                bottom,
                prose_baseline.expect("prose x") - code_baseline.expect("code x"),
            ));
        }
        let (ink_top, ink_bottom, baseline_delta) = ink.expect("code row");
        assert!(
            baseline_delta.abs() <= 0.25,
            "inline code sits {baseline_delta:.2}px off the prose baseline"
        );
        let pad_top = ink_top - chip.top();
        let pad_bottom = chip.bottom() - ink_bottom;
        assert!(
            pad_top > 0.5 && pad_bottom > 0.5,
            "chip must surround the glyph ink (top {pad_top:.2}, bottom {pad_bottom:.2})"
        );
        assert!(
            (pad_top - pad_bottom).abs() <= 0.6,
            "chip is unbalanced: {pad_top:.2}px above, {pad_bottom:.2}px below the glyph row"
        );
        assert!(
            chip.top() >= row_rect.top() - 0.01 && chip.bottom() <= row_rect.bottom() + 0.01,
            "chip {chip:?} escapes its line box {row_rect:?}"
        );
    }

    #[test]
    fn fenced_code_rows_use_one_compact_line_height() {
        let text = "```rust\nfn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n```";
        let shapes = render_shapes(text, 320.0);
        let galleys = text_galleys(&shapes);
        let code = galleys
            .iter()
            .find(|g| g.text().contains("println!"))
            .expect("code galley");
        let heights: Vec<f32> = code.rows.iter().map(|r| r.height()).collect();
        let lo = heights.iter().cloned().fold(f32::INFINITY, f32::min);
        let hi = heights.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            hi <= 15.5,
            "highlighted code rows are too tall: {heights:?}"
        );
        assert!(hi - lo <= 0.6, "code rows have mixed heights: {heights:?}");
        for row in &code.rows {
            for g in &row.glyphs {
                assert!(
                    (g.line_height - g.font_height).abs() <= 0.05,
                    "code span uses a custom line height ({} vs font {})",
                    g.line_height,
                    g.font_height
                );
            }
        }
    }

    #[test]
    fn markdown_wraps_long_inline_code_inside_the_width() {
        let long = "module_path_".to_string() + &"x".repeat(180);
        let text = format!("Before `{long}` after.");
        let width = 220.0;
        let shapes = render_shapes(&text, width);
        for galley in text_galleys(&shapes) {
            let w = galley.rect.width();
            assert!(
                w <= width + 0.5,
                "markdown text is {w}px wide inside a {width}px column"
            );
        }
    }
}
