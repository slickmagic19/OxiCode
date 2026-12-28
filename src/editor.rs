use crate::lang::Lang;
use crate::util::{byte_of_char, next_word_boundary, prev_word_boundary};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Home,
    End,
    DocStart,
    DocEnd,
    PageUp(usize),
    PageDown(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Insert,
    Delete,
    Multi,
    Other,
}

#[derive(Clone)]
struct Snapshot {
    lines: Vec<String>,
    cursor: Pos,
    anchor: Option<Pos>,
    extras: Vec<(Pos, Pos)>,
    bytes: usize,
}

pub struct Buffer {
    pub path: Option<PathBuf>,
    pub lines: Vec<String>,
    pub cursor: Pos,
    pub anchor: Option<Pos>,
    /// Further carets, each a (start, end) range in document order. Empty for
    /// the ordinary single-caret buffer.
    pub extras: Vec<(Pos, Pos)>,
    /// Rectangular (column) selection: (top-left, bottom-right) with the line
    /// and column pairs normalised so the first has the smaller row and both
    /// columns are ordered. Every row in the span selects the same columns.
    pub box_sel: Option<(Pos, Pos)>,
    /// Whether the buffer differs from the content last loaded from or written
    /// to disk. Kept in sync by edits, undo/redo and saves.
    pub dirty: bool,
    /// The document as last loaded, saved or reverted, used to recompute
    /// [`Buffer::dirty`] after edits and history moves.
    saved: Vec<String>,
    pub scroll_y: f32,
    pub rev: u64,
    pub lang: Lang,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    undo_bytes: usize,
    redo_bytes: usize,
    last_kind: Option<EditKind>,
    last_edit_at: f64,
    pub indent_unit: String,
    pub tab_width: usize,
    /// Column the caret is trying to reach while moving between lines, so a
    /// run of Up/Down through short lines comes back to the original column.
    want_col: Option<usize>,
    /// Disk line ending: `true` writes CRLF, `false` writes LF.
    pub eol_crlf: bool,
    /// Disk text starts with a UTF-8 byte-order mark.
    pub bom: bool,
    saved_crlf: bool,
    saved_bom: bool,
}

/// Byte offset of a caret in the newline-joined document.
fn offset_of(lines: &[String], pos: Pos) -> usize {
    let mut off = 0usize;
    for line in lines.iter().take(pos.line.min(lines.len())) {
        off += line.len() + 1;
    }
    let text = lines.get(pos.line).map(|l| l.as_str()).unwrap_or("");
    off + crate::util::byte_of_char(text, pos.col.min(text.chars().count()))
}

/// Caret for a byte offset in the newline-joined document.
fn pos_of(lines: &[String], mut off: usize) -> Pos {
    for (idx, line) in lines.iter().enumerate() {
        if off <= line.len() {
            let mut cut = off;
            while cut > 0 && !line.is_char_boundary(cut) {
                cut -= 1;
            }
            return Pos::new(idx, line[..cut].chars().count());
        }
        off = off.saturating_sub(line.len() + 1);
    }
    let last = lines.len().saturating_sub(1);
    Pos::new(
        last,
        lines.get(last).map(|l| l.chars().count()).unwrap_or(0),
    )
}

fn prev_boundary(lines: &[String], off: usize) -> usize {
    if off == 0 {
        return 0;
    }
    let flat_len = |lines: &[String]| lines.iter().map(|l| l.len() + 1).sum::<usize>();
    if off >= flat_len(lines) {
        return off;
    }
    let (line, col) = split_offset(lines, off);
    if col > 0 {
        let text = &lines[line];
        let mut cut = col.min(text.len());
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut == col && cut > 0 {
            let mut back = col - 1;
            while back > 0 && !text.is_char_boundary(back) {
                back -= 1;
            }
            return off - (col - back);
        }
        return off - (col - cut);
    }
    off - 1
}

fn next_boundary(lines: &[String], off: usize) -> usize {
    let (line, col) = split_offset(lines, off);
    let Some(text) = lines.get(line) else {
        return off;
    };
    if col < text.len() {
        let mut next = col + 1;
        while next < text.len() && !text.is_char_boundary(next) {
            next += 1;
        }
        return off + (next - col);
    }
    off + 1
}

fn split_offset(lines: &[String], mut off: usize) -> (usize, usize) {
    for (idx, line) in lines.iter().enumerate() {
        if off <= line.len() {
            return (idx, off);
        }
        off = off.saturating_sub(line.len() + 1);
    }
    let last = lines.len().saturating_sub(1);
    (last, lines.get(last).map(|l| l.len()).unwrap_or(0))
}

const MAX_UNDO: usize = 120;
const MAX_UNDO_BYTES: usize = 8 * 1024 * 1024;

fn snapshot_bytes(lines: &[String]) -> usize {
    lines.iter().map(|line| line.len() + 24).sum()
}

impl Buffer {
    pub fn from_text(path: Option<PathBuf>, text: &str) -> Self {
        let lang = path
            .as_ref()
            .map(|p| crate::lang::detect(p))
            .unwrap_or(Lang::Plain);
        let (bom, eol_crlf) = detect_format(text);
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        let lines: Vec<String> = body
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect();
        let lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        let indent_unit = detect_indent(&lines);
        let tab_width = indent_unit.len().clamp(1, 8);
        let saved = lines.clone();
        Self {
            path,
            lines,
            cursor: Pos::default(),
            anchor: None,
            extras: Vec::new(),
            box_sel: None,
            dirty: false,
            saved,
            scroll_y: 0.0,
            rev: 1,
            lang,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_bytes: 0,
            redo_bytes: 0,
            last_kind: None,
            last_edit_at: 0.0,
            indent_unit,
            tab_width,
            want_col: None,
            eol_crlf,
            bom,
            saved_crlf: eol_crlf,
            saved_bom: bom,
        }
    }

    pub fn empty() -> Self {
        Self::from_text(None, "")
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// The document as it should be written to disk: BOM restored and line
    /// endings converted to the file's CRLF or LF setting.
    pub fn disk_text(&self) -> String {
        let sep = if self.eol_crlf { "\r\n" } else { "\n" };
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        out.push_str(&self.lines.join(sep));
        out
    }

    pub fn encoding_label(&self) -> &'static str {
        if self.bom {
            "UTF-8 BOM"
        } else {
            "UTF-8"
        }
    }

    pub fn eol_label(&self) -> &'static str {
        if self.eol_crlf {
            "CRLF"
        } else {
            "LF"
        }
    }

    /// Flip the active file between LF and CRLF; written on the next save.
    pub fn toggle_eol(&mut self) {
        self.eol_crlf = !self.eol_crlf;
        self.sync_dirty();
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn line(&self, idx: usize) -> &str {
        self.lines.get(idx).map(|s| s.as_str()).unwrap_or("")
    }

    pub fn line_chars(&self, idx: usize) -> Vec<char> {
        self.line(idx).chars().collect()
    }

    pub fn len_of_line(&self, idx: usize) -> usize {
        self.line(idx).chars().count()
    }

    pub fn clamp_pos(&self, mut p: Pos) -> Pos {
        p.line = p.line.min(self.lines.len().saturating_sub(1));
        p.col = p.col.min(self.len_of_line(p.line));
        p
    }

    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            return None;
        }
        if anchor < self.cursor {
            Some((anchor, self.cursor))
        } else {
            Some((self.cursor, anchor))
        }
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    pub fn selected_text(&self) -> String {
        let Some((start, end)) = self.selection() else {
            return String::new();
        };
        if start.line == end.line {
            let chars = self.line_chars(start.line);
            return chars[start.col..end.col].iter().collect();
        }
        let mut out = String::new();
        let first = self.line_chars(start.line);
        out.extend(&first[start.col..]);
        out.push('\n');
        for l in start.line + 1..end.line {
            out.push_str(self.line(l));
            out.push('\n');
        }
        let last = self.line_chars(end.line);
        out.extend(&last[..end.col]);
        out
    }

    fn snapshot(&mut self, kind: EditKind, now: f64) {
        let coalesce = match (self.last_kind, kind) {
            (Some(EditKind::Insert), EditKind::Insert) => now - self.last_edit_at < 0.8,
            (Some(EditKind::Delete), EditKind::Delete) => now - self.last_edit_at < 0.8,
            _ => false,
        };
        if !coalesce {
            let lines = self.lines.clone();
            let bytes = snapshot_bytes(&lines);
            self.undo_stack.push(Snapshot {
                lines,
                cursor: self.cursor,
                anchor: self.anchor,
                extras: self.extras.clone(),
                bytes,
            });
            self.undo_bytes += bytes;
            while !self.undo_stack.is_empty()
                && (self.undo_stack.len() > MAX_UNDO || self.undo_bytes > MAX_UNDO_BYTES)
            {
                let dropped = self.undo_stack.remove(0);
                self.undo_bytes = self.undo_bytes.saturating_sub(dropped.bytes);
            }
        }
        self.redo_stack.clear();
        self.last_kind = Some(kind);
        self.last_edit_at = now;
    }

    fn touched(&mut self) {
        self.rev += 1;
        self.sync_dirty();
    }

    /// Recompute the unsaved flag from the actual difference against the saved
    /// content, so undoing back to what is on disk reads clean again.
    fn sync_dirty(&mut self) {
        self.dirty = self.lines != self.saved
            || self.eol_crlf != self.saved_crlf
            || self.bom != self.saved_bom;
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.lines.clone();
        self.saved_crlf = self.eol_crlf;
        self.saved_bom = self.bom;
        self.dirty = false;
        self.last_kind = None;
    }

    pub fn insert_text(&mut self, text: &str) {
        self.insert_text_at(text, now_stamp());
    }

    pub fn auto_pair(&mut self, ch: char) -> bool {
        if self.has_box_sel() {
            return false;
        }
        if matches!(ch, ')' | ']' | '}') {
            let dedented = self.dedent_before_closer(ch);
            let line: Vec<char> = self.lines[self.cursor.line].chars().collect();
            if self.cursor.col < line.len() && line[self.cursor.col] == ch {
                if dedented {
                    self.touched();
                }
                self.move_cursor(Move::Right, false);
                return true;
            }
            if dedented {
                self.touched();
            }
            return false;
        }
        let close = match ch {
            '(' => ')',
            '[' => ']',
            '{' => '}',
            '"' => '"',
            '\'' => '\'',
            '`' => '`',
            _ => return false,
        };
        if self.has_selection() {
            let selected = self.selected_text();
            self.replace_selection(&format!("{ch}{selected}{close}"));
            return true;
        }
        let line: Vec<char> = self.lines[self.cursor.line].chars().collect();
        if self.cursor.col < line.len() && line[self.cursor.col] == close {
            self.move_cursor(Move::Right, false);
            return true;
        }
        self.insert_text(&format!("{ch}{close}"));
        self.move_cursor(Move::Left, false);
        true
    }

    pub fn insert_text_at(&mut self, text: &str, now: f64) {
        if text.is_empty() {
            return;
        }
        if self.has_box_sel() {
            self.box_insert(text);
            return;
        }
        self.snapshot(EditKind::Insert, now);
        self.delete_selection_inner();
        self.insert_plain(text);
        self.touched();
    }

    /// Smart typing: pairs and closing-bracket overtype.
    pub fn insert_char(&mut self, ch: char) {
        if self.has_box_sel() {
            self.box_insert(&ch.to_string());
            return;
        }
        let now = now_stamp();
        self.snapshot(EditKind::Insert, now);
        if self.has_selection() {
            self.delete_selection_inner();
        }
        if matches!(ch, ')' | ']' | '}') {
            self.dedent_before_closer(ch);
        }
        if self.closing_overtype(ch).is_some() {
            self.move_cursor(Move::Right, false);
            self.touched();
            self.last_kind = Some(EditKind::Insert);
            return;
        }
        if let Some((open, close)) = bracket_pair(ch) {
            self.insert_plain(&format!("{open}{close}"));
            self.cursor.col -= 1;
        } else {
            self.insert_plain(&ch.to_string());
        }
        self.touched();
    }

    fn closing_overtype(&self, ch: char) -> Option<()> {
        let chars = self.line_chars(self.cursor.line);
        if chars.get(self.cursor.col) != Some(&ch) {
            return None;
        }
        match ch {
            ')' | ']' | '}' | '"' | '\'' => Some(()),
            _ => None,
        }
    }

    /// Line of the innermost unmatched `open` bracket ahead of the caret.
    fn matching_open_line(&self, open: char, close: char) -> Option<usize> {
        let mut stack: Vec<usize> = Vec::new();
        for (li, line) in self.lines.iter().enumerate().take(self.cursor.line + 1) {
            let chars: Vec<char> = line.chars().collect();
            let limit = if li == self.cursor.line {
                self.cursor.col.min(chars.len())
            } else {
                chars.len()
            };
            for &c in &chars[..limit] {
                if c == open {
                    stack.push(li);
                } else if c == close {
                    stack.pop();
                }
            }
        }
        stack.last().copied()
    }

    /// Typing a closer on a whitespace-only line pulls that line back to the
    /// indentation of its opener. Returns whether the line moved.
    fn dedent_before_closer(&mut self, ch: char) -> bool {
        let open = match ch {
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => return false,
        };
        let line = self.lines[self.cursor.line].clone();
        let prefix: String = line.chars().take(self.cursor.col).collect();
        if prefix.is_empty() || !prefix.chars().all(|c| c == ' ' || c == '\t') {
            return false;
        }
        let Some(open_line) = self.matching_open_line(open, ch) else {
            return false;
        };
        let target: String = self.lines[open_line]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        if target.chars().count() >= prefix.chars().count() {
            return false;
        }
        let rest: String = line.chars().skip(self.cursor.col).collect();
        self.lines[self.cursor.line] = format!("{target}{rest}");
        self.cursor.col = target.chars().count();
        true
    }

    fn insert_plain(&mut self, text: &str) {
        let mut parts = text.split('\n');
        let first = parts.next().unwrap_or("");
        let line = &mut self.lines[self.cursor.line];
        let byte = byte_of_char(line, self.cursor.col);
        line.insert_str(byte, first);
        self.cursor.col += first.chars().count();
        for part in parts {
            let cut = byte_of_char(&self.lines[self.cursor.line], self.cursor.col);
            let rest = self.lines[self.cursor.line].split_off(cut);
            self.cursor.line += 1;
            let new_line = format!("{part}{rest}");
            self.lines.insert(self.cursor.line, new_line);
            self.cursor.col = part.chars().count();
        }
    }

    fn delete_selection_inner(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let start_byte = byte_of_char(self.line(start.line), start.col);
        let end_byte = byte_of_char(self.line(end.line), end.col);
        if start.line == end.line {
            let line = &mut self.lines[start.line];
            line.replace_range(start_byte..end_byte, "");
        } else {
            let tail: String = self.lines[end.line][end_byte..].to_string();
            let head = &self.lines[start.line][..start_byte];
            let joined = format!("{head}{tail}");
            self.lines[start.line] = joined;
            for _ in start.line + 1..=end.line {
                self.lines.remove(start.line + 1);
            }
        }
        self.cursor = start;
        self.anchor = None;
        self.touched();
        true
    }

    pub fn delete_selection(&mut self) -> bool {
        let now = now_stamp();
        let had = self.has_selection();
        if had {
            self.snapshot(EditKind::Delete, now);
            self.delete_selection_inner();
        }
        had
    }

    pub fn newline(&mut self) {
        if self.has_box_sel() {
            self.box_insert("\n");
            return;
        }
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        if self.has_selection() {
            self.delete_selection_inner();
        }
        let current = self.line_chars(self.cursor.line);
        let mut before: String = current[..self.cursor.col.min(current.len())]
            .iter()
            .collect();
        let mut after: String = current[self.cursor.col.min(current.len())..]
            .iter()
            .collect();
        let mut base_indent: String = before
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        if before.chars().all(|c| c == ' ' || c == '\t') {
            let indent_len = current
                .iter()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count();
            if indent_len > before.chars().count() {
                base_indent = current[..indent_len].iter().collect();
                before = base_indent.clone();
                after = current[indent_len..].iter().collect();
            }
        }
        let trimmed = before.trim_end();
        let last = trimmed.chars().last();
        let opens = matches!(last, Some('{') | Some('(') | Some('['))
            || (last == Some(':') && self.lang == Lang::Python);
        let extra = if opens {
            self.indent_unit.clone()
        } else {
            String::new()
        };
        if opens && is_closing_only(&after) {
            let inner_indent = format!("{base_indent}{extra}");
            self.lines[self.cursor.line] = before.clone();
            self.lines
                .insert(self.cursor.line + 1, inner_indent.clone());
            self.lines
                .insert(self.cursor.line + 2, format!("{base_indent}{after}"));
            self.cursor = Pos::new(self.cursor.line + 1, inner_indent.chars().count());
            self.touched();
            return;
        }
        let next_indent = format!("{base_indent}{extra}");
        self.lines[self.cursor.line] = before.clone();
        self.lines
            .insert(self.cursor.line + 1, format!("{next_indent}{after}"));
        self.cursor = Pos::new(self.cursor.line + 1, next_indent.chars().count());
        self.touched();
    }

    pub fn backspace(&mut self) {
        if self.has_box_sel() {
            self.box_delete();
            return;
        }
        let now = now_stamp();
        if !self.has_selection() && self.cursor.col > 0 {
            let chars: Vec<char> = self.lines[self.cursor.line].chars().collect();
            if self.cursor.col < chars.len() {
                let prev = chars[self.cursor.col - 1];
                let next = chars[self.cursor.col];
                let paired = matches!(
                    (prev as u32, next as u32),
                    (40, 41) | (91, 93) | (123, 125) | (34, 34) | (39, 39) | (96, 96)
                );
                if paired {
                    self.anchor = Some(Pos::new(self.cursor.line, self.cursor.col - 1));
                    self.cursor.col += 1;
                    self.delete_selection();
                    return;
                }
            }
        }
        if self.has_selection() {
            self.snapshot(EditKind::Delete, now);
            self.delete_selection_inner();
            return;
        }
        self.snapshot(EditKind::Delete, now);
        if self.cursor.col > 0 {
            let chars = self.line_chars(self.cursor.line);
            // Delete an empty pair as a unit.
            if self.cursor.col >= 1 && self.cursor.col < chars.len() {
                let prev = chars[self.cursor.col - 1];
                let cur = chars[self.cursor.col];
                if is_pair(prev, cur) {
                    let line = &mut self.lines[self.cursor.line];
                    let b0 = byte_of_char(line, self.cursor.col - 1);
                    let b1 = byte_of_char(line, self.cursor.col + 1);
                    line.replace_range(b0..b1, "");
                    self.cursor.col -= 1;
                    self.touched();
                    return;
                }
            }
            let line = &mut self.lines[self.cursor.line];
            let b1 = byte_of_char(line, self.cursor.col);
            let b0 = byte_of_char(line, self.cursor.col - 1);
            line.replace_range(b0..b1, "");
            self.cursor.col -= 1;
            self.touched();
        } else if self.cursor.line > 0 {
            let prev_len = self.len_of_line(self.cursor.line - 1);
            let line = self.lines.remove(self.cursor.line);
            self.lines[self.cursor.line - 1].push_str(&line);
            self.cursor = Pos::new(self.cursor.line - 1, prev_len);
            self.touched();
        }
    }

    pub fn delete_forward(&mut self) {
        if self.has_box_sel() {
            self.box_delete();
            return;
        }
        let now = now_stamp();
        if self.has_selection() {
            self.snapshot(EditKind::Delete, now);
            self.delete_selection_inner();
            return;
        }
        self.snapshot(EditKind::Delete, now);
        let len = self.len_of_line(self.cursor.line);
        if self.cursor.col < len {
            let line = &mut self.lines[self.cursor.line];
            let b0 = byte_of_char(line, self.cursor.col);
            let b1 = byte_of_char(line, self.cursor.col + 1);
            line.replace_range(b0..b1, "");
            self.touched();
        } else if self.cursor.line + 1 < self.lines.len() {
            let next = self.lines.remove(self.cursor.line + 1);
            self.lines[self.cursor.line].push_str(&next);
            self.touched();
        }
    }

    pub fn indent(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let unit = self.indent_unit.clone();
        let range: Vec<usize> = match self.selection() {
            Some((s, e)) => (s.line..=e.line).collect(),
            None => vec![self.cursor.line],
        };
        for idx in range {
            self.lines[idx].insert_str(0, &unit);
        }
        self.cursor.col += unit.chars().count();
        if let Some(a) = self.anchor.as_mut() {
            a.col += unit.chars().count();
        }
        self.touched();
    }

    pub fn outdent(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let range: Vec<usize> = match self.selection() {
            Some((s, e)) => (s.line..=e.line).collect(),
            None => vec![self.cursor.line],
        };
        for idx in range {
            let remove = if self.lines[idx].starts_with('\t') {
                1
            } else {
                4.min(self.lines[idx].len())
            };
            if remove > 0 {
                self.lines[idx].drain(..remove);
            }
        }
        self.cursor.col = self
            .cursor
            .col
            .saturating_sub(self.indent_unit.chars().count());
        if let Some(a) = self.anchor.as_mut() {
            a.line = a.line.min(self.lines.len() - 1);
            a.col = a.col.saturating_sub(self.indent_unit.chars().count());
        }
        self.touched();
    }

    /// Ctrl+Enter: open a new line under this one, indented like it.
    pub fn insert_line_below(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Insert, now);
        let line = self.cursor.line;
        let indent: String = self.lines[line]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.lines.insert(line + 1, indent.clone());
        self.cursor = Pos::new(line + 1, indent.chars().count());
        self.anchor = None;
        self.want_col = None;
        self.touched();
    }

    /// Ctrl+Shift+Enter: the same, above the current line.
    pub fn insert_line_above(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Insert, now);
        let line = self.cursor.line;
        let indent: String = self.lines[line]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.lines.insert(line, indent.clone());
        self.cursor = Pos::new(line, indent.chars().count());
        self.anchor = None;
        self.want_col = None;
        self.touched();
    }

    /// Shift+Alt+Up: copy the current line (or block) above itself.
    pub fn duplicate_line_up(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let (start, end) = match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        };
        let block: Vec<String> = self.lines[start..=end].to_vec();
        let count = block.len();
        for (offset, line) in block.into_iter().enumerate() {
            self.lines.insert(start + offset, line);
        }
        self.cursor.line += count;
        if let Some(a) = self.anchor.as_mut() {
            a.line += count;
        }
        self.touched();
    }

    /// Ctrl+K Ctrl+X: drop trailing whitespace from every line touched.
    pub fn trim_trailing_whitespace(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let range: Vec<usize> = match self.selection() {
            Some((s, e)) => (s.line..=e.line).collect(),
            None => (0..self.lines.len()).collect(),
        };
        for idx in range {
            let trimmed = self.lines[idx].trim_end().to_string();
            self.lines[idx] = trimmed;
        }
        self.cursor = self.clamp_pos(self.cursor);
        self.anchor = self.anchor.map(|a| self.clamp_pos(a));
        self.touched();
    }

    /// Column and row of the first index at or after `from` holding `needle`.
    pub fn find_after(&self, needle: &str, from: Pos) -> Option<Pos> {
        if needle.is_empty() {
            return None;
        }
        let chars: Vec<char> = needle.chars().collect();
        for line in from.line..self.lines.len() {
            let hay = self.line_chars(line);
            let start = if line == from.line {
                from.col.min(hay.len())
            } else {
                0
            };
            let mut i = start;
            while i + chars.len() <= hay.len() {
                if hay[i..i + chars.len()] == chars[..] {
                    return Some(Pos::new(line, i));
                }
                i += 1;
            }
        }
        None
    }

    pub fn duplicate_line(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let (start, end) = match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        };
        let block: Vec<String> = self.lines[start..=end].to_vec();
        let count = block.len();
        for (offset, line) in block.into_iter().enumerate() {
            self.lines.insert(end + 1 + offset, line);
        }
        self.cursor.line = (self.cursor.line + count).min(self.lines.len() - 1);
        self.anchor = None;
        self.touched();
    }

    pub fn move_lines(&mut self, down: bool) {
        let (start, end) = match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        };
        if down {
            if end + 1 >= self.lines.len() {
                return;
            }
            let now = now_stamp();
            self.snapshot(EditKind::Other, now);
            self.lines[start..=end + 1].rotate_right(1);
            self.cursor.line += 1;
            if let Some(a) = self.anchor.as_mut() {
                a.line += 1;
            }
        } else {
            if start == 0 {
                return;
            }
            let now = now_stamp();
            self.snapshot(EditKind::Other, now);
            self.lines[start - 1..=end].rotate_left(1);
            self.cursor.line = self.cursor.line.saturating_sub(1);
            if let Some(a) = self.anchor.as_mut() {
                a.line = a.line.saturating_sub(1);
            }
        }
        self.touched();
    }

    pub fn delete_line(&mut self) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let (start, end) = match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        };
        if self.lines.len() - (end - start + 1) < 1 {
            self.lines = vec![String::new()];
        } else {
            self.lines.drain(start..=end);
        }
        self.cursor.line = start.min(self.lines.len() - 1);
        self.cursor.col = self
            .cursor
            .col
            .min(self.lines[self.cursor.line].chars().count());
        self.anchor = None;
        self.touched();
    }

    pub fn replace_ranges(&mut self, ranges: &[(Pos, Pos)], text: &str) -> usize {
        if ranges.is_empty() {
            return 0;
        }
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let mut per_line: std::collections::BTreeMap<usize, Vec<(usize, usize)>> =
            std::collections::BTreeMap::new();
        for (start, end) in ranges {
            if start.line < self.lines.len() {
                per_line
                    .entry(start.line)
                    .or_default()
                    .push((start.col, end.col));
            }
        }
        let mut count = 0usize;
        for (line, mut spans) in per_line {
            spans.sort_unstable();
            spans.dedup();
            let mut chars: Vec<char> = self.lines[line].chars().collect();
            for (s, e) in spans.iter().rev() {
                let s = (*s).min(chars.len());
                let e = (*e).min(chars.len());
                if s < e {
                    chars.splice(s..e, text.chars());
                    count += 1;
                }
            }
            self.lines[line] = chars.into_iter().collect();
        }
        if count > 0 {
            self.cursor = self.clamp_pos(self.cursor);
            self.anchor = None;
            self.touched();
        }
        count
    }

    pub fn replace_selection(&mut self, text: &str) {
        if self.has_selection() {
            self.delete_selection();
        }
        self.insert_text(text);
    }

    pub fn toggle_comment(&mut self) {
        match comment_kind(self.lang) {
            CommentKind::None => {}
            CommentKind::Line(token) => {
                let (start, end) = self.comment_span();
                let all_commented = (start..=end).all(|i| {
                    let t = self.lines[i].trim_start();
                    t.is_empty() || t.starts_with(token)
                });
                self.set_comment(!all_commented);
            }
            CommentKind::Block(open, close) => self.toggle_block_comment(open, close),
        }
    }

    fn comment_span(&self) -> (usize, usize) {
        match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        }
    }

    fn min_line_indent(&self, start: usize, end: usize) -> usize {
        self.lines
            .iter()
            .take(end + 1)
            .skip(start)
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
            .min()
            .unwrap_or(0)
    }

    fn finish_comment_edit(&mut self) {
        let cursor = self.clamp_pos(self.cursor);
        self.cursor = cursor;
        let anchor = self.anchor.map(|a| self.clamp_pos(a));
        self.anchor = anchor;
        self.touched();
    }

    /// Ctrl+K Ctrl+C / Ctrl+K Ctrl+U: add or remove the line comment outright
    /// instead of flipping whichever state the block is in.
    pub fn set_comment(&mut self, on: bool) {
        match comment_kind(self.lang) {
            CommentKind::None => {}
            CommentKind::Line(token) => self.set_line_comment(token, on),
            CommentKind::Block(open, close) => {
                let (start, end) = self.comment_span();
                let wrapped = self.block_wrapped(open, close, start, end);
                if on && !wrapped {
                    self.wrap_block(open, close, start, end);
                } else if !on && wrapped {
                    self.unwrap_block(open, close, start, end);
                }
            }
        }
    }

    fn set_line_comment(&mut self, token: &str, on: bool) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let (start, end) = self.comment_span();
        if on {
            let min_indent = self.min_line_indent(start, end);
            for line in self.lines.iter_mut().take(end + 1).skip(start) {
                if line.trim().is_empty() || line.trim_start().starts_with(token) {
                    continue;
                }
                let pos = byte_of_char(line, min_indent);
                line.insert_str(pos, &format!("{token} "));
            }
        } else {
            for line in self.lines.iter_mut().take(end + 1).skip(start) {
                if line.trim().is_empty() {
                    continue;
                }
                if !line.trim_start().starts_with(token) {
                    continue;
                }
                let indent = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
                let pos = byte_of_char(line, indent);
                let mut remove = token.len();
                if line[pos + remove..].starts_with(' ') {
                    remove += 1;
                }
                line.replace_range(pos..pos + remove, "");
            }
        }
        self.finish_comment_edit();
    }

    fn block_wrapped(&self, open: &str, close: &str, start: usize, end: usize) -> bool {
        let first = (start..=end).find(|&i| !self.lines[i].trim().is_empty());
        let last = (start..=end).rev().find(|&i| !self.lines[i].trim().is_empty());
        match (first, last) {
            (Some(f), Some(l)) => {
                self.lines[f].trim_start().starts_with(open)
                    && self.lines[l].trim_end().ends_with(close)
            }
            _ => false,
        }
    }

    fn wrap_block(&mut self, open: &str, close: &str, start: usize, end: usize) {
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let first = (start..=end).find(|&i| !self.lines[i].trim().is_empty());
        let last = (start..=end).rev().find(|&i| !self.lines[i].trim().is_empty());
        match (first, last) {
            (Some(f), Some(l)) => {
                let indent = self.min_line_indent(f, f);
                let pos = byte_of_char(&self.lines[f], indent);
                self.lines[f].insert_str(pos, &format!("{open} "));
                let trimmed_len = self.lines[l].trim_end().chars().count();
                let pos = byte_of_char(&self.lines[l], trimmed_len);
                self.lines[l].insert_str(pos, &format!(" {close}"));
            }
            _ => {
                let text = format!("{open}  {close}");
                self.insert_plain(&text);
                let back = close.chars().count() + 1;
                self.cursor.col = self.cursor.col.saturating_sub(back);
            }
        }
        self.finish_comment_edit();
    }

    fn unwrap_block(&mut self, open: &str, close: &str, start: usize, end: usize) {
        let first = (start..=end).find(|&i| !self.lines[i].trim().is_empty());
        let last = (start..=end).rev().find(|&i| !self.lines[i].trim().is_empty());
        let (Some(f), Some(l)) = (first, last) else {
            return;
        };
        if !(self.lines[f].trim_start().starts_with(open) && self.lines[l].trim_end().ends_with(close))
        {
            return;
        }
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        if let Some(pos) = self.lines[f].find(open) {
            let mut remove = open.len();
            if self.lines[f][pos + remove..].starts_with(' ') {
                remove += 1;
            }
            self.lines[f].replace_range(pos..pos + remove, "");
        }
        let line = self.lines[l].clone();
        if let Some(pos) = line.rfind(close) {
            let mut remove_start = pos;
            if remove_start > 0 && line.as_bytes()[remove_start - 1] == b' ' {
                remove_start -= 1;
            }
            self.lines[l].replace_range(remove_start..pos + close.len(), "");
        }
        self.finish_comment_edit();
    }

    fn toggle_block_comment(&mut self, open: &str, close: &str) {
        let (start, end) = self.comment_span();
        if self.block_wrapped(open, close, start, end) {
            self.unwrap_block(open, close, start, end);
        } else {
            self.wrap_block(open, close, start, end);
        }
    }

    pub fn move_cursor(&mut self, mv: Move, extend: bool) {
        self.box_sel = None;
        let prev = self.cursor;
        // A plain Left or Right folds a selection to its edge instead of
        // stepping past it, the way VS Code does; Shift keeps extending.
        if !extend && matches!(mv, Move::Left | Move::Right) {
            if let Some(anchor) = self.anchor.filter(|anchor| *anchor != prev) {
                self.cursor = match mv {
                    Move::Left => anchor.min(prev),
                    _ => anchor.max(prev),
                };
                self.anchor = None;
                self.want_col = None;
                return;
            }
        }
        let col = self.cursor.col;
        let line = self.cursor.line;
        let target = match mv {
            Move::Left => {
                if col > 0 {
                    Pos::new(line, col - 1)
                } else if line > 0 {
                    Pos::new(line - 1, self.len_of_line(line - 1))
                } else {
                    Pos::new(0, 0)
                }
            }
            Move::Right => {
                if col < self.len_of_line(line) {
                    Pos::new(line, col + 1)
                } else if line + 1 < self.lines.len() {
                    Pos::new(line + 1, 0)
                } else {
                    Pos::new(line, col)
                }
            }
            Move::Up => {
                let target = line.saturating_sub(1);
                Pos::new(target, self.sticky_col(col, target))
            }
            Move::Down => Pos::new(
                (line + 1).min(self.lines.len() - 1),
                self.sticky_col(col, line + 1),
            ),
            Move::WordLeft => {
                let chars = self.line_chars(line);
                let c = prev_word_boundary(&chars, col);
                if c == col && line > 0 {
                    Pos::new(line - 1, self.len_of_line(line - 1))
                } else {
                    Pos::new(line, c)
                }
            }
            Move::WordRight => {
                let chars = self.line_chars(line);
                let c = next_word_boundary(&chars, col);
                if c == col && line + 1 < self.lines.len() {
                    Pos::new(line + 1, 0)
                } else {
                    Pos::new(line, c)
                }
            }
            Move::Home => {
                let chars = self.line_chars(line);
                let indent = chars
                    .iter()
                    .take_while(|c| **c == ' ' || **c == '\t')
                    .count();
                if col == indent {
                    Pos::new(line, 0)
                } else {
                    Pos::new(line, indent)
                }
            }
            Move::End => Pos::new(line, self.len_of_line(line)),
            Move::DocStart => Pos::new(0, 0),
            Move::DocEnd => {
                let last = self.lines.len() - 1;
                Pos::new(last, self.len_of_line(last))
            }
            Move::PageUp(n) => {
                let target = line.saturating_sub(n);
                Pos::new(target, self.sticky_col(col, target))
            }
            Move::PageDown(n) => {
                let target = (line + n).min(self.lines.len() - 1);
                Pos::new(target, self.sticky_col(col, target))
            }
        };
        let vertical = matches!(
            mv,
            Move::Up | Move::Down | Move::PageUp(_) | Move::PageDown(_)
        );
        if !vertical {
            self.want_col = None;
        }
        self.cursor = self.clamp_pos(target);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(prev);
            }
        } else {
            self.anchor = None;
        }
    }

    /// Column for a vertical move: the remembered one while it still fits, so
    /// passing through a short line does not lose the caret's column.
    fn sticky_col(&mut self, col: usize, target: usize) -> usize {
        let want = self.want_col.unwrap_or(col);
        self.want_col = Some(want);
        want.min(self.len_of_line(target.min(self.lines.len() - 1)))
    }

    /// Ctrl+Backspace: drop the word behind the caret, or the run of
    /// punctuation in front of it, the way VS Code splits the two.
    pub fn delete_word_back(&mut self) {
        let now = now_stamp();
        if self.has_selection() {
            self.snapshot(EditKind::Delete, now);
            self.delete_selection_inner();
            return;
        }
        if self.cursor.col == 0 {
            self.backspace();
            return;
        }
        self.snapshot(EditKind::Delete, now);
        let chars = self.line_chars(self.cursor.line);
        let mut start = self.cursor.col.min(chars.len());
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        if start > 0 && crate::util::is_word_char(chars[start - 1]) {
            while start > 0 && crate::util::is_word_char(chars[start - 1]) {
                start -= 1;
            }
        } else {
            while start > 0
                && !chars[start - 1].is_whitespace()
                && !crate::util::is_word_char(chars[start - 1])
            {
                start -= 1;
            }
        }
        let line = &mut self.lines[self.cursor.line];
        let b0 = byte_of_char(line, start);
        let b1 = byte_of_char(line, self.cursor.col.min(line.chars().count()));
        line.replace_range(b0..b1, "");
        self.cursor.col = start;
        self.want_col = None;
        self.touched();
    }

    /// Ctrl+Delete: the same split, looking ahead instead of behind.
    pub fn delete_word_forward(&mut self) {
        let now = now_stamp();
        if self.has_selection() {
            self.snapshot(EditKind::Delete, now);
            self.delete_selection_inner();
            return;
        }
        let chars = self.line_chars(self.cursor.line);
        if self.cursor.col >= chars.len() {
            self.delete_forward();
            return;
        }
        self.snapshot(EditKind::Delete, now);
        let mut end = self.cursor.col;
        if !crate::util::is_word_char(chars[end]) && !chars[end].is_whitespace() {
            while end < chars.len()
                && !crate::util::is_word_char(chars[end])
                && !chars[end].is_whitespace()
            {
                end += 1;
            }
        } else {
            while end < chars.len() && chars[end].is_whitespace() {
                end += 1;
            }
            while end < chars.len() && crate::util::is_word_char(chars[end]) {
                end += 1;
            }
        }
        let line = &mut self.lines[self.cursor.line];
        let b0 = byte_of_char(line, self.cursor.col);
        let b1 = byte_of_char(line, end);
        line.replace_range(b0..b1, "");
        self.want_col = None;
        self.touched();
    }

    pub fn set_cursor(&mut self, pos: Pos, extend: bool) {
        self.box_sel = None;
        self.want_col = None;
        let target = self.clamp_pos(pos);
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = target;
    }

    pub fn select_all(&mut self) {
        self.box_sel = None;
        let last = self.lines.len() - 1;
        self.anchor = Some(Pos::new(0, 0));
        self.cursor = Pos::new(last, self.len_of_line(last));
    }

    pub fn select_line(&mut self) {
        self.box_sel = None;
        let line = self.cursor.line;
        self.anchor = Some(Pos::new(line, 0));
        self.cursor = Pos::new(line, self.len_of_line(line));
    }

    pub fn select_word(&mut self) {
        self.box_sel = None;
        let chars = self.line_chars(self.cursor.line);
        let mut start = self.cursor.col.min(chars.len());
        while start > 0 && crate::util::is_word_char(chars[start - 1]) {
            start -= 1;
        }
        let mut end = self.cursor.col.min(chars.len());
        while end < chars.len() && crate::util::is_word_char(chars[end]) {
            end += 1;
        }
        self.anchor = Some(Pos::new(self.cursor.line, start));
        self.cursor = Pos::new(self.cursor.line, end);
    }

    // ---- multiple carets -------------------------------------------------
    //
    // The primary caret stays in `cursor`/`anchor`; `extras` holds the rest as
    // ordered ranges. Edits rebuild the document once from byte offsets, so
    // every caret lands where it should without incremental shifting.

    pub fn multi(&self) -> bool {
        !self.extras.is_empty()
    }

    /// Every caret, primary included, in document order.
    pub fn all_ranges(&self) -> Vec<(Pos, Pos)> {
        let mut out: Vec<(Pos, Pos)> = self.extras.clone();
        if let Some((a, b)) = self.selection() {
            out.push((a, b));
        } else {
            out.push((self.cursor, self.cursor));
        }
        out.sort_by_key(|(a, b)| (a.line, a.col, b.line, b.col));
        out.dedup();
        out
    }

    pub fn clear_extras(&mut self) {
        self.extras.clear();
    }

    /// Ctrl+U: undo the last caret that was added.
    pub fn pop_extra(&mut self) -> bool {
        self.extras.pop().is_some()
    }

    /// Replace the whole document, keeping one undo step for it.
    pub fn replace_all_text(&mut self, text: &str) {
        let lines: Vec<String> = text.split('\n').map(|l| l.to_string()).collect();
        if lines == self.lines {
            return;
        }
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        self.lines = if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        };
        self.cursor = self.clamp_pos(self.cursor);
        self.anchor = None;
        self.extras.clear();
        self.box_sel = None;
        self.touched();
    }

    /// Alt+click: add a caret, or a caret with the word under it selected.
    pub fn add_caret(&mut self, pos: Pos, select_word: bool) {
        self.box_sel = None;
        let pos = self.clamp_pos(pos);
        if pos == self.cursor || pos == self.anchor.unwrap_or(self.cursor) {
            return;
        }
        if select_word {
            let saved = (self.cursor, self.anchor);
            self.cursor = pos;
            self.anchor = None;
            self.select_word();
            let range = self.selection().unwrap_or((pos, pos));
            self.cursor = saved.0;
            self.anchor = saved.1;
            self.extras.push(range);
        } else {
            self.extras.push((pos, pos));
        }
        self.extras.sort_by_key(|(a, _)| (a.line, a.col));
        self.extras.dedup();
    }

    /// Ctrl+Alt+Up / Ctrl+Alt+Down: stack a caret on the neighbouring line.
    pub fn add_caret_line(&mut self, down: bool) {
        self.box_sel = None;
        let ranges = self.all_ranges();
        let (base, line) = if down {
            let base = ranges.last().map(|(_, e)| *e).unwrap_or(self.cursor);
            (base, base.line + 1)
        } else {
            let base = ranges.first().map(|(s, _)| *s).unwrap_or(self.cursor);
            (base, base.line.saturating_sub(1))
        };
        if !down && base.line == 0 || line >= self.lines.len() {
            return;
        }
        let col = base.col.min(self.len_of_line(line));
        let caret = (Pos::new(line, col), Pos::new(line, col));
        let primary = self.selection().unwrap_or((self.cursor, self.cursor));
        if self.all_ranges().contains(&caret) || caret == primary {
            return;
        }
        self.extras.push(caret);
        self.extras.sort_by_key(|(a, _)| (a.line, a.col));
        self.extras.dedup();
    }

    /// Select the next occurrence of the current selection as another caret.
    pub fn add_next_occurrence(&mut self) -> bool {
        self.box_sel = None;
        let Some(text) = self.selection().map(|_| self.selected_text()) else {
            return false;
        };
        if text.is_empty() {
            return false;
        }
        let after = self
            .all_ranges()
            .iter()
            .map(|(_, e)| *e)
            .max()
            .unwrap_or(self.cursor);
        let mut search = after;
        for _ in 0..2 {
            let Some(found) = self.find_after(&text, search) else {
                break;
            };
            let end = Pos::new(found.line, found.col + text.chars().count());
            let taken = self
                .all_ranges()
                .iter()
                .any(|(s, _)| *s == found && Pos::new(s.line, s.col + text.chars().count()) == end);
            if !taken {
                self.extras.push((found, end));
                self.extras.sort_by_key(|(a, _)| (a.line, a.col));
                self.extras.dedup();
                return true;
            }
            search = end;
        }
        false
    }

    /// Replace every caret's selection with `text`.
    pub fn insert_all(&mut self, text: &str) {
        let ranges = self.all_ranges();
        let mut slots = Vec::with_capacity(ranges.len());
        for (a, b) in ranges {
            slots.push((offset_of(&self.lines, a), offset_of(&self.lines, b.max(a))));
        }
        self.apply_slots(&slots, text, EditKind::Multi);
    }

    /// Delete one character (or the selection) at every caret.
    pub fn backspace_all(&mut self) {
        let ranges = self.all_ranges();
        let mut slots = Vec::with_capacity(ranges.len());
        for (a, b) in ranges {
            let start = offset_of(&self.lines, a);
            let end = offset_of(&self.lines, b);
            if start < end {
                slots.push((start, end));
            } else {
                slots.push((prev_boundary(&self.lines, start), start));
            }
        }
        self.apply_slots(&slots, "", EditKind::Multi);
    }

    /// Delete forward at every caret.
    pub fn delete_all(&mut self) {
        let ranges = self.all_ranges();
        let mut slots = Vec::with_capacity(ranges.len());
        for (a, b) in ranges {
            let start = offset_of(&self.lines, a);
            let end = offset_of(&self.lines, b);
            if start < end {
                slots.push((start, end));
            } else {
                slots.push((start, next_boundary(&self.lines, start)));
            }
        }
        self.apply_slots(&slots, "", EditKind::Multi);
    }

    // ---- column / box selection ------------------------------------------

    pub fn has_box_sel(&self) -> bool {
        self.box_sel.is_some()
    }

    /// Alt+drag: a rectangular selection spanning whole rows between the two
    /// corners, with both columns kept ordered.
    pub fn set_box_sel(&mut self, a: Pos, b: Pos) {
        let a = self.clamp_pos(a);
        let b = self.clamp_pos(b);
        let (lo, hi) = if (a.line, a.col) <= (b.line, b.col) {
            (a, b)
        } else {
            (b, a)
        };
        let col_lo = lo.col.min(hi.col);
        let col_hi = lo.col.max(hi.col);
        if lo.line == hi.line && col_lo == col_hi {
            self.box_sel = None;
            return;
        }
        self.box_sel = Some((Pos::new(lo.line, col_lo), Pos::new(hi.line, col_hi)));
    }

    pub fn clear_box_sel(&mut self) {
        self.box_sel = None;
    }

    fn box_slots(&self) -> Vec<(usize, usize)> {
        let Some((lo, hi)) = self.box_sel else {
            return Vec::new();
        };
        let last = hi.line.min(self.lines.len().saturating_sub(1));
        let mut slots = Vec::with_capacity(last.saturating_sub(lo.line) + 1);
        for line in lo.line..=last {
            let len = self.len_of_line(line);
            let from = lo.col.min(len);
            let to = hi.col.min(len).max(from);
            slots.push((
                offset_of(&self.lines, Pos::new(line, from)),
                offset_of(&self.lines, Pos::new(line, to)),
            ));
        }
        slots
    }

    /// Typing over a column selection replaces the selected columns on every
    /// row with `text` in one undo step.
    pub fn box_insert(&mut self, text: &str) {
        let slots = self.box_slots();
        if slots.is_empty() {
            return;
        }
        self.apply_slots(&slots, text, EditKind::Multi);
    }

    /// Backspace/Delete over a column selection removes the selected columns
    /// from every row.
    pub fn box_delete(&mut self) -> bool {
        let had = self.has_box_sel();
        if !had {
            return false;
        }
        let slots = self.box_slots();
        self.apply_slots(&slots, "", EditKind::Multi);
        true
    }

    /// The column selection's text, one row per line.
    pub fn box_text(&self) -> String {
        let Some((lo, hi)) = self.box_sel else {
            return String::new();
        };
        let last = hi.line.min(self.lines.len().saturating_sub(1));
        let mut rows = Vec::new();
        for line in lo.line..=last {
            let chars = self.line_chars(line);
            let from = lo.col.min(chars.len());
            let to = hi.col.min(chars.len()).max(from);
            rows.push(chars[from..to].iter().collect::<String>());
        }
        rows.join("\n")
    }

    /// Rebuild the document applying `text` over each byte range in one step.
    fn apply_slots(&mut self, slots: &[(usize, usize)], text: &str, kind: EditKind) {
        if slots.is_empty() {
            return;
        }
        let now = now_stamp();
        self.snapshot(kind, now);
        let flat = self.lines.join("\n");
        let mut out = String::with_capacity(flat.len() + text.len() * slots.len());
        let mut ends = Vec::with_capacity(slots.len());
        let mut prev = 0usize;
        let mut dropped = 0usize;
        for &(start, end) in slots {
            let start = start.min(flat.len());
            let end = end.min(flat.len()).max(start);
            if start < prev {
                dropped += 1;
                continue;
            }
            out.push_str(&flat[prev..start]);
            out.push_str(text);
            ends.push(out.len());
            prev = end;
        }
        if dropped == slots.len() {
            return;
        }
        out.push_str(&flat[prev..]);
        self.lines = out.split('\n').map(|l| l.to_string()).collect();
        self.touched();
        let positions: Vec<Pos> = ends.iter().map(|&o| pos_of(&self.lines, o)).collect();
        self.cursor = positions.last().copied().unwrap_or(self.cursor);
        self.anchor = None;
        let primary = self.cursor;
        let mut extras: Vec<(Pos, Pos)> = positions
            .into_iter()
            .map(|p| (p, p))
            .filter(|(p, _)| *p != primary)
            .collect();
        extras.sort_by_key(|(a, _)| (a.line, a.col));
        extras.dedup();
        self.extras = extras;
        self.box_sel = None;
        self.want_col = None;
    }

    pub fn undo(&mut self) -> bool {
        let Some(snap) = self.undo_stack.pop() else {
            return false;
        };
        self.undo_bytes = self.undo_bytes.saturating_sub(snap.bytes);
        let lines = self.lines.clone();
        let bytes = snapshot_bytes(&lines);
        self.redo_stack.push(Snapshot {
            lines,
            cursor: self.cursor,
            anchor: self.anchor,
            extras: self.extras.clone(),
            bytes,
        });
        self.redo_bytes += bytes;
        while !self.redo_stack.is_empty()
            && (self.redo_stack.len() > MAX_UNDO || self.redo_bytes > MAX_UNDO_BYTES)
        {
            let dropped = self.redo_stack.remove(0);
            self.redo_bytes = self.redo_bytes.saturating_sub(dropped.bytes);
        }
        self.lines = snap.lines;
        self.cursor = self.clamp_pos(snap.cursor);
        self.anchor = snap.anchor;
        self.extras = snap
            .extras
            .into_iter()
            .map(|(a, b)| (self.clamp_pos(a), self.clamp_pos(b)))
            .collect();
        self.box_sel = None;
        self.rev += 1;
        self.sync_dirty();
        self.last_kind = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snap) = self.redo_stack.pop() else {
            return false;
        };
        self.redo_bytes = self.redo_bytes.saturating_sub(snap.bytes);
        let lines = self.lines.clone();
        let bytes = snapshot_bytes(&lines);
        self.undo_stack.push(Snapshot {
            lines,
            cursor: self.cursor,
            anchor: self.anchor,
            extras: self.extras.clone(),
            bytes,
        });
        self.undo_bytes += bytes;
        while !self.undo_stack.is_empty()
            && (self.undo_stack.len() > MAX_UNDO || self.undo_bytes > MAX_UNDO_BYTES)
        {
            let dropped = self.undo_stack.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(dropped.bytes);
        }
        self.lines = snap.lines;
        self.cursor = self.clamp_pos(snap.cursor);
        self.anchor = snap.anchor;
        self.extras = snap
            .extras
            .into_iter()
            .map(|(a, b)| (self.clamp_pos(a), self.clamp_pos(b)))
            .collect();
        self.box_sel = None;
        self.rev += 1;
        self.sync_dirty();
        self.last_kind = None;
        true
    }

    fn set_lines(&mut self, text: &str) {
        self.lines = text
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
    }

    /// Replace the whole document after an external change (agent edit).
    pub fn reload(&mut self, text: &str) {
        let (bom, crlf) = detect_format(text);
        if bom {
            self.bom = true;
        }
        if crlf {
            self.eol_crlf = true;
        }
        self.set_lines(text);
        self.cursor = self.clamp_pos(self.cursor);
        self.anchor = None;
        self.extras.clear();
        self.box_sel = None;
        self.saved = self.lines.clone();
        self.saved_crlf = self.eol_crlf;
        self.saved_bom = self.bom;
        self.dirty = false;
        self.rev += 1;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
    }

    /// Re-read the BOM and line-ending flags from raw disk content.
    pub fn set_format_from_text(&mut self, text: &str) {
        let (bom, eol_crlf) = detect_format(text);
        self.bom = bom;
        self.eol_crlf = eol_crlf;
    }

    /// Restore unsaved text on top of the on-disk baseline (crash recovery),
    /// so the dirty flag and undo-to-saved keep matching that baseline.
    pub fn restore_unsaved(&mut self, text: &str) {
        self.set_lines(text);
        self.cursor = self.clamp_pos(self.cursor);
        self.anchor = None;
        self.extras.clear();
        self.box_sel = None;
        self.rev += 1;
        self.sync_dirty();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
        self.last_kind = None;
    }

    pub fn position_label(&self) -> String {
        format!("Ln {}, Col {}", self.cursor.line + 1, self.cursor.col + 1)
    }
}

enum CommentKind {
    None,
    Line(&'static str),
    Block(&'static str, &'static str),
}

fn comment_kind(lang: Lang) -> CommentKind {
    match lang.line_comment() {
        "" => CommentKind::None,
        "<!--" => CommentKind::Block("<!--", "-->"),
        "/*" => CommentKind::Block("/*", "*/"),
        "(*" => CommentKind::Block("(*", "*)"),
        token => CommentKind::Line(token),
    }
}

fn is_pair(open: char, close: char) -> bool {
    matches!(
        (open, close),
        ('(', ')') | ('[', ']') | ('{', '}') | ('"', '"') | ('\'', '\'') | ('`', '`')
    )
}

fn bracket_pair(ch: char) -> Option<(char, char)> {
    match ch {
        '(' => Some(('(', ')')),
        '[' => Some(('[', ']')),
        '{' => Some(('{', '}')),
        '"' => Some(('"', '"')),
        '\'' => Some(('\'', '\'')),
        '`' => Some(('`', '`')),
        _ => None,
    }
}

fn is_closing_only(after: &str) -> bool {
    let t = after.trim();
    !t.is_empty()
        && matches!(t.chars().next(), Some(')' | ']' | '}'))
        && t.chars().all(|c| matches!(c, ')' | ']' | '}' | ';' | ','))
}

/// Detect a UTF-8 BOM and CRLF line endings in raw file content.
fn detect_format(text: &str) -> (bool, bool) {
    (text.starts_with('\u{feff}'), text.contains("\r\n"))
}

/// Parse the Go to Line box: `line` or `line:col`, 1-based. Invalid or
/// zero input returns `None`.
pub fn parse_goto_input(input: &str) -> Option<(usize, usize)> {
    let mut parts = input.trim().splitn(2, ':');
    let line = parts.next()?.trim().parse::<usize>().ok()?;
    if line == 0 {
        return None;
    }
    let col = match parts.next() {
        Some(raw) => raw.trim().parse::<usize>().ok().filter(|c| *c > 0).unwrap_or(1),
        None => 1,
    };
    Some((line, col))
}

fn detect_indent(lines: &[String]) -> String {
    for l in lines {
        if l.starts_with('\t') {
            return "\t".to_string();
        }
        if l.starts_with(' ') {
            let n = l.chars().take_while(|c| *c == ' ').count();
            let n = if n >= 8 { 4 } else { n.min(4) };
            return " ".repeat(n.max(2));
        }
    }
    "    ".to_string()
}

fn now_stamp() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(text: &str) -> Buffer {
        Buffer::from_text(Some(PathBuf::from("test.rs")), text)
    }

    #[test]
    fn ctrl_enter_opens_an_indented_line_below() {
        let mut b = buf("    fn go() {\n}");
        b.set_cursor(Pos::new(0, 12), false);
        b.insert_line_below();
        assert_eq!(b.text(), "    fn go() {\n    \n}");
        assert_eq!(b.cursor, Pos::new(1, 4));
    }

    #[test]
    fn ctrl_shift_enter_opens_an_indented_line_above() {
        let mut b = buf("    fn go() {");
        b.set_cursor(Pos::new(0, 13), false);
        b.insert_line_above();
        assert_eq!(b.text(), "    \n    fn go() {");
        assert_eq!(b.cursor, Pos::new(0, 4));
    }

    #[test]
    fn shift_alt_up_copies_the_line_above_and_keeps_the_caret_on_it() {
        let mut b = buf("one\ntwo\nthree");
        b.set_cursor(Pos::new(1, 1), false);
        b.duplicate_line_up();
        assert_eq!(b.text(), "one\ntwo\ntwo\nthree");
        assert_eq!(b.cursor.line, 2);
    }

    #[test]
    fn trailing_whitespace_is_trimmed_everywhere() {
        let mut b = buf("a   \nb \n c");
        b.trim_trailing_whitespace();
        assert_eq!(b.text(), "a\nb\n c");
    }

    #[test]
    fn set_comment_adds_and_removes_on_demand() {
        let mut b = buf("let x = 1;");
        b.set_comment(true);
        assert_eq!(b.text(), "// let x = 1;");
        b.set_comment(true);
        assert_eq!(b.text(), "// let x = 1;", "adding twice does not stack");
        b.set_comment(false);
        assert_eq!(b.text(), "let x = 1;");
    }

    #[test]
    fn find_after_walks_forward_and_reports_positions() {
        let mut b = buf("alpha beta alpha");
        b.set_cursor(Pos::new(0, 0), false);
        let first = b.find_after("alpha", Pos::new(0, 1)).unwrap();
        assert_eq!(first, Pos::new(0, 11));
        assert!(b.find_after("alpha", Pos::new(0, 12)).is_none());
    }

    #[test]
    fn vertical_moves_keep_the_column_across_short_lines() {
        let mut b = buf("long enough line here
short
another long enough line");
        b.set_cursor(Pos::new(0, 16), false);
        b.move_cursor(Move::Down, false);
        assert_eq!(b.cursor, Pos::new(1, 5), "clamped to the short line");
        b.move_cursor(Move::Down, false);
        assert_eq!(
            b.cursor,
            Pos::new(2, 16),
            "column comes back on the long line"
        );
    }

    #[test]
    fn left_and_right_fold_a_selection_to_its_edge() {
        let mut b = buf("abcdefghij");
        b.set_cursor(Pos::new(0, 2), false);
        b.set_cursor(Pos::new(0, 7), true);
        assert_eq!(b.selection(), Some((Pos::new(0, 2), Pos::new(0, 7))));
        b.move_cursor(Move::Left, false);
        assert_eq!(
            b.cursor,
            Pos::new(0, 2),
            "left folds to the selection start"
        );
        assert_eq!(b.selection(), None, "and drops the selection");

        b.move_cursor(Move::Right, false);
        b.set_cursor(Pos::new(0, 5), true);
        b.move_cursor(Move::Right, false);
        assert_eq!(b.cursor, Pos::new(0, 5), "right folds to the selection end");

        // Shift keeps extending instead of folding.
        b.set_cursor(Pos::new(0, 1), false);
        b.move_cursor(Move::Right, true);
        b.move_cursor(Move::Right, true);
        assert_eq!(b.selection(), Some((Pos::new(0, 1), Pos::new(0, 3))));
    }

    #[test]
    fn a_horizontal_move_drops_the_remembered_column() {
        let mut b = buf("long enough line here
short");
        b.set_cursor(Pos::new(0, 10), false);
        b.move_cursor(Move::Down, false);
        b.move_cursor(Move::Left, false);
        b.move_cursor(Move::Up, false);
        assert_eq!(
            b.cursor.col, 4,
            "Up continues from the caret, not the old column"
        );
    }

    #[test]
    fn ctrl_backspace_eats_the_word_behind_the_caret() {
        let mut b = buf("let value = compute(12);");
        b.set_cursor(Pos::new(0, 22), false);
        b.delete_word_back();
        assert_eq!(b.text(), "let value = compute();");
        b.delete_word_back();
        assert_eq!(b.text(), "let value = compute);");
    }

    #[test]
    fn ctrl_delete_eats_the_word_ahead_of_the_caret() {
        let mut b = buf("let value = compute(12);");
        b.set_cursor(Pos::new(0, 11), false);
        b.delete_word_forward();
        assert_eq!(b.text(), "let value =(12);");
    }

    #[test]
    fn auto_pairs_brackets_and_quotes() {
        let mut b = buf("");
        assert!(b.auto_pair('('));
        assert_eq!(b.text(), "()");
        assert_eq!(b.cursor, Pos::new(0, 1));
        b.insert_text("x");
        assert!(b.auto_pair(')'));
        assert_eq!(b.text(), "(x)");
        assert_eq!(b.cursor, Pos::new(0, 3));
        b.backspace();
        assert_eq!(b.text(), "(x");
    }

    #[test]
    fn wraps_selection_in_pair() {
        let mut b = buf("abc");
        b.set_cursor(Pos::new(0, 0), false);
        b.set_cursor(Pos::new(0, 3), true);
        assert!(b.auto_pair('"'));
        assert_eq!(b.text(), "\"abc\"");
    }

    #[test]
    fn replaces_all_matches() {
        let mut b = buf("a x b x
c x d");
        let ranges = vec![
            (Pos::new(0, 2), Pos::new(0, 3)),
            (Pos::new(0, 6), Pos::new(0, 7)),
            (Pos::new(1, 2), Pos::new(1, 3)),
        ];
        assert_eq!(b.replace_ranges(&ranges, "yy"), 3);
        assert_eq!(
            b.text(),
            "a yy b yy
c yy d"
        );
    }

    #[test]
    fn duplicate_and_move_lines() {
        let mut b = buf("one
two
three");
        b.cursor = Pos::new(1, 1);
        b.duplicate_line();
        assert_eq!(
            b.text(),
            "one
two
two
three"
        );
        assert_eq!(b.cursor.line, 2);
        b.move_lines(false);
        assert_eq!(
            b.text(),
            "one
two
two
three"
        );
        assert_eq!(b.cursor.line, 1);
        b.move_lines(true);
        assert_eq!(b.cursor.line, 2);
        b.delete_line();
        assert_eq!(
            b.text(),
            "one
two
three"
        );
    }

    #[test]
    fn typing_and_cursor() {
        let mut b = buf("");
        b.insert_text_at("hello", 1.0);
        assert_eq!(b.text(), "hello");
        assert_eq!(b.cursor, Pos::new(0, 5));
        b.move_cursor(Move::Left, false);
        b.insert_text_at("X", 2.0);
        assert_eq!(b.text(), "hellXo");
    }

    #[test]
    fn newline_splits_and_auto_indents() {
        let mut b = buf("fn main() {");
        b.move_cursor(Move::End, false);
        b.newline();
        assert_eq!(b.text(), "fn main() {\n    ");
        b.insert_text_at("x", 2.0);
        b.newline();
        assert_eq!(b.text(), "fn main() {\n    x\n    ");
    }

    #[test]
    fn newline_before_closing_brace_keeps_indent() {
        let mut b = buf("    }");
        b.move_cursor(Move::Home, false);
        b.move_cursor(Move::Home, false);
        b.newline();
        assert_eq!(b.text(), "    \n    }");
    }

    #[test]
    fn backspace_joins_lines() {
        let mut b = buf("ab\ncd");
        b.set_cursor(Pos::new(1, 0), false);
        b.backspace();
        assert_eq!(b.text(), "abcd");
        assert_eq!(b.cursor, Pos::new(0, 2));
    }

    #[test]
    fn backspace_deletes_empty_pair() {
        let mut b = buf("");
        b.insert_char('(');
        assert_eq!(b.text(), "()");
        assert_eq!(b.cursor, Pos::new(0, 1));
        b.backspace();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn closing_bracket_overtypes() {
        let mut b = buf("");
        b.insert_char('(');
        b.insert_char(')');
        assert_eq!(b.text(), "()");
        assert_eq!(b.cursor, Pos::new(0, 2));
    }

    #[test]
    fn selection_replace_and_delete() {
        let mut b = buf("hello world");
        b.set_cursor(Pos::new(0, 0), false);
        b.set_cursor(Pos::new(0, 5), true);
        assert_eq!(b.selected_text(), "hello");
        b.insert_text_at("goodbye", 1.0);
        assert_eq!(b.text(), "goodbye world");

        b.select_all();
        assert_eq!(b.selected_text(), "goodbye world");
        b.delete_selection();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn multi_line_selection_text() {
        let mut b = buf("one\ntwo\nthree");
        b.set_cursor(Pos::new(0, 1), false);
        b.set_cursor(Pos::new(1, 2), true);
        assert_eq!(b.selected_text(), "ne\ntw");
    }

    #[test]
    fn undo_redo_restores_edits() {
        let mut b = buf("");
        b.insert_text_at("a", 1.0);
        b.insert_text_at("b", 1.2);
        b.insert_text_at("c", 1.4);
        assert_eq!(b.text(), "abc");
        assert!(b.undo());
        assert_eq!(b.text(), "");
        assert!(b.redo());
        assert_eq!(b.text(), "abc");
        assert!(!b.redo());
    }

    #[test]
    fn undoing_back_to_saved_content_clears_dirty() {
        let mut b = buf("hello");
        b.set_cursor(Pos::new(0, 5), false);
        b.insert_text_at(" world", 1.0);
        assert_eq!(b.text(), "hello world");
        assert!(b.dirty);
        assert!(b.undo());
        assert_eq!(b.text(), "hello");
        assert!(!b.dirty, "undo back to the saved text is clean");
    }

    #[test]
    fn redo_after_undo_to_saved_dirties_again() {
        let mut b = buf("hello");
        b.set_cursor(Pos::new(0, 5), false);
        b.insert_text_at(" world", 1.0);
        assert!(b.undo());
        assert!(!b.dirty);
        assert!(b.redo());
        assert_eq!(b.text(), "hello world");
        assert!(b.dirty, "redo restores the difference from disk");
    }

    #[test]
    fn undo_partway_stays_dirty_until_saved() {
        let mut b = buf("one");
        b.set_cursor(Pos::new(0, 3), false);
        b.insert_text_at(" two", 1.0);
        b.insert_text_at(" three", 2.0);
        assert!(b.undo());
        assert_eq!(b.text(), "one two");
        assert!(b.dirty, "still differs from the saved text");
        assert!(b.undo());
        assert_eq!(b.text(), "one");
        assert!(!b.dirty);
    }

    #[test]
    fn saving_moves_the_clean_baseline() {
        let mut b = buf("one");
        b.set_cursor(Pos::new(0, 3), false);
        b.insert_text_at(" two", 1.0);
        b.mark_saved();
        assert!(!b.dirty, "a save clears the flag");
        assert!(b.undo());
        assert_eq!(b.text(), "one");
        assert!(b.dirty, "undoing past a save differs from what was written");
        assert!(b.redo());
        assert!(!b.dirty, "redoing to the saved text is clean");
    }

    #[test]
    fn new_edit_after_undoing_to_saved_dirties_again() {
        let mut b = buf("hello");
        b.set_cursor(Pos::new(0, 5), false);
        b.insert_text_at("!", 1.0);
        assert!(b.undo());
        assert!(!b.dirty);
        b.set_cursor(Pos::new(0, 5), false);
        b.insert_char('?');
        assert!(b.dirty);
    }

    #[test]
    fn recorded_text_can_be_clean_on_a_new_buffer() {
        let mut b = buf("x");
        b.reload("x");
        assert!(!b.dirty);
        b.reload("y");
        assert!(!b.dirty, "a reload adopts the file as the clean baseline");
    }

    #[test]
    fn crash_recovery_keeps_the_disk_baseline() {
        let mut b = buf("saved");
        b.restore_unsaved("unsaved edit");
        assert!(b.dirty);
        assert_eq!(b.text(), "unsaved edit");
        b.reload("saved");
        assert!(!b.dirty);
    }

    #[test]
    fn word_movement_across_lines() {
        let mut b = buf("let alpha = beta;\ngamma");
        b.set_cursor(Pos::new(0, 0), false);
        b.move_cursor(Move::WordRight, false);
        assert_eq!(b.cursor, Pos::new(0, 4));
        b.move_cursor(Move::WordRight, false);
        assert_eq!(b.cursor, Pos::new(0, 10));
    }

    #[test]
    fn indent_and_outdent() {
        let mut b = buf("a\nb");
        b.select_all();
        b.indent();
        assert_eq!(b.text(), "    a\n    b");
        b.select_all();
        b.outdent();
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn toggle_comment_on_selection() {
        let mut b = buf("let a = 1;\nlet b = 2;");
        b.select_all();
        b.toggle_comment();
        assert_eq!(b.text(), "// let a = 1;\n// let b = 2;");
        b.toggle_comment();
        assert_eq!(b.text(), "let a = 1;\nlet b = 2;");
    }

    #[test]
    fn page_moves_clamp_to_document() {
        let mut b = buf("a\nb\nc");
        b.move_cursor(Move::PageDown(10), false);
        assert_eq!(b.cursor.line, 2);
        b.move_cursor(Move::PageUp(10), false);
        assert_eq!(b.cursor.line, 0);
    }

    #[test]
    fn crlf_lines_are_normalized() {
        let b = Buffer::from_text(None, "a\r\nb\r\n");
        assert_eq!(b.lines, vec!["a", "b", ""]);
    }

    #[test]
    fn tab_indent_detection() {
        let b = Buffer::from_text(None, "\tx\n\ty");
        assert_eq!(b.indent_unit, "\t");
        let b = Buffer::from_text(None, "  x\n  y");
        assert_eq!(b.indent_unit, "  ");
    }

    #[test]
    fn a_second_caret_types_everywhere() {
        let mut b = buf("let a = 1;
let b = 2;");
        b.set_cursor(Pos::new(0, 8), false);
        b.add_caret(Pos::new(1, 8), false);
        assert!(b.multi());
        b.insert_all("x");
        assert_eq!(
            b.text(),
            "let a = x1;
let b = x2;"
        );
        assert_eq!(b.cursor, Pos::new(1, 9));
        assert_eq!(b.extras, vec![(Pos::new(0, 9), Pos::new(0, 9))]);
    }

    #[test]
    fn backspace_clears_every_caret() {
        let mut b = buf("aa
bb");
        b.set_cursor(Pos::new(0, 1), false);
        b.add_caret(Pos::new(1, 1), false);
        b.backspace_all();
        assert_eq!(
            b.text(),
            "a
b"
        );
    }

    #[test]
    fn ctrl_d_accumulates_occurrences() {
        let mut b = buf("foo bar foo baz foo");
        b.set_cursor(Pos::new(0, 1), false);
        b.select_word();
        assert!(b.add_next_occurrence());
        assert_eq!(b.extras.len(), 1);
        assert!(b.add_next_occurrence());
        assert_eq!(b.extras.len(), 2);
        assert!(!b.add_next_occurrence());
        b.insert_all("q");
        assert_eq!(b.text(), "q bar q baz q");
    }

    #[test]
    fn inserting_across_lines_keeps_carets_in_place() {
        let mut b = buf("one
two");
        b.set_cursor(Pos::new(0, 3), false);
        b.add_caret(Pos::new(1, 3), false);
        b.insert_all(
            "
X",
        );
        assert_eq!(
            b.text(),
            "one
X
two
X"
        );
        assert_eq!(b.cursor, Pos::new(3, 1));
        assert_eq!(b.extras, vec![(Pos::new(1, 1), Pos::new(1, 1))]);
    }

    #[test]
    fn movements_collapse_extra_carets() {
        let mut b = buf("aa
bb");
        b.set_cursor(Pos::new(0, 1), false);
        b.add_caret(Pos::new(1, 0), false);
        b.clear_extras();
        assert!(!b.multi());
        assert_eq!(b.cursor, Pos::new(0, 1));
    }

    #[test]
    fn selecting_every_occurrence_stops_at_the_end() {
        let mut b = buf("x x x x");
        b.set_cursor(Pos::new(0, 0), false);
        b.select_word();
        while b.add_next_occurrence() {}
        assert_eq!(b.all_ranges().len(), 4);
        assert!(b.pop_extra());
        assert_eq!(b.all_ranges().len(), 3);
    }

    #[test]
    fn replacing_the_whole_text_keeps_one_undo_step() {
        let mut b = buf("fn  main( ) {  }");
        b.replace_all_text(
            "fn main() {}
",
        );
        assert_eq!(
            b.text(),
            "fn main() {}
"
        );
        assert!(b.undo());
        assert_eq!(b.text(), "fn  main( ) {  }");
    }

    #[test]
    fn typing_over_every_occurrence_replaces_them_all() {
        let mut b = buf("aa aa aa aa");
        b.set_cursor(Pos::new(0, 0), false);
        b.select_word();
        while b.add_next_occurrence() {}
        assert_eq!(b.all_ranges().len(), 4);
        b.insert_all("b");
        assert_eq!(b.text(), "b b b b");
    }

    fn buf_ext(name: &str, text: &str) -> Buffer {
        Buffer::from_text(Some(PathBuf::from(name)), text)
    }

    #[test]
    fn auto_pairs_backticks_and_skips_matching_closers() {
        let mut b = buf("");
        assert!(b.auto_pair('`'));
        assert_eq!(b.text(), "``");
        assert_eq!(b.cursor, Pos::new(0, 1));
        assert!(b.auto_pair('`'));
        assert_eq!(b.text(), "``", "typing the closer steps over it");
        assert_eq!(b.cursor, Pos::new(0, 2));
        b.backspace();
        assert_eq!(b.text(), "`");
    }

    #[test]
    fn backspace_deletes_empty_quote_pairs() {
        let mut b = buf("");
        assert!(b.auto_pair('"'));
        assert_eq!(b.text(), "\"\"");
        b.backspace();
        assert_eq!(b.text(), "");
        assert!(b.auto_pair('\''));
        assert_eq!(b.text(), "''");
        b.backspace();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn auto_pair_wraps_selected_brackets() {
        let mut b = buf("value");
        b.select_all();
        assert!(b.auto_pair('['));
        assert_eq!(b.text(), "[value]");
    }

    #[test]
    fn colon_only_indents_after_newline_in_python() {
        let mut b = buf_ext("test.py", "def go():");
        b.move_cursor(Move::End, false);
        b.newline();
        assert_eq!(b.text(), "def go():\n    ");
        let mut r = buf("let label:");
        r.move_cursor(Move::End, false);
        r.newline();
        assert_eq!(r.text(), "let label:\n");
    }

    #[test]
    fn newline_between_a_bracket_pair_splits_the_closer_onto_its_own_line() {
        let mut b = buf("fn main() {}");
        b.set_cursor(Pos::new(0, 11), false);
        b.newline();
        assert_eq!(b.text(), "fn main() {\n    \n}");
        assert_eq!(b.cursor, Pos::new(1, 4));
    }

    #[test]
    fn typing_a_closer_on_a_whitespace_line_dedents_to_its_opener() {
        let mut b = buf("fn go() {\n    let x = 1;\n    ");
        b.set_cursor(Pos::new(2, 4), false);
        assert!(!b.auto_pair('}'));
        b.insert_text("}");
        assert_eq!(b.text(), "fn go() {\n    let x = 1;\n}");
        let mut c = buf("fn go() {\n    let x = 1;\n    ");
        c.set_cursor(Pos::new(2, 4), false);
        c.insert_char('}');
        assert_eq!(c.text(), "fn go() {\n    let x = 1;\n}");
    }

    #[test]
    fn toggle_comment_uses_each_languages_token_and_is_idempotent() {
        for (name, original, commented) in [
            ("t.rs", "let x = 1;", "// let x = 1;"),
            ("t.py", "x = 1", "# x = 1"),
            ("t.sql", "select 1;", "-- select 1;"),
            ("t.ini", "key=value", "; key=value"),
            ("t.html", "<p>hi</p>", "<!-- <p>hi</p> -->"),
            ("t.css", "a { color: red; }", "/* a { color: red; } */"),
            ("t.ml", "let x = 1", "(* let x = 1 *)"),
        ] {
            let mut b = buf_ext(name, original);
            b.toggle_comment();
            assert_eq!(b.text(), commented, "commenting {name}");
            b.toggle_comment();
            assert_eq!(b.text(), original, "uncommenting {name} restores the line");
        }
    }

    #[test]
    fn toggle_comment_indents_a_block_at_the_shared_minimum() {
        let mut b = buf("    let a = 1;\n      let b = 2;");
        b.select_all();
        b.toggle_comment();
        assert_eq!(b.text(), "    // let a = 1;\n    //   let b = 2;");
        b.toggle_comment();
        assert_eq!(b.text(), "    let a = 1;\n      let b = 2;");
    }

    #[test]
    fn toggle_comment_wraps_a_multiline_html_block() {
        let mut b = buf_ext("t.html", "<div>\n  <p>x</p>\n</div>");
        b.select_all();
        b.toggle_comment();
        assert_eq!(b.text(), "<!-- <div>\n  <p>x</p>\n</div> -->");
        b.toggle_comment();
        assert_eq!(b.text(), "<div>\n  <p>x</p>\n</div>");
    }

    #[test]
    fn comment_toggle_is_a_single_undo_step() {
        let mut b = buf("a\nb");
        b.select_all();
        b.toggle_comment();
        assert_eq!(b.text(), "// a\n// b");
        assert!(b.undo());
        assert_eq!(b.text(), "a\nb");
    }

    #[test]
    fn parse_goto_input_reads_line_and_optional_column() {
        assert_eq!(parse_goto_input("12"), Some((12, 1)));
        assert_eq!(parse_goto_input("12:5"), Some((12, 5)));
        assert_eq!(parse_goto_input(" 7 : 3 "), Some((7, 3)));
        assert_eq!(parse_goto_input("9:0"), Some((9, 1)));
        assert_eq!(parse_goto_input("0"), None);
        assert_eq!(parse_goto_input("abc"), None);
        assert_eq!(parse_goto_input(""), None);
    }

    #[test]
    fn bom_and_crlf_round_trip_through_disk_text() {
        let raw = "\u{feff}a\r\nb\r\n";
        let mut b = Buffer::from_text(Some(PathBuf::from("t.txt")), raw);
        assert!(b.bom && b.eol_crlf);
        assert_eq!(b.text(), "a\nb\n");
        assert_eq!(b.disk_text(), raw);
        assert_eq!(b.encoding_label(), "UTF-8 BOM");
        assert_eq!(b.eol_label(), "CRLF");
        b.insert_text("x");
        assert!(b.dirty);
        b.mark_saved();
        assert!(!b.dirty);
        b.toggle_eol();
        assert_eq!(b.eol_label(), "LF");
        assert!(b.dirty, "changing line endings makes the file dirty");
        assert_eq!(b.disk_text(), "\u{feff}xa\nb\n");
        b.mark_saved();
        assert!(!b.dirty);
        let plain = Buffer::from_text(Some(PathBuf::from("p.txt")), "a\nb");
        assert_eq!(plain.encoding_label(), "UTF-8");
        assert_eq!(plain.eol_label(), "LF");
    }
}
