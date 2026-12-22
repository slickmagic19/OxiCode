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
    Other,
}

#[derive(Clone)]
struct Snapshot {
    lines: Vec<String>,
    cursor: Pos,
    anchor: Option<Pos>,
    bytes: usize,
}

pub struct Buffer {
    pub path: Option<PathBuf>,
    pub lines: Vec<String>,
    pub cursor: Pos,
    pub anchor: Option<Pos>,
    pub dirty: bool,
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
        let lines: Vec<String> = text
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
        Self {
            path,
            lines,
            cursor: Pos::default(),
            anchor: None,
            dirty: false,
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
        }
    }

    pub fn empty() -> Self {
        Self::from_text(None, "")
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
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
        self.dirty = true;
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
        self.last_kind = None;
    }

    pub fn insert_text(&mut self, text: &str) {
        self.insert_text_at(text, now_stamp());
    }

    pub fn auto_pair(&mut self, ch: char) -> bool {
        if matches!(ch, ')' | ']' | '}') {
            let line: Vec<char> = self.lines[self.cursor.line].chars().collect();
            if self.cursor.col < line.len() && line[self.cursor.col] == ch {
                self.move_cursor(Move::Right, false);
                return true;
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
        self.snapshot(EditKind::Insert, now);
        self.delete_selection_inner();
        self.insert_plain(text);
        self.touched();
    }

    /// Smart typing: pairs and closing-bracket overtype.
    pub fn insert_char(&mut self, ch: char) {
        let now = now_stamp();
        self.snapshot(EditKind::Insert, now);
        if self.has_selection() {
            self.delete_selection_inner();
        }
        if self.closing_overtype(ch).is_some() {
            self.move_cursor(Move::Right, false);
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
        let opens = matches!(
            trimmed.chars().last(),
            Some('{') | Some('(') | Some('[') | Some(':')
        );
        let extra = if opens {
            self.indent_unit.clone()
        } else {
            String::new()
        };
        let next_indent = if opens && is_closing_only(&after) {
            base_indent.clone()
        } else {
            format!("{base_indent}{extra}")
        };
        self.lines[self.cursor.line] = before.clone();
        self.lines
            .insert(self.cursor.line + 1, format!("{next_indent}{after}"));
        self.cursor = Pos::new(self.cursor.line + 1, next_indent.chars().count());
        self.touched();
    }

    pub fn backspace(&mut self) {
        let now = now_stamp();
        if !self.has_selection() && self.cursor.col > 0 {
            let chars: Vec<char> = self.lines[self.cursor.line].chars().collect();
            if self.cursor.col < chars.len() {
                let prev = chars[self.cursor.col - 1];
                let next = chars[self.cursor.col];
                let paired = matches!(
                    (prev as u32, next as u32),
                    (40, 41) | (91, 93) | (123, 125) | (34, 34) | (96, 96)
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
        let token = self.lang.line_comment();
        if token.is_empty() {
            return;
        }
        let (start, end) = match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        };
        let all_commented = (start..=end).all(|i| {
            let t = self.lines[i].trim_start();
            t.is_empty() || t.starts_with(token)
        });
        self.set_comment(!all_commented);
    }

    /// Ctrl+K Ctrl+C / Ctrl+K Ctrl+U: add or remove the line comment outright
    /// instead of flipping whichever state the block is in.
    pub fn set_comment(&mut self, on: bool) {
        let token = self.lang.line_comment();
        if token.is_empty() {
            return;
        }
        let as_removal = !on;
        let now = now_stamp();
        self.snapshot(EditKind::Other, now);
        let (start, end) = match self.selection() {
            Some((s, e)) => (s.line, e.line),
            None => (self.cursor.line, self.cursor.line),
        };
        for line in self.lines.iter_mut().take(end + 1).skip(start) {
            let commented = line.trim_start().starts_with(token);
            if as_removal {
                if commented {
                    if let Some(pos) = line.find(token) {
                        let mut remove = token.len();
                        if line[pos + remove..].starts_with(' ') {
                            remove += 1;
                        }
                        line.replace_range(pos..pos + remove, "");
                    }
                }
            } else if !commented && !line.trim().is_empty() {
                let indent = line.len() - line.trim_start().len();
                line.insert_str(indent, &format!("{token} "));
            }
        }
        let cursor = self.clamp_pos(self.cursor);
        self.cursor = cursor;
        let anchor = self.anchor.map(|a| self.clamp_pos(a));
        self.anchor = anchor;
        self.touched();
    }

    pub fn move_cursor(&mut self, mv: Move, extend: bool) {
        let prev = self.cursor;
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
        let last = self.lines.len() - 1;
        self.anchor = Some(Pos::new(0, 0));
        self.cursor = Pos::new(last, self.len_of_line(last));
    }

    pub fn select_line(&mut self) {
        let line = self.cursor.line;
        self.anchor = Some(Pos::new(line, 0));
        self.cursor = Pos::new(line, self.len_of_line(line));
    }

    pub fn select_word(&mut self) {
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
        self.dirty = true;
        self.rev += 1;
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
        self.dirty = true;
        self.rev += 1;
        self.last_kind = None;
        true
    }

    /// Replace the whole document after an external change (agent edit).
    pub fn reload(&mut self, text: &str) {
        self.lines = text
            .split('\n')
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.cursor = self.clamp_pos(self.cursor);
        self.anchor = None;
        self.dirty = false;
        self.rev += 1;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
    }

    pub fn position_label(&self) -> String {
        format!("Ln {}, Col {}", self.cursor.line + 1, self.cursor.col + 1)
    }
}

fn is_pair(open: char, close: char) -> bool {
    matches!(
        (open, close),
        ('(', ')') | ('[', ']') | ('{', '}') | ('"', '"') | ('\'', '\'')
    )
}

fn bracket_pair(ch: char) -> Option<(char, char)> {
    match ch {
        '(' => Some(('(', ')')),
        '[' => Some(('[', ']')),
        '{' => Some(('{', '}')),
        '"' => Some(('"', '"')),
        '\'' => Some(('\'', '\'')),
        _ => None,
    }
}

fn is_closing_only(after: &str) -> bool {
    let t = after.trim();
    !t.is_empty() && matches!(t, ")" | "]" | "}" | ");" | "]," | "};")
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
}
