use crate::config::WhitespaceMode;
use crate::editor::{Buffer, Move, Pos};
use crate::highlight::{Highlighter, Span};
use crate::icons::Icon;
use crate::theme::{self, space, Theme};
use egui::{
    pos2, vec2, Color32, CornerRadius, CursorIcon, Event, FontId, Key, Margin, PointerButton, Rect,
    RichText, Sense, Stroke, Ui,
};

const PAD_TOP: f32 = 8.0;
/// Width of the gutter's breakpoint dot column.
const BP_COL: f32 = 14.0;

pub struct OpenFile {
    pub buffer: Buffer,
    /// Set for image tabs, which skip text rendering entirely.
    pub image: Option<crate::ui::image_view::ImageDoc>,
    /// Preview tabs are replaced by the next single-clicked file, until the
    /// person edits them or opens them deliberately.
    pub preview: bool,
    /// Pinned tabs sort to the left and survive Close Others and Close All.
    pub pinned: bool,
    spans: Vec<Vec<Span>>,
    spans_rev: u64,
    pub view: ViewState,
    pub disk_mtime: Option<std::time::SystemTime>,
}

/// Slot a new tab in: it takes over the preview slot when one is open, and
/// appends otherwise — the rule VS Code uses for both click kinds.
pub fn place_tab(open: &mut Vec<OpenFile>, active: &mut Option<usize>, tab: OpenFile) {
    if let Some(idx) = open.iter().position(|f| f.preview) {
        open[idx] = tab;
        *active = Some(idx);
        return;
    }
    open.push(tab);
    *active = Some(open.len() - 1);
}

/// Reorder the strip so pinned tabs sit left-most, keeping each group's
/// relative order; `active` follows the tab it pointed at.
pub fn sort_pins(open: &mut Vec<OpenFile>, active: &mut Option<usize>) {
    let n = open.len();
    let order: Vec<usize> = (0..n)
        .filter(|&i| open[i].pinned)
        .chain((0..n).filter(|&i| !open[i].pinned))
        .collect();
    if order.iter().enumerate().all(|(new, &old)| new == old) {
        return;
    }
    let mut old: Vec<Option<OpenFile>> = open.drain(..).map(Some).collect();
    for i in order.iter() {
        if let Some(tab) = old[*i].take() {
            open.push(tab);
        }
    }
    if let Some(a) = active.as_mut() {
        if let Some(pos) = order.iter().position(|&from| from == *a) {
            *a = pos;
        }
    }
}

/// Pin or unpin tab `idx`; pinning also promotes a preview tab and the tab
/// moves into the pinned group at the left edge of the strip.
pub fn set_pinned(open: &mut Vec<OpenFile>, active: &mut Option<usize>, idx: usize, pinned: bool) {
    if let Some(tab) = open.get_mut(idx) {
        tab.pinned = pinned;
        if pinned {
            tab.preview = false;
        }
    }
    sort_pins(open, active);
}

/// Close Others keeps the clicked tab plus every pinned tab.
pub fn close_others_keeps(open: &[OpenFile], keep: usize, idx: usize) -> bool {
    idx == keep || open.get(idx).is_some_and(|f| f.pinned)
}

/// Close All closes unpinned tabs; pinned ones stay until closed explicitly.
pub fn close_all_closes(tab: &OpenFile) -> bool {
    !tab.pinned
}

/// A preview tab becomes permanent once its buffer holds unsaved edits.
pub fn promote_dirty(open: &mut [OpenFile]) {
    for file in open {
        if file.preview && file.buffer.dirty {
            file.preview = false;
        }
    }
}

/// A closed tab kept for Ctrl+Shift+T: its file, caret and scroll offset.
#[derive(Clone, Debug, PartialEq)]
pub struct ClosedTab {
    pub path: std::path::PathBuf,
    pub line: usize,
    pub col: usize,
    pub scroll: f32,
}

impl ClosedTab {
    pub fn from_tab(tab: &OpenFile) -> Option<Self> {
        let path = tab.buffer.path.clone()?;
        Some(Self {
            path,
            line: tab.buffer.cursor.line,
            col: tab.buffer.cursor.col,
            scroll: tab.view.scroll_y,
        })
    }
}

/// Bounded stack of recently closed tabs; the newest close reopens first.
#[derive(Default, Clone, Debug)]
pub struct ClosedTabs {
    stack: Vec<ClosedTab>,
}

/// How many closed tabs are kept for Reopen Closed Tab.
pub const CLOSED_TAB_LIMIT: usize = 15;

impl ClosedTabs {
    pub fn push(&mut self, tab: ClosedTab) {
        self.stack.push(tab);
        if self.stack.len() > CLOSED_TAB_LIMIT {
            self.stack.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<ClosedTab> {
        self.stack.pop()
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Point stacked entries at the new path after a rename or move.
    pub fn remap(&mut self, from: &std::path::Path, to: &std::path::Path) {
        for tab in &mut self.stack {
            if let Some(updated) = crate::fs_ops::remap_path(&tab.path, from, to) {
                tab.path = updated;
            }
        }
    }
}

/// A small pushpin glyph for a pinned tab's title bar.
pub fn paint_pin(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let head = Rect::from_center_size(center + vec2(-1.0, -2.5), vec2(7.0, 4.5));
    painter.rect_filled(head, CornerRadius::same(1), color);
    painter.line_segment(
        [center + vec2(-3.5, 0.5), center + vec2(3.5, 0.5)],
        Stroke::new(1.6, color),
    );
    painter.line_segment(
        [center + vec2(0.0, 0.5), center + vec2(0.0, 4.5)],
        Stroke::new(1.4, color),
    );
}

/// Slot width of a tab title: the design width plus room for the pin glyph.
pub fn tab_slot_width(file: &OpenFile, name: &str) -> f32 {
    crate::design::tab_width(name) + if file.pinned { 13.0 } else { 0.0 }
}

/// Paint one tab's file icon, pin glyph and title inside `rect`. The close
/// control stays with the caller; preview titles are drawn italic.
pub fn paint_tab(ui: &mut Ui, rect: Rect, file: &OpenFile, active: bool, name: &str) {
    let t = theme::active();
    let icon = file
        .buffer
        .path
        .as_ref()
        .map(|p| crate::file_icons::for_path(p))
        .unwrap_or_else(|| crate::file_icons::FileIcon {
            icon: Icon::File,
            color: t.text_faint,
        });
    let icon_color = crate::file_icons::tab_icon_color(icon, active);
    crate::icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.min + vec2(space::M, 12.0), vec2(14.0, 14.0)),
        icon.icon,
        icon_color,
        1.1,
    );
    let pin_width = if file.pinned {
        paint_pin(
            ui.painter(),
            pos2(rect.right() - 30.0, rect.center().y),
            if active { t.accent } else { t.text_dim },
        );
        13.0
    } else {
        0.0
    };
    let label = crate::design::ellipsize(name, rect.width() - 56.0 - pin_width, 6.8);
    let font = if active {
        theme::ui_medium(12.5)
    } else {
        theme::ui_font(12.5)
    };
    let color = if active { t.text } else { t.text_dim };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &label,
        0.0,
        egui::TextFormat {
            font_id: font,
            color,
            italics: file.preview,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(
            rect.left() + space::M + 19.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
}

/// Slot width of the virtual Settings tab in the editor tab strip.
pub fn settings_tab_width() -> f32 {
    crate::design::tab_width("Settings")
}

/// Paint the virtual Settings tab's gear glyph and title inside `rect`.
pub fn paint_settings_tab(ui: &mut Ui, rect: Rect, active: bool) {
    let t = theme::active();
    let icon = crate::file_icons::FileIcon {
        icon: Icon::FileGear,
        color: if active { t.accent } else { t.text_dim },
    };
    let icon_color = crate::file_icons::tab_icon_color(icon, active);
    crate::icons::paint(
        ui.painter(),
        Rect::from_min_size(rect.min + vec2(space::M, 12.0), vec2(14.0, 14.0)),
        icon.icon,
        icon_color,
        1.1,
    );
    let label = crate::design::ellipsize("Settings", rect.width() - 56.0, 6.8);
    let font = if active {
        theme::ui_medium(12.5)
    } else {
        theme::ui_font(12.5)
    };
    let color = if active { t.text } else { t.text_dim };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &label,
        0.0,
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(
            rect.left() + space::M + 19.0,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
}

/// Collapsed regions, keyed by the line that opens them.
///
/// Ranges come from indentation, which every language understands, and are
/// recomputed whenever the buffer changes; the row map turns a line into its
/// painted row so hidden lines cost no vertical space.
#[derive(Default, Clone)]
pub struct FoldState {
    rev: u64,
    ranges: Vec<(usize, usize)>,
    folded: std::collections::HashSet<usize>,
    /// Painted row for each line; hidden lines share the row above them.
    rows: Vec<usize>,
    /// Line that opens each painted row.
    row_lines: Vec<usize>,
    hidden_flags: Vec<bool>,
    /// Bumped on every change, so cached layouts can notice folds moving.
    pub stamp: u64,
    /// Set when someone folds or unfolds, so the app can save the layout.
    dirty: bool,
}

use crate::ui::folding::{self, indent_of};

/// Rainbow colours for nested brackets, cycled by nesting depth and taken
/// from the active theme so light and dark both stay readable.
fn bracket_color(theme: &Theme, depth: u16) -> Color32 {
    let hues = [theme.syn_num, theme.syn_kw, theme.blue, theme.green];
    hues[depth as usize % hues.len()]
}

/// Bracket positions on one line with the depth each sits at, plus the depth
/// the line leaves behind. Strings and `//` comments are skipped so a bracket
/// inside a literal does not colour its neighbours.
fn scan_brackets(chars: &[char], from: u16) -> (Vec<(usize, u16)>, u16) {
    let mut marks = Vec::new();
    let mut depth = from;
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => quote = Some('"'),
            '\'' => {
                // Only a char literal when it closes right away, so lifetimes
                // like `'a` are left alone.
                let closes = (i + 2 < chars.len() && chars[i + 2] == '\'')
                    || (i + 3 < chars.len() && chars[i + 3] == '\'');
                if closes {
                    i += 4;
                    continue;
                }
            }
            '/' if chars.get(i + 1) == Some(&'/') => break,
            '(' | '[' | '{' => {
                marks.push((i, depth.min(2)));
                depth = depth.saturating_add(1).min(300);
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                marks.push((i, depth.min(2)));
            }
            _ => {}
        }
        i += 1;
    }
    (marks, depth)
}

/// Nesting depth at the first character of every line.
fn line_depths(buffer: &Buffer) -> Vec<u16> {
    let mut out = Vec::with_capacity(buffer.line_count());
    let mut depth = 0u16;
    for line in 0..buffer.line_count() {
        out.push(depth);
        let text = buffer.line(line);
        let trimmed = text.trim_start();
        let hash_comment = trimmed.starts_with('#') && !trimmed.starts_with("#[");
        if hash_comment {
            continue;
        }
        let chars: Vec<char> = text.chars().collect();
        depth = scan_brackets(&chars, depth).1;
    }
    out
}

impl FoldState {
    pub fn ensure(&mut self, buffer: &Buffer) {
        if self.rev == buffer.rev {
            return;
        }
        self.rev = buffer.rev;
        self.ranges = folding::fold_ranges(buffer);
        let ranges = self.ranges.clone();
        self.folded
            .retain(|start| ranges.iter().any(|(s, _)| s == start));
        self.rebuild_rows(buffer.line_count());
    }

    fn rebuild_rows(&mut self, line_count: usize) {
        self.stamp = self.stamp.wrapping_add(1);
        self.rows.clear();
        self.row_lines.clear();
        self.hidden_flags.clear();
        self.rows.reserve(line_count);
        self.hidden_flags.reserve(line_count);
        let mut row = 0usize;
        let mut hidden_until = 0usize;
        for line in 0..line_count {
            let hidden = line > 0 && line <= hidden_until;
            self.hidden_flags.push(hidden);
            if hidden {
                self.rows.push(row.saturating_sub(1));
                continue;
            }
            if self.folded.contains(&line) {
                if let Some((_, end)) = self.ranges.iter().find(|(s, _)| *s == line) {
                    hidden_until = *end;
                }
            }
            self.rows.push(row);
            self.row_lines.push(line);
            row += 1;
        }
    }

    pub fn total_rows(&self) -> usize {
        self.row_lines.len().max(1)
    }

    pub fn row_of(&self, line: usize) -> usize {
        self.rows.get(line).copied().unwrap_or(0)
    }

    pub fn line_at_row(&self, row: usize) -> usize {
        self.row_lines
            .get(row)
            .copied()
            .unwrap_or_else(|| self.row_lines.last().copied().unwrap_or(0))
    }

    pub fn hidden(&self, line: usize) -> bool {
        self.hidden_flags.get(line).copied().unwrap_or(false)
    }

    /// Range opened on this line, if the line can be folded.
    pub fn fold_at(&self, line: usize) -> Option<(usize, usize)> {
        self.ranges.iter().copied().find(|(s, _)| *s == line)
    }

    pub fn is_folded(&self, line: usize) -> bool {
        self.folded.contains(&line)
    }

    /// Lines hidden under the folded opener at `line` (zero when not folded).
    pub fn hidden_count(&self, line: usize) -> usize {
        if !self.folded.contains(&line) {
            return 0;
        }
        self.fold_at(line).map(|(s, e)| e - s).unwrap_or(0)
    }

    /// Innermost folded opener whose region hides `line`.
    pub fn hiding_fold(&self, line: usize) -> Option<usize> {
        if !self.hidden(line) {
            return None;
        }
        self.folded
            .iter()
            .copied()
            .filter(|s| self.fold_at(*s).is_some_and(|(a, b)| a < line && line <= b))
            .max()
    }

    pub fn folded_lines(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self.folded.iter().copied().collect();
        out.sort_unstable();
        out
    }

    /// Apply folded openers saved from an earlier session.
    pub fn restore(&mut self, lines: &[usize]) {
        let ranges = &self.ranges;
        self.folded = lines
            .iter()
            .copied()
            .filter(|line| ranges.iter().any(|(s, _)| s == line))
            .collect();
        let count = self.rows.len();
        self.rebuild_rows(count);
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Openers of the blocks enclosing `line`, outermost first.
    pub fn ancestors(&self, line: usize) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .ranges
            .iter()
            .filter(|(s, e)| *s < line && line <= *e)
            .map(|(s, _)| *s)
            .collect();
        out.sort_unstable();
        out
    }

    pub fn toggle(&mut self, line: usize) {
        if self.folded.contains(&line) {
            self.folded.remove(&line);
        } else if self.fold_at(line).is_some() {
            self.folded.insert(line);
        }
        let count = self.rows.len();
        self.rebuild_rows(count);
        self.dirty = true;
    }

    /// Fold the block the caret sits in, or the one starting on this line.
    pub fn fold_here(&mut self, line: usize) {
        let target = self
            .ranges
            .iter()
            .copied()
            .filter(|(s, e)| *s <= line && line <= *e && *e > *s)
            .max_by_key(|(s, _)| *s)
            .map(|(s, _)| s)
            .or_else(|| self.fold_at(line).map(|(s, _)| s));
        if let Some(start) = target {
            self.folded.insert(start);
            let count = self.rows.len();
            self.rebuild_rows(count);
            self.dirty = true;
        }
    }

    /// Unfold the innermost block hiding this line, if any.
    pub fn unfold_here(&mut self, line: usize) {
        let hit = self
            .folded
            .iter()
            .copied()
            .filter(|start| {
                self.ranges
                    .iter()
                    .any(|(s, e)| s == start && *s <= line && line <= *e)
            })
            .max();
        if let Some(start) = hit {
            self.folded.remove(&start);
            let count = self.rows.len();
            self.rebuild_rows(count);
            self.dirty = true;
        }
    }

    /// Collapse every block shallower than `depth`, the VS Code fold levels.
    pub fn fold_level(&mut self, depth: usize) {
        let openers: Vec<(usize, usize)> = self
            .ranges
            .iter()
            .copied()
            .map(|(start, _)| (start, self.ancestors(start).len()))
            .collect();
        self.folded = openers
            .into_iter()
            .filter(|(_, nesting)| *nesting < depth)
            .map(|(start, _)| start)
            .collect();
        let count = self.rows.len();
        self.rebuild_rows(count);
        self.dirty = true;
    }

    pub fn fold_all(&mut self) {
        self.folded = self.ranges.iter().map(|(s, _)| *s).collect();
        let count = self.rows.len();
        self.rebuild_rows(count);
        self.dirty = true;
    }

    pub fn unfold_all(&mut self) {
        self.folded.clear();
        let count = self.rows.len();
        self.rebuild_rows(count);
        self.dirty = true;
    }
}

pub struct ViewState {
    pub scroll_y: f32,
    pub scroll_x: f32,
    /// Set when code wants the caret scrolled into view without focus.
    pub reveal: bool,
    /// Set when a jump should centre the target instead of nudging it in.
    pub center: bool,
    pub find_open: bool,
    pub find_query: String,
    pub find_case: bool,
    pub find_whole_word: bool,
    pub find_regex: bool,
    pub find_error: Option<String>,
    pub find_index: usize,
    /// Restrict find/replace to the selection captured when the find bar's
    /// "in selection" toggle was switched on.
    pub find_in_selection: bool,
    find_scope: Option<(Pos, Pos)>,
    find_scope_cache: Option<(Pos, Pos)>,
    find_matches: Vec<(Pos, Pos)>,
    find_rev: u64,
    find_query_cache: String,
    find_case_cache: bool,
    find_whole_cache: bool,
    find_regex_cache: bool,
    /// Corner the current Alt+drag column selection started from.
    box_anchor: Option<Pos>,
    last_click: Option<(f64, Pos)>,
    last_input: f64,
    pub seen_cursor: Option<Pos>,
    pub find_focus: bool,
    pub replace_open: bool,
    pub replace_text: String,
    pub replace_focus: bool,
    /// True while one of the find widget's fields holds (or is about to take)
    /// the keyboard, so the editor does not pull focus back mid-typing.
    find_typing: bool,
    /// Select the whole query in the Find field on the next focused frame.
    find_select_all: bool,
    /// Pick the current match in the editor as soon as matches are computed.
    find_pending_select: bool,
    max_col_cache: (u64, usize),
    pub wrap_layout: Option<WrapLayout>,
    /// Collapsed regions for this file.
    pub folds: FoldState,
    /// Merge-conflict blocks cached against the buffer revision, and which
    /// one the conflict strip is currently pointing at.
    conflict_rev: u64,
    conflicts: Vec<crate::git::ConflictBlock>,
    pub conflict_index: usize,
    /// Bracket nesting depth at the start of each line, cached per revision.
    depth_rev: u64,
    line_depth: Vec<u16>,
    /// Where the caret is heading while it moves vertically: a column in cells
    /// without wrap, an offset in points with it. Kept while Up/Down walk
    /// through short or wrapped rows, dropped by any horizontal move or edit.
    caret_goal: Option<f32>,
    /// Which stacked row a caret sits on when it lands exactly on a soft wrap
    /// break: the caret is drawn at the start of the lower row rather than the
    /// end of the upper one, so the next Up/Down keeps moving.
    wrap_affinity: bool,
    /// Set when this file becomes the active tab, so the editor takes the
    /// keyboard the way VS Code does and the arrows work without a click.
    pub want_focus: bool,
    /// Whether this editor held the keyboard on the last frame it drew.
    pub keyboard: bool,
    /// Live snippet being filled in with Tab stops, while the caret is inside it.
    pub snippet: Option<crate::snippets::Session>,
    /// Inline picker for a typed prefix that matches more than one snippet.
    pub snippet_picker: Option<crate::snippets::Picker>,
    /// Downscaled line map for the right-side minimap, per buffer revision.
    pub minimap: crate::ui::minimap::MinimapCache,
    /// Pointer offset inside the minimap slider while it is being dragged.
    minimap_grab: Option<f32>,
    /// Where the pointer last settled on the minimap and when (hover delay).
    minimap_hover: Option<(egui::Pos2, f64)>,
    /// Working-tree diff lines shown as green/amber inline change markers.
    pub inline_marks: Vec<crate::git::LineMark>,
    /// Insert matching brackets and quotes as the person types.
    pub auto_close: bool,
    /// Set once the person picks a language by hand: content sniffing stops
    /// overriding it until the tab is saved under a real extension.
    pub lang_manual: bool,
    /// Buffer revision and input-clock time of the last edit, so content
    /// detection only runs once typing pauses.
    lang_rev: u64,
    lang_edited_at: f64,
    /// Revision whose content was already sniffed.
    lang_checked: u64,
}

/// How long typing has to pause before an unsaved buffer's language follows
/// its content, so half-typed tags do not flip the highlighter every keystroke.
const LANG_SNIFF_PAUSE: f64 = 0.35;

impl ViewState {
    /// Forget what was sniffed or picked by hand, so the language follows the
    /// file's extension again (after Save As).
    pub fn lang_reset(&mut self) {
        self.lang_manual = false;
        self.lang_rev = u64::MAX;
        self.lang_checked = u64::MAX;
        self.lang_edited_at = 0.0;
    }
}

/// What one frame of content detection did to a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sniff {
    /// Nothing to do: the language comes from the extension or was picked by hand.
    Idle,
    /// The text changed and the buffer is waiting for the typing pause to pass.
    Waiting,
    /// The buffer's language followed its content.
    Changed,
}

/// Sniff the language of a buffer that has no extension to trust (a new
/// unsaved tab, or a file whose type is unknown) once the person pauses
/// typing. A language picked by hand is never overridden.
pub fn sniff_language(tab: &mut OpenFile, now: f64) -> Sniff {
    let sniffable = match tab.buffer.path.as_deref() {
        None => true,
        Some(path) => crate::lang::detect(path) == crate::lang::Lang::Plain,
    };
    if !sniffable || tab.view.lang_manual {
        return Sniff::Idle;
    }
    let rev = tab.buffer.rev;
    if tab.view.lang_rev != rev {
        tab.view.lang_rev = rev;
        tab.view.lang_edited_at = now;
        return Sniff::Waiting;
    }
    if tab.view.lang_checked == rev {
        return Sniff::Idle;
    }
    if now - tab.view.lang_edited_at < LANG_SNIFF_PAUSE {
        return Sniff::Waiting;
    }
    tab.view.lang_checked = rev;
    let sample: Vec<&str> = tab
        .buffer
        .lines
        .iter()
        .take(crate::lang::SNIFF_LINES)
        .map(|l| l.as_str())
        .collect();
    let detected = crate::lang::detect_language_from_content(&sample.join("\n"));
    if detected == tab.buffer.lang {
        return Sniff::Idle;
    }
    tab.buffer.lang = detected;
    Sniff::Changed
}

/// Change Language Mode: the person's pick sticks, and content sniffing leaves
/// the buffer alone from then on.
pub fn set_language(tab: &mut OpenFile, lang: crate::lang::Lang) {
    tab.buffer.lang = lang;
    tab.view.lang_manual = true;
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            scroll_x: 0.0,
            reveal: false,
            center: false,
            find_open: false,
            find_query: String::new(),
            find_case: false,
            find_whole_word: false,
            find_regex: false,
            find_error: None,
            find_index: 0,
            find_in_selection: false,
            find_scope: None,
            find_scope_cache: None,
            find_matches: Vec::new(),
            find_rev: 0,
            find_query_cache: String::new(),
            find_case_cache: false,
            find_whole_cache: false,
            find_regex_cache: false,
            box_anchor: None,
            last_click: None,
            last_input: -10.0,
            seen_cursor: None,
            find_focus: false,
            replace_open: false,
            replace_text: String::new(),
            replace_focus: false,
            find_typing: false,
            find_select_all: false,
            find_pending_select: false,
            max_col_cache: (u64::MAX, 0),
            wrap_layout: None,
            folds: FoldState::default(),
            conflict_rev: u64::MAX,
            conflicts: Vec::new(),
            conflict_index: 0,
            depth_rev: u64::MAX,
            line_depth: Vec::new(),
            caret_goal: None,
            wrap_affinity: false,
            want_focus: false,
            keyboard: false,
            snippet: None,
            snippet_picker: None,
            minimap: crate::ui::minimap::MinimapCache::default(),
            minimap_grab: None,
            minimap_hover: None,
            inline_marks: Vec::new(),
            auto_close: true,
            lang_manual: false,
            lang_rev: u64::MAX,
            lang_edited_at: 0.0,
            lang_checked: u64::MAX,
        }
    }
}

impl ViewState {
    /// Open the in-file find widget (Ctrl+F) or find-and-replace (Ctrl+H).
    /// The query is seeded from the selection or the word under the caret, and
    /// the Find field takes focus — or the Replace field for Ctrl+H — on the
    /// next frame, with its text selected so typing replaces it.
    pub fn open_find(&mut self, buffer: &Buffer, replace: bool) {
        let was_open = self.find_open;
        self.find_open = true;
        self.replace_open = replace;
        if !was_open || self.find_query.is_empty() {
            self.find_query = find_seed(buffer).unwrap_or_default();
            self.find_index = 0;
            self.find_pending_select = true;
        }
        self.find_select_all = true;
        self.find_focus = !replace;
        self.replace_focus = replace;
        self.find_typing = true;
    }

    /// Close the widget and hand the keyboard back to the editor.
    pub fn close_find(&mut self) {
        self.find_open = false;
        self.replace_open = false;
        self.find_focus = false;
        self.replace_focus = false;
        self.find_typing = false;
        self.find_select_all = false;
        self.find_pending_select = false;
        self.find_in_selection = false;
        self.find_scope = None;
        self.want_focus = true;
    }

    /// Insert a snippet at the caret (or over the selection), indented to its
    /// line, and start filling in its first placeholder. Used by the Insert
    /// Snippet palette; Tab expansion goes through the same path.
    pub fn insert_snippet(&mut self, buffer: &mut Buffer, snippet: &crate::snippets::Snippet) {
        let (start, end) = buffer.selection().unwrap_or((buffer.cursor, buffer.cursor));
        expand_snippet(buffer, self, snippet, start, end);
        self.want_focus = true;
    }

    /// Forget the column a vertical move was aiming at, and the row side the
    /// caret was drawn on at a wrap break.
    fn drop_goal(&mut self) {
        self.caret_goal = None;
        self.wrap_affinity = false;
    }

    /// Refresh the cached bracket depths when the buffer changed.
    fn ensure_depths(&mut self, buffer: &Buffer) {
        if self.depth_rev == buffer.rev && self.line_depth.len() == buffer.line_count() {
            return;
        }
        self.depth_rev = buffer.rev;
        self.line_depth = line_depths(buffer);
    }

    /// Indent width to draw guides at: the person's setting, else the file's.
    fn indent_step(&self, style: &EditorStyle, buffer: &Buffer) -> usize {
        style.indent.unwrap_or(buffer.tab_width).clamp(1, 12)
    }

    fn depth_at(&self, line: usize) -> u16 {
        self.line_depth.get(line).copied().unwrap_or(0)
    }

    /// Re-scan the buffer for conflict markers only when it changed.
    pub fn ensure_conflicts(&mut self, buffer: &Buffer) {
        if self.conflict_rev == buffer.rev {
            return;
        }
        self.conflict_rev = buffer.rev;
        self.conflicts = if buffer.lines.iter().any(|l| l.starts_with("<<<<<<<")) {
            crate::git::detect_conflicts(&buffer.lines)
        } else {
            Vec::new()
        };
        if self.conflicts.is_empty() {
            self.conflict_index = 0;
        } else if self.conflict_index >= self.conflicts.len() {
            self.conflict_index = self.conflicts.len() - 1;
        }
    }

    pub fn conflict_count(&mut self, buffer: &Buffer) -> usize {
        self.ensure_conflicts(buffer);
        self.conflicts.len()
    }
}

/// Banner above the editor for merge-conflict blocks: block navigation plus
/// Accept Current / Accept Incoming / Accept Both, applied to the buffer as
/// one undoable edit.
pub fn conflict_strip(ui: &mut Ui, file: &mut OpenFile, theme: &Theme) {
    file.view.ensure_conflicts(&file.buffer);
    let total = file.view.conflicts.len();
    if total == 0 {
        return;
    }
    let index = file.view.conflict_index.min(total - 1);
    let block = file.view.conflicts[index].clone();
    let mut action: Option<crate::git::ConflictChoice> = None;
    let mut nav: i32 = 0;

    egui::Frame::new()
        .fill(theme.surface_hi)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(format!("Merge conflict {}/{}", index + 1, total))
                        .size(11.5)
                        .color(theme.yellow),
                );
                if crate::ui::icon_button(ui, Icon::ChevronLeft, 22.0, "Previous conflict", theme)
                    .clicked()
                {
                    nav = -1;
                }
                if crate::ui::icon_button(ui, Icon::ChevronRight, 22.0, "Next conflict", theme)
                    .clicked()
                {
                    nav = 1;
                }
                let ours_label = if block.ours_label.is_empty() {
                    "HEAD"
                } else {
                    block.ours_label.as_str()
                };
                let theirs_label = if block.theirs_label.is_empty() {
                    "incoming"
                } else {
                    block.theirs_label.as_str()
                };
                if crate::ui::secondary_button(ui, "Accept Current", theme)
                    .on_hover_text(format!("Keep {ours_label}"))
                    .clicked()
                {
                    action = Some(crate::git::ConflictChoice::Current);
                }
                if crate::ui::secondary_button(ui, "Accept Incoming", theme)
                    .on_hover_text(format!("Keep {theirs_label}"))
                    .clicked()
                {
                    action = Some(crate::git::ConflictChoice::Incoming);
                }
                if crate::ui::secondary_button(ui, "Accept Both", theme)
                    .on_hover_text("Keep current then incoming")
                    .clicked()
                {
                    action = Some(crate::git::ConflictChoice::Both);
                }
            });
        });
    crate::ui::hline(ui, theme);

    if nav != 0 {
        let next = if nav < 0 {
            if index == 0 {
                total - 1
            } else {
                index - 1
            }
        } else {
            (index + 1) % total
        };
        file.view.conflict_index = next;
        let line = file.view.conflicts[next].start;
        file.buffer.set_cursor(Pos::new(line, 0), false);
        file.view.reveal = true;
    }
    if let Some(choice) = action {
        if crate::git::resolve_conflict(&mut file.buffer, &block, choice) {
            file.view.conflict_rev = 0;
            file.view.ensure_conflicts(&file.buffer);
        }
    }
}

/// Concise blame annotation for the status bar.
pub fn blame_label(ui: &mut Ui, blame: &crate::git::BlameLine, theme: &Theme) {
    ui.add(
        egui::Label::new(
            RichText::new(blame.summary())
                .size(11.0)
                .color(theme.text_faint),
        )
        .truncate(),
    )
    .on_hover_text(blame.tooltip());
}

impl OpenFile {
    /// A tab that shows an image instead of text.
    pub fn from_image(path: std::path::PathBuf) -> Self {
        let mut file = Self::new(Buffer::from_text(Some(path.clone()), ""));
        file.image = Some(crate::ui::image_view::ImageDoc::load(path));
        file
    }

    pub fn new(buffer: Buffer) -> Self {
        let disk_mtime = buffer
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        Self {
            buffer,
            image: None,
            preview: false,
            pinned: false,
            spans: Vec::new(),
            spans_rev: 0,
            view: ViewState::default(),
            disk_mtime,
        }
    }

    /// Files past this size paint as plain text: highlighting them costs more
    /// than the colours are worth while someone scrolls a log.
    const MAX_HIGHLIGHT_BYTES: usize = 1_500_000;

    pub fn ensure_spans(&mut self) {
        if self.spans_rev == self.buffer.rev && self.spans.len() == self.buffer.lines.len() {
            return;
        }
        let bytes: usize = self.buffer.lines.iter().map(|l| l.len() + 1).sum();
        if bytes > Self::MAX_HIGHLIGHT_BYTES {
            self.spans = vec![Vec::new(); self.buffer.lines.len()];
        } else {
            let highlighter = Highlighter::new(self.buffer.lang);
            self.spans = highlighter.highlight(&self.buffer.lines);
        }
        self.spans_rev = self.buffer.rev;
    }
}

pub struct EditorStyle {
    pub font_size: f32,
    pub line_numbers: bool,
    pub show_indents: bool,
    /// Soft wrap long lines to the viewport (`Alt+Z`).
    pub wrap: bool,
    /// Colour brackets by nesting depth.
    pub rainbow: bool,
    /// Pinned header rows; zero turns sticky scroll off.
    pub sticky: usize,
    /// When to mark spaces and tabs with dots and arrows.
    pub whitespace: WhitespaceMode,
    /// Column where the vertical ruler is drawn; zero turns it off.
    pub ruler: usize,
    /// Draw the right-side minimap for files under its size limit.
    pub minimap: bool,
    /// Indent width the person picked; `None` detects it from the file.
    pub indent: Option<usize>,
    /// Compiler problems for this file: `(line, col, is_error)`, 1-based.
    pub problems: Vec<(usize, usize, bool)>,
    /// Debug breakpoints in this file: `(0-based line, enabled)`.
    pub breakpoints: Vec<(u32, bool)>,
    /// 0-based line where the debugger is stopped, when it is in this file.
    pub execution_line: Option<usize>,
}

/// Soft-wrap geometry for the whole buffer: where each line starts and how
/// tall it is once wrapped, cached against the buffer revision and width.
pub struct WrapLayout {
    folds: u64,
    rev: u64,
    width: f32,
    size: f32,
    tops: Vec<f32>,
    heights: Vec<f32>,
    total: f32,
}

impl WrapLayout {
    /// Rows the wrapped buffer occupies, for tests and metrics.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }
}

impl WrapLayout {
    fn line_at(&self, y: f32) -> usize {
        if self.tops.is_empty() {
            return 0;
        }
        match self
            .tops
            .binary_search_by(|t| t.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }
}

/// Tab stops the editor draws and wraps with.
const TAB_STOPS: usize = 4;

/// Points a line's continuation rows are indented when it wraps: VS Code's
/// default `wrappingIndent: "same"` repeats the line's own leading
/// whitespace, capped so a deeply indented line still has room to wrap.
fn wrap_indent(chars: &[char], char_w: f32, wrap_w: f32) -> f32 {
    let mut col = 0usize;
    for ch in chars {
        match ch {
            ' ' => col += 1,
            '\t' => col = (col / TAB_STOPS + 1) * TAB_STOPS,
            _ => break,
        }
    }
    if col == 0 || wrap_w <= 0.0 {
        return 0.0;
    }
    (col as f32 * char_w).min(wrap_w * 0.4)
}

/// Lay out a wrapped job with its continuation rows at `indent`.
fn finish_job(
    ctx: &egui::Context,
    mut job: egui::text::LayoutJob,
    indent: f32,
) -> std::sync::Arc<egui::Galley> {
    if indent > 0.0 {
        if let Some(first) = job.sections.first_mut() {
            first.wrap_indent = indent;
        }
    }
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// Lay out every line at `width` and remember where each one starts.
#[allow(clippy::too_many_arguments)]
fn build_wrap(
    ctx: &egui::Context,
    buffer: &Buffer,
    font: &FontId,
    width: f32,
    size: f32,
    row_h: f32,
    folds: &FoldState,
    char_w: f32,
) -> WrapLayout {
    let mut tops = Vec::with_capacity(buffer.line_count());
    let mut heights = Vec::with_capacity(buffer.line_count());
    let mut y = 0.0f32;
    for line in 0..buffer.line_count() {
        if folds.hidden(line) {
            tops.push(y);
            heights.push(0.0);
            continue;
        }
        let chars = buffer.line_chars(line);
        let text = expand_tabs(&chars, 4);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: egui::Color32::WHITE,
                line_height: Some(row_h),
                ..Default::default()
            },
        );
        let galley = finish_job(ctx, job, wrap_indent(&chars, char_w, width));
        let h = galley.size().y.max(row_h);
        tops.push(y);
        heights.push(h);
        y += h;
    }
    WrapLayout {
        rev: buffer.rev,
        folds: folds.stamp,
        width,
        size,
        tops,
        heights,
        total: y,
    }
}

/// Galley for one line, wrapped to `width` with syntax colours applied.
#[allow(clippy::too_many_arguments)]
fn line_galley(
    ctx: &egui::Context,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    line: usize,
    theme: &Theme,
    font: &FontId,
    row_h: f32,
    width: f32,
    char_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let expanded = expand_tabs(&chars, 4);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    job.first_row_min_height = row_h;
    let mut cursor = 0usize;
    let push = |job: &mut egui::text::LayoutJob, text: &str, color: egui::Color32| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                line_height: Some(row_h),
                ..Default::default()
            },
        );
    };
    for span in spans.get(line).map(|s| s.as_slice()).unwrap_or(&[]) {
        if span.start >= chars.len() || span.end <= span.start {
            continue;
        }
        let start = span.start.max(cursor).min(chars.len());
        let end = span.end.min(chars.len());
        if end <= start {
            continue;
        }
        let s = map[start];
        let e = if end >= chars.len() {
            expanded.len()
        } else {
            map[end]
        };
        if s > cursor {
            let plain: String = expanded.chars().skip(cursor).take(s - cursor).collect();
            push(&mut job, &plain, theme.text);
        }
        let text: String = expanded.chars().skip(s).take(e.saturating_sub(s)).collect();
        push(&mut job, &text, theme::syntax_color(theme, span.tok));
        cursor = e;
    }
    if cursor < expanded.len() {
        let rest: String = expanded.chars().skip(cursor).collect();
        push(&mut job, &rest, theme.text);
    }
    finish_job(ctx, job, wrap_indent(&chars, char_w, width))
}

/// Rectangles covering `from..to` (buffer columns) inside a wrapped galley.
fn range_rows(
    galley: &egui::Galley,
    chars: &[char],
    from: usize,
    to: usize,
) -> Vec<(f32, f32, f32, f32)> {
    let map = char_map(chars, 4);
    let from_c = map[from.min(chars.len())];
    let to_c = map[to.min(chars.len())];
    let mut out = Vec::new();
    let mut index = 0usize;
    for row in &galley.rows {
        let start = index;
        let end = index + row.glyphs.len();
        index = end;
        let a = from_c.max(start);
        let b = to_c.min(end);
        if b > a {
            // Glyph positions are row-relative; a wrapped row starts at its
            // own x (the continuation indent) and covers its own band of y.
            let first = &row.glyphs[a - start];
            let last = &row.glyphs[b - start - 1];
            let x0 = row.pos.x + first.pos.x;
            let x1 = row.pos.x + last.pos.x + last.advance_width;
            out.push((x0, x1.max(x0 + 1.0), row.min_y(), row.max_y()));
        }
    }
    out
}

pub struct EditorOutput {
    pub save: bool,
    pub zoom: f32,
    /// Something the editor menu asked for that only the app can carry out.
    pub command: Option<EditorCommand>,
    /// An agent action picked from the selection menu.
    pub selection_action: Option<crate::ui::agent_panel::SelectionAction>,
    /// 0-based line of the test whose gutter play marker was clicked.
    pub run_test: Option<usize>,
    /// 0-based line whose gutter breakpoint dot was clicked (or its number).
    pub toggle_breakpoint: Option<usize>,
    /// Screen rect of the start of the current selection (or caret line start),
    /// used to anchor the inline AI edit popup above it.
    pub selection_anchor: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditorCommand {
    Palette,
    Goto,
    SplitEditor,
    CloseTab,
    Revert,
    CopyPath,
    ToggleTerminal,
    /// Ctrl+click on a name: jump to where it is defined.
    GotoDefinition,
    /// Open the Insert Snippet palette for this file's language.
    InsertSnippet,
    /// Revert the whole working-tree hunk touching this 0-based line.
    RevertChange(usize),
    /// Open the inline "Edit with AI…" instruction box for the selection.
    EditWithAi,
    /// Format Document from the editor menu.
    FormatDocument,
    /// Format Selection from the editor menu.
    FormatSelection,
}

/// Which line the context-menu pointer is over, or `None` when the menu was
/// opened outside the text rows.
fn hovered_gutter_line(
    ui: &Ui,
    rect: &Rect,
    text_rect: &Rect,
    view: &ViewState,
    wrap: &Option<WrapLayout>,
    line_h: f32,
) -> Option<usize> {
    let p = ui.ctx().pointer_latest_pos()?;
    if p.x > rect.right() - 16.0 || p.y < text_rect.top() || p.y > text_rect.bottom() {
        return None;
    }
    Some(match wrap.as_ref() {
        Some(w) => w.line_at(p.y - text_rect.top() + view.scroll_y),
        None => {
            let row = ((p.y - text_rect.top() + view.scroll_y) / line_h)
                .floor()
                .max(0.0) as usize;
            view.folds.line_at_row(row)
        }
    })
}

/// Screen rect of the selection's first line, where the inline AI edit popup
/// anchors. Falls back to the caret line when nothing is selected.
fn selection_anchor_rect(
    buffer: &Buffer,
    text_rect: Rect,
    view: &ViewState,
    wrap: Option<&WrapLayout>,
    char_w: f32,
    row_h: f32,
) -> Option<Rect> {
    let lines = buffer.line_count();
    if lines == 0 {
        return None;
    }
    let (start, end) = match buffer.selection() {
        Some(sel) => sel,
        None => (buffer.cursor, buffer.cursor),
    };
    let line = start.line.min(lines - 1);
    let (top, x) = match wrap {
        Some(w) => (
            text_rect.top() + w.tops.get(line).copied().unwrap_or(0.0) - view.scroll_y,
            text_rect.left(),
        ),
        None => {
            let chars = buffer.line_chars(line);
            let map = char_map(&chars, 4);
            let col = if start.line == end.line { start.col } else { 0 };
            (
                text_rect.top() + view.folds.row_of(line) as f32 * row_h - view.scroll_y,
                text_rect.left() + map[col.min(chars.len())] as f32 * char_w - view.scroll_x,
            )
        }
    };
    Some(Rect::from_min_size(pos2(x, top), vec2(1.0, row_h)))
}

/// Faint row tint and gutter bar colour for an inline change marker.
fn inline_colors(kind: crate::git::MarkKind, theme: &Theme) -> (Color32, Color32) {
    match kind {
        crate::git::MarkKind::Added => (
            Color32::from_rgba_unmultiplied(0x30, 0xd1, 0x58, 22),
            theme.green,
        ),
        crate::git::MarkKind::Modified => (
            Color32::from_rgba_unmultiplied(0xe8, 0xa8, 0x3a, 22),
            theme.yellow,
        ),
    }
}

pub fn show(ui: &mut Ui, file: &mut OpenFile, theme: &Theme, style: &EditorStyle) -> EditorOutput {
    file.ensure_spans();
    file.view.folds.ensure(&file.buffer);
    if style.minimap {
        file.view.minimap.ensure(&file.buffer, &file.spans);
    }
    let mut out = EditorOutput {
        save: false,
        zoom: 0.0,
        command: None,
        selection_action: None,
        run_test: None,
        toggle_breakpoint: None,
        selection_anchor: None,
    };
    let font = theme::mono_font(style.font_size);
    let (row_h, char_w) = ui
        .ctx()
        .fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    let row_h = row_h.max(10.0);
    let char_w = char_w.max(4.0);
    let digits = file.buffer.line_count().max(1).to_string().len().max(2);
    // Test functions get their own gutter column: a play marker (or the run's
    // pass/fail mark) right after the fold chevrons.
    let test_fns = {
        let lines: Vec<&str> = (0..file.buffer.line_count())
            .map(|i| file.buffer.line(i))
            .collect();
        crate::test_runner::test_functions(&lines)
    };
    let test_col = if test_fns.is_empty() { 0.0 } else { 16.0 };
    // Breakpoint dots get their own column between the fold chevrons and the
    // test markers so a red dot never collides with either.
    let gutter_w = if style.line_numbers {
        digits as f32 * char_w + 24.0 + BP_COL + test_col
    } else {
        16.0 + BP_COL + test_col
    };

    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    // A stable id per file: the auto id shifts whenever the widgets above the
    // editor change (a tab opening, a breadcrumb appearing), which dropped
    // keyboard focus and left the arrow keys doing nothing.
    let id = ui.make_persistent_id(("editor-keys", file.buffer.path.clone()));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::Text);
    ui.painter().rect_filled(rect, 0.0, theme.bg);

    let show_minimap =
        style.minimap && file.view.minimap.within_limit() && rect.width() > 320.0;
    let minimap_w = if show_minimap {
        crate::ui::minimap::WIDTH + 4.0
    } else {
        0.0
    };
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + gutter_w, rect.top() + PAD_TOP),
        pos2(rect.right() - 16.0 - minimap_w, rect.bottom() - 6.0),
    );
    let minimap_rect = Rect::from_min_max(
        pos2(rect.right() - 16.0 - minimap_w + 4.0, rect.top() + 2.0),
        pos2(rect.right() - 16.0, rect.bottom() - 2.0),
    );
    let view_h = text_rect.height().max(1.0);
    let view_w = text_rect.width().max(1.0);
    let wrap_w = (view_w - 18.0).max(120.0);
    let mut wrap = file.view.wrap_layout.take();
    if style.wrap {
        let stale = match &wrap {
            Some(w) => {
                w.rev != file.buffer.rev
                    || w.folds != file.view.folds.stamp
                    || w.tops.len() != file.buffer.line_count()
                    || (w.width - wrap_w).abs() > 0.5
                    || w.size != style.font_size
            }
            None => true,
        };
        if stale {
            wrap = Some(build_wrap(
                ui.ctx(),
                &file.buffer,
                &font,
                wrap_w,
                style.font_size,
                row_h,
                &file.view.folds,
                char_w,
            ));
        }
    } else {
        wrap = None;
    }

    let now = ui.input(|i| i.time);
    // The editor holds the keyboard when it was clicked or a tab made it
    // active, and also whenever nothing else claims a keyboard: no widget
    // focused means no text field is being edited, so the arrows belong here.
    let mut focused = ui.memory(|m| m.has_focus(id) || m.focused().is_none());
    if resp.clicked() || resp.drag_started() || file.view.want_focus {
        ui.memory_mut(|m| m.request_focus(id));
        file.view.want_focus = false;
        focused = true;
    }
    if focused {
        // Without this, egui reads a bare arrow or Tab as focus navigation and
        // hands the keyboard to the next widget: the caret stops being drawn
        // and the arrows stop reaching the text. Text edits lock their keys the
        // same way. egui only honours the lock once the widget has held focus
        // for a frame, so the losing case is caught below.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    } else if file.view.keyboard
        && !file.view.find_typing
        && !file.view.find_focus
        && !file.view.replace_focus
        && !ui.input(|i| i.pointer.any_pressed())
        && ui.memory(|m| {
            m.focused_via()
                .is_some_and(|via| via != egui::FocusDirection::None)
        })
    {
        // The editor had the keyboard and an arrow or Tab key moved it away
        // before the lock above was registered, so take it back. A field that
        // asked for focus itself (find bar, dialog, palette, settings) arrives
        // with `FocusDirection::None` and keeps the keyboard. The find
        // widget's own fields are exempt directly while one of them is being
        // typed in.
        ui.memory_mut(|m| m.request_focus(id));
        focused = true;
    }
    file.view.keyboard = focused;

    let line_h = row_h;
    let line_count = file.buffer.line_count();
    let rows = if wrap.is_some() {
        line_count
    } else {
        file.view.folds.total_rows()
    };
    let content_h = match &wrap {
        Some(w) => w.total + PAD_TOP * 2.0 + 24.0,
        None => rows as f32 * line_h + PAD_TOP * 2.0 + 24.0,
    };
    let max_scroll_y = (content_h - view_h).max(0.0);
    if file.view.max_col_cache.0 != file.buffer.rev {
        let max_col = file
            .buffer
            .lines
            .iter()
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0);
        file.view.max_col_cache = (file.buffer.rev, max_col);
    }
    let content_w = if wrap.is_some() {
        view_w
    } else {
        file.view.max_col_cache.1 as f32 * char_w + 48.0
    };
    let max_scroll_x = (content_w - view_w).max(0.0);
    let mut user_scrolled = false;

    {
        let OpenFile {
            buffer,
            spans,
            view,
            ..
        } = file;
        if resp.hovered() {
            let (dx, dy, shift) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.x,
                    i.smooth_scroll_delta.y,
                    i.modifiers.shift,
                )
            });
            if ui.input(|i| i.modifiers.command) && dy != 0.0 {
                out.zoom += dy.signum() * 0.5;
            } else if dy != 0.0 || dx != 0.0 {
                user_scrolled = true;
                if shift && dx == 0.0 {
                    view.scroll_x = (view.scroll_x - dy).max(0.0);
                } else {
                    view.scroll_y = (view.scroll_y - dy).max(0.0);
                    view.scroll_x = (view.scroll_x - dx).max(0.0);
                }
            }
        }

        let pointer = resp.interact_pointer_pos();
        let on_scrollbar = pointer.is_some_and(|p| p.x > rect.right() - 16.0);
        let sticky_now = match &wrap {
            Some(w) if !w.tops.is_empty() => {
                let line = w.line_at(view.scroll_y);
                let top = w.tops[line.min(w.tops.len() - 1)];
                sticky_scopes(
                    &view.folds,
                    line,
                    view.scroll_y > top + 0.5,
                    style.sticky,
                )
            }
            Some(_) => Vec::new(),
            None => {
                let first = ((view.scroll_y - PAD_TOP) / line_h).floor().max(0.0) as usize;
                let line = view.folds.line_at_row(first);
                sticky_scopes(
                    &view.folds,
                    line,
                    view.scroll_y > PAD_TOP + first as f32 * line_h + 0.5,
                    style.sticky,
                )
            }
        };
        let on_minimap = show_minimap && pointer.is_some_and(|p| minimap_rect.contains(p));
        let dragging_minimap = show_minimap
            && resp.dragged_by(PointerButton::Primary)
            && pointer.is_some_and(|p| p.x >= minimap_rect.left() - 8.0 && p.x <= rect.right());
        if resp.drag_started_by(PointerButton::Primary) && on_minimap {
            if let Some(p) = pointer {
                view.minimap_grab = Some(crate::ui::minimap::drag_grab(
                    p.y,
                    minimap_rect.top(),
                    minimap_rect.height(),
                    view.scroll_y,
                    content_h,
                    view_h,
                ));
            }
        }
        if resp.drag_stopped() {
            view.minimap_grab = None;
        }
        if on_minimap && resp.clicked() {
            if let Some(p) = pointer {
                view.scroll_y = crate::ui::minimap::scroll_for_click(
                    p.y,
                    minimap_rect.top(),
                    minimap_rect.height(),
                    view.scroll_y,
                    content_h,
                    view_h,
                );
                user_scrolled = true;
                view.last_input = now;
            }
        } else if dragging_minimap {
            if let Some(p) = pointer {
                let grab = view.minimap_grab.unwrap_or_else(|| {
                    crate::ui::minimap::drag_grab(
                        p.y,
                        minimap_rect.top(),
                        minimap_rect.height(),
                        view.scroll_y,
                        content_h,
                        view_h,
                    )
                });
                view.scroll_y = crate::ui::minimap::scroll_for_drag(
                    p.y,
                    grab,
                    minimap_rect.top(),
                    minimap_rect.height(),
                    content_h,
                    view_h,
                );
                user_scrolled = true;
                view.last_input = now;
            }
        }
        let alt_held = ui.input(|i| i.modifiers.alt);
        if resp.drag_started_by(PointerButton::Primary) && alt_held {
            view.box_anchor = Some(buffer.cursor);
        }
        if resp.drag_stopped() {
            view.box_anchor = None;
        }
        if resp.double_clicked() && !on_scrollbar && !on_minimap {
            if let Some(p) = pointer {
                let pos = hit_test(
                    ui,
                    p,
                    text_rect,
                    view,
                    buffer,
                    spans,
                    theme,
                    &font,
                    row_h,
                    char_w,
                    wrap.as_ref(),
                    wrap_w,
                );
                buffer.set_cursor(pos, false);
                buffer.select_word();
                view.last_input = now;
            }
        } else if resp.clicked() && !on_minimap {
            if let Some(p) = pointer {
                // Pinned sticky headers are clickable: the click jumps to the
                // header's line and scrolls it to the top of the pane.
                let mut folded = false;
                if p.y >= text_rect.top()
                    && p.y < text_rect.top() + sticky_now.len() as f32 * line_h
                    && p.x >= rect.left()
                    && p.x <= text_rect.right()
                {
                    let index = ((p.y - text_rect.top()) / line_h).floor().max(0.0) as usize;
                    if let Some(&line) = sticky_now.get(index) {
                        if view.folds.hidden(line) {
                            view.folds.unfold_here(line);
                        }
                        buffer.set_cursor(Pos::new(line, 0), false);
                        view.drop_goal();
                        view.wrap_affinity = false;
                        view.scroll_y = match &wrap {
                            Some(w) => w.tops[line.min(w.tops.len().saturating_sub(1))],
                            None => view.folds.row_of(line) as f32 * line_h,
                        };
                        view.last_input = now;
                        folded = true;
                    }
                }
                // The gutter's chevron column folds and unfolds instead of
                // moving the caret.
                let on_fold = p.x >= rect.left()
                    && p.x < rect.left() + 18.0
                    && p.y >= text_rect.top()
                    && p.y < text_rect.bottom();
                let on_test = test_col > 0.0
                    && p.x >= rect.left() + 16.0 + BP_COL
                    && p.x < rect.left() + 16.0 + BP_COL + test_col
                    && p.y >= text_rect.top()
                    && p.y < text_rect.bottom();
                let on_bp = p.x >= rect.left() + 18.0
                    && p.x < text_rect.left() - 10.0
                    && p.y >= text_rect.top()
                    && p.y < text_rect.bottom();
                let goto_def = ui.input(|i| i.modifiers.command);
                let add_caret = ui.input(|i| i.modifiers.alt);
                if folded {
                    // The sticky header click handled this click.
                } else if goto_def && p.x > text_rect.left() {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    buffer.set_cursor(pos, false);
                    buffer.select_word();
                    view.last_input = now;
                    out.command = Some(EditorCommand::GotoDefinition);
                } else if add_caret && p.x > text_rect.left() {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    buffer.add_caret(pos, false);
                    view.last_input = now;
                } else if on_test {
                    let line = match wrap.as_ref() {
                        Some(w) => w.line_at(p.y - text_rect.top() + view.scroll_y),
                        None => {
                            let row = ((p.y - text_rect.top() + view.scroll_y) / line_h)
                                .floor()
                                .max(0.0) as usize;
                            view.folds.line_at_row(row)
                        }
                    };
                    if test_fns.iter().any(|t| t.line == line) {
                        out.run_test = Some(line);
                        folded = true;
                    }
                } else if on_bp {
                    let line = match wrap.as_ref() {
                        Some(w) => w.line_at(p.y - text_rect.top() + view.scroll_y),
                        None => {
                            let row = ((p.y - text_rect.top() + view.scroll_y) / line_h)
                                .floor()
                                .max(0.0) as usize;
                            view.folds.line_at_row(row)
                        }
                    };
                    out.toggle_breakpoint = Some(line);
                    folded = true;
                } else if on_fold {
                    let line = match wrap.as_ref() {
                        Some(w) => w.line_at(p.y - text_rect.top() + view.scroll_y),
                        None => {
                            let row = ((p.y - text_rect.top() + view.scroll_y) / line_h)
                                .floor()
                                .max(0.0) as usize;
                            view.folds.line_at_row(row)
                        }
                    };
                    if view.folds.fold_at(line).is_some() {
                        view.folds.toggle(line);
                        view.last_input = now;
                        folded = true;
                    }
                }
                if !folded {
                    if let Some(line) = fold_pill_at(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    ) {
                        view.folds.toggle(line);
                        view.last_input = now;
                        folded = true;
                    }
                }
                if folded {
                    // The chevron handled this click.
                } else if p.x > rect.right() - 16.0 && content_h > view_h {
                    let frac = ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_y = frac * max_scroll_y;
                } else if p.y > rect.bottom() - 16.0 && max_scroll_x > 0.0 {
                    let frac =
                        ((p.x - text_rect.left()) / text_rect.width().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_x = frac * max_scroll_x;
                } else {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    let shift = ui.input(|i| i.modifiers.shift);
                    buffer.set_cursor(pos, shift);
                    view.drop_goal();
                    view.wrap_affinity = false;
                    let dbl = view
                        .last_click
                        .map(|(t, prev)| now - t < 0.35 && prev == pos)
                        .unwrap_or(false);
                    if dbl {
                        buffer.select_word();
                    }
                    view.last_click = Some((now, pos));
                    view.last_input = now;
                }
            }
        } else if resp.dragged_by(PointerButton::Primary) && !dragging_minimap {
            if let Some(p) = pointer {
                if p.x > rect.right() - 16.0 && content_h > view_h {
                    let frac = ((p.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_y = frac * max_scroll_y;
                } else if p.y > rect.bottom() - 16.0 && max_scroll_x > 0.0 {
                    let frac =
                        ((p.x - text_rect.left()) / text_rect.width().max(1.0)).clamp(0.0, 1.0);
                    view.scroll_x = frac * max_scroll_x;
                } else if alt_held {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    let anchor = *view.box_anchor.get_or_insert(buffer.cursor);
                    buffer.set_box_sel(anchor, pos);
                    view.wrap_affinity = false;
                    view.last_input = now;
                } else {
                    let pos = hit_test(
                        ui,
                        p,
                        text_rect,
                        view,
                        buffer,
                        spans,
                        theme,
                        &font,
                        row_h,
                        char_w,
                        wrap.as_ref(),
                        wrap_w,
                    );
                    buffer.set_cursor(pos, true);
                    view.wrap_affinity = false;
                    view.last_input = now;
                }
            }
        }

        // A right-click drops the caret where the pointer is, unless it landed
        // inside the current selection, then opens the editor menu.
        if resp.secondary_clicked() {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                let pos = hit_test(
                    ui,
                    p,
                    text_rect,
                    view,
                    buffer,
                    spans,
                    theme,
                    &font,
                    row_h,
                    char_w,
                    wrap.as_ref(),
                    wrap_w,
                );
                let inside_selection = buffer.selection().is_some_and(|(a, b)| {
                    let (lo, hi) = if (a.line, a.col) <= (b.line, b.col) {
                        (a, b)
                    } else {
                        (b, a)
                    };
                    let after = pos.line > lo.line || (pos.line == lo.line && pos.col >= lo.col);
                    let before = pos.line < hi.line || (pos.line == hi.line && pos.col <= hi.col);
                    after && before
                });
                if !inside_selection {
                    buffer.set_cursor(pos, false);
                }
                ui.memory_mut(|m| m.request_focus(id));
                view.last_input = now;
            }
        }
        resp.context_menu(|ui| {
            crate::ui::sidebar::style_menu(ui, theme);
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let has_sel = buffer.has_selection();
            if crate::ui::menu_item(ui, theme, "Undo", "Ctrl+Z", true) {
                buffer.undo();
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Redo", "Ctrl+Y", true) {
                buffer.redo();
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Cut", "Ctrl+X", has_sel) {
                let text = buffer.selected_text();
                ui.ctx().copy_text(text);
                buffer.delete_selection();
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Copy", "Ctrl+C", has_sel) {
                let text = buffer.selected_text();
                ui.ctx().copy_text(text);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Paste", "Ctrl+V", true) {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Select All", "Ctrl+A", true) {
                buffer.select_all();
                ui.close();
            }
            if has_sel {
                crate::ui::menu_gap(ui);
                for action in crate::ui::agent_panel::SelectionAction::ALL {
                    if crate::ui::menu_item(ui, theme, action.label(), "", true) {
                        out.selection_action = Some(action);
                        ui.close();
                    }
                }
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Toggle Comment", "Ctrl+/", true) {
                buffer.toggle_comment();
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Format Document", "Shift+Alt+F", true) {
                out.command = Some(EditorCommand::FormatDocument);
                ui.close();
            }
            if has_sel && crate::ui::menu_item(ui, theme, "Format Selection", "", true) {
                out.command = Some(EditorCommand::FormatSelection);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Duplicate Line", "Shift+Alt+Down", true) {
                buffer.duplicate_line();
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Delete Line", "Ctrl+Shift+K", true) {
                buffer.delete_line();
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Move Line Up", "Alt+Up", true) {
                buffer.move_lines(false);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Move Line Down", "Alt+Down", true) {
                buffer.move_lines(true);
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Find", "Ctrl+F", true) {
                view.open_find(buffer, false);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Replace", "Ctrl+H", true) {
                view.open_find(buffer, true);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Go to Line", "Ctrl+G", true) {
                out.command = Some(EditorCommand::Goto);
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Split Editor", "Ctrl+\\", true) {
                out.command = Some(EditorCommand::SplitEditor);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Close Editor", "Ctrl+W", true) {
                out.command = Some(EditorCommand::CloseTab);
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Save", "Ctrl+S", true) {
                out.save = true;
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Revert File", "", true) {
                out.command = Some(EditorCommand::Revert);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Edit with AI…", "Ctrl+Alt+E", true) {
                out.command = Some(EditorCommand::EditWithAi);
                ui.close();
            }
            if let Some(line) = hovered_gutter_line(ui, &rect, &text_rect, view, &wrap, line_h) {
                if let Some(mark) = view.inline_marks.iter().find(|m| m.line == line) {
                    let label = match mark.kind {
                        crate::git::MarkKind::Added => "Revert Change (added)",
                        crate::git::MarkKind::Modified => "Revert Change",
                    };
                    if crate::ui::menu_item(ui, theme, label, "", true) {
                        out.command = Some(EditorCommand::RevertChange(line));
                        ui.close();
                    }
                }
            }
            if crate::ui::menu_item(ui, theme, "Copy Path", "", true) {
                out.command = Some(EditorCommand::CopyPath);
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Insert Snippet…", "", true) {
                out.command = Some(EditorCommand::InsertSnippet);
                ui.close();
            }
            crate::ui::menu_gap(ui);
            if crate::ui::menu_item(ui, theme, "Toggle Terminal", "Ctrl+J", true) {
                out.command = Some(EditorCommand::ToggleTerminal);
                ui.close();
            }
            if crate::ui::menu_item(ui, theme, "Command Palette", "Ctrl+Shift+P", true) {
                out.command = Some(EditorCommand::Palette);
                ui.close();
            }
        });

        view.folds.ensure(buffer);

        if focused {
            handle_keys(
                ui,
                buffer,
                view,
                &mut out,
                KeyMetrics {
                    view_h,
                    row_h,
                    wrap: wrap.is_some().then(|| WrapRows {
                        ctx: ui.ctx().clone(),
                        font: font.clone(),
                        row_h,
                        width: wrap_w,
                        char_w,
                    }),
                },
            );
        }
        // A click or a jump outside a live snippet's current stop ends it.
        sync_snippet_state(buffer, view);

        // A folded block that holds the caret or a find match opens itself, the
        // way VS Code reveals what you are working on.
        let caret_line = buffer.cursor.line;
        if view.folds.hidden(caret_line) {
            view.folds.unfold_here(caret_line);
        }
        if view.find_open {
            let found = view.find_matches.get(view.find_index).map(|(s, _)| s.line);
            if let Some(line) = found {
                if view.folds.hidden(line) {
                    view.folds.unfold_here(line);
                }
            }
        }

        // Keep the caret in view only when it actually moved, so scrolling away
        // from the caret does not snap back.
        let caret_moved = view.seen_cursor != Some(buffer.cursor);
        view.seen_cursor = Some(buffer.cursor);
        if focused {
            // The blink has to keep animating while the editor holds the
            // keyboard, and a caret that just moved must be painted now: this
            // is what made the indicator vanish after an arrow key and stay
            // gone until something else forced a repaint.
            let hold = caret_hold(now, view.last_input).max(0.01);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(hold));
            if caret_moved {
                ui.ctx().request_repaint();
            }
        }
        if (focused || view.reveal) && caret_moved && !on_scrollbar && !user_scrolled {
            let caret_line = buffer.cursor.line;
            // With wrap on, reveal the row the caret is drawn on, not the whole
            // logical line: a long paragraph taller than the pane would
            // otherwise leave the caret scrolled out of sight.
            let (cursor_y, cursor_span) = match &wrap {
                Some(w) => {
                    let top = w.tops[caret_line.min(w.tops.len().saturating_sub(1))];
                    let galley = line_galley(
                        ui.ctx(),
                        buffer,
                        spans,
                        caret_line,
                        theme,
                        &font,
                        row_h,
                        wrap_w,
                        char_w,
                    );
                    let chars = buffer.line_chars(caret_line);
                    let map = char_map(&chars, 4);
                    let idx = map[buffer.cursor.col.min(chars.len())];
                    let row = galley.pos_from_cursor(egui::text::CCursor {
                        index: idx.into(),
                        prefer_next_row: view.wrap_affinity,
                    });
                    (top + row.min.y, row.height().max(line_h))
                }
                None => (view.folds.row_of(caret_line) as f32 * line_h, line_h),
            };
            if view.center {
                // Jumps from search, go-to-line and the palette land the target
                // in the middle of the view, the way VS Code reveals them.
                view.scroll_y = (cursor_y + cursor_span * 0.5 - view_h * 0.5).max(0.0);
            } else if cursor_y - view.scroll_y < 0.0 {
                view.scroll_y = cursor_y;
            } else if cursor_y + cursor_span - view.scroll_y > view_h - 4.0 {
                view.scroll_y = cursor_y + cursor_span - view_h + 4.0;
            }
            if wrap.is_none() {
                let chars = buffer.line_chars(buffer.cursor.line);
                let map = char_map(&chars, 4);
                let cursor_x = map[buffer.cursor.col.min(chars.len())] as f32 * char_w;
                if view.center {
                    view.scroll_x = (cursor_x - view_w * 0.5).max(0.0);
                } else if cursor_x - view.scroll_x < 0.0 {
                    view.scroll_x = cursor_x;
                } else if cursor_x + char_w * 2.0 - view.scroll_x > view_w - 8.0 {
                    view.scroll_x = cursor_x + char_w * 2.0 - view_w + 8.0;
                }
            } else {
                view.scroll_x = 0.0;
            }
        }
        view.reveal = false;
        view.center = false;
        view.scroll_y = view.scroll_y.clamp(0.0, max_scroll_y);
        view.scroll_x = view.scroll_x.max(0.0);

        find_matches(buffer, view);
        if view.find_pending_select && view.find_open {
            view.find_pending_select = false;
            if !view.find_matches.is_empty() {
                select_current_match(buffer, view, row_h, view_h);
            }
        }
        view.ensure_depths(buffer);
        out.selection_anchor =
            selection_anchor_rect(buffer, text_rect, view, wrap.as_ref(), char_w, row_h);

        paint_editor(
            ui,
            rect,
            text_rect,
            buffer,
            spans,
            view,
            theme,
            style,
            &font,
            char_w,
            row_h,
            focused,
            now,
            wrap.as_ref(),
            wrap_w,
            &test_fns,
        );
        snippet_picker_popup(
            ui,
            buffer,
            view,
            theme,
            text_rect,
            char_w,
            row_h,
            wrap.as_ref(),
        );
        if show_minimap {
            let hover = if dragging_minimap {
                None
            } else {
                resp.hover_pos().filter(|p| minimap_rect.contains(*p))
            };
            let preview = match hover {
                Some(p) => {
                    let settled = match view.minimap_hover {
                        Some((last, since))
                            if last.distance(p) <= crate::ui::minimap::HOVER_SLOP =>
                        {
                            (last, since)
                        }
                        _ => (p, now),
                    };
                    view.minimap_hover = Some(settled);
                    let waited = now - settled.1;
                    if waited >= crate::ui::minimap::HOVER_DELAY {
                        true
                    } else {
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(
                            crate::ui::minimap::HOVER_DELAY - waited,
                        ));
                        false
                    }
                }
                None => {
                    view.minimap_hover = None;
                    false
                }
            };
            crate::ui::minimap::paint(
                ui,
                minimap_rect,
                &view.minimap,
                buffer,
                theme,
                view.scroll_y,
                content_h,
                view_h,
                hover,
                preview,
            );
        }
        view.wrap_layout = wrap;

        if view.find_open {
            find_bar(ui, file, theme, rect, text_rect, row_h, &mut out);
        }
    }

    if content_h > view_h + 1.0 {
        editor_scrollbar(ui, rect, theme, &file.view, content_h, view_h);
    }
    if content_w > view_w + 1.0 && file.view.wrap_layout.is_none() {
        editor_hscrollbar(ui, rect, text_rect, theme, &file.view, content_w, view_w);
    }

    out
}

fn editor_scrollbar(
    ui: &Ui,
    rect: Rect,
    theme: &Theme,
    view: &ViewState,
    content_h: f32,
    view_h: f32,
) {
    let track = Rect::from_min_max(
        pos2(rect.right() - 16.0, rect.top() + 6.0),
        pos2(rect.right() - 2.0, rect.bottom() - 6.0),
    );
    let hovered = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.x > rect.right() - 10.0 && p.y >= rect.top() && p.y <= rect.bottom());
    let max_scroll = (content_h - view_h).max(1.0);
    let thumb_h = (view_h / content_h * track.height()).clamp(24.0, track.height());
    let travel = (track.height() - thumb_h).max(0.0);
    let t = (view.scroll_y / max_scroll).clamp(0.0, 1.0);
    let width = crate::theme::SLIM_SCROLL_WIDTH;
    let x = track.right() - width;
    let thumb = Rect::from_min_size(pos2(x, track.top() + t * travel), vec2(width, thumb_h));
    ui.painter().rect_filled(
        thumb,
        CornerRadius::same((width * 0.5) as u8),
        if hovered {
            theme.text_faint
        } else {
            theme.text_faint.gamma_multiply(0.45)
        },
    );
}

fn editor_hscrollbar(
    ui: &Ui,
    rect: Rect,
    text_rect: Rect,
    theme: &Theme,
    view: &ViewState,
    content_w: f32,
    view_w: f32,
) {
    let track = Rect::from_min_max(
        pos2(text_rect.left(), rect.bottom() - 10.0),
        pos2(text_rect.right(), rect.bottom() - 2.0),
    );
    let hovered = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| p.y > rect.bottom() - 14.0 && p.x >= rect.left() && p.x <= rect.right());
    let max_scroll = (content_w - view_w).max(1.0);
    let thumb_w = (view_w / content_w * track.width()).clamp(24.0, track.width());
    let travel = (track.width() - thumb_w).max(0.0);
    let t = (view.scroll_x / max_scroll).clamp(0.0, 1.0);
    let height = crate::theme::SLIM_SCROLL_WIDTH;
    let y = track.bottom() - height;
    let thumb = Rect::from_min_size(pos2(track.left() + t * travel, y), vec2(thumb_w, height));
    ui.painter().rect_filled(
        thumb,
        CornerRadius::same((height * 0.5) as u8),
        if hovered {
            theme.text_faint
        } else {
            theme.text_faint.gamma_multiply(0.45)
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_editor(
    ui: &Ui,
    rect: Rect,
    text_rect: Rect,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    view: &ViewState,
    theme: &Theme,
    style: &EditorStyle,
    font: &FontId,
    char_w: f32,
    row_h: f32,
    focused: bool,
    now: f64,
    wrap: Option<&WrapLayout>,
    wrap_w: f32,
    test_fns: &[crate::test_runner::TestFn],
) {
    if let Some(wrap) = wrap {
        paint_wrapped(
            ui, rect, text_rect, buffer, spans, view, theme, style, font, wrap, wrap_w, char_w,
            focused, now, &test_fns,
        );
        return;
    }
    // Everything the editor paints is clipped to the editor's own rect: rows
    // scrolled above the view (the caret's line tint among them) must never
    // reach the tab strip or the breadcrumbs above it.
    let painter = ui.painter().with_clip_rect(rect);
    let line_h = row_h;
    let text_painter = painter.with_clip_rect(text_rect);

    let folds = &view.folds;
    let total_rows = folds.total_rows();
    let first = ((view.scroll_y - PAD_TOP) / line_h).floor().max(0.0) as usize;
    let last =
        (((view.scroll_y + text_rect.height()) / line_h).ceil() as usize + 1).min(total_rows);
    let row_y = |row: usize| text_rect.top() + row as f32 * line_h - view.scroll_y;

    // Debugger execution line: a soft yellow row.
    if let Some(exec) = style.execution_line {
        if exec < buffer.line_count() && !folds.hidden(exec) {
            let cy = row_y(folds.row_of(exec));
            if cy + line_h > text_rect.top() && cy < text_rect.bottom() {
                painter.rect_filled(
                    Rect::from_min_max(pos2(rect.left(), cy), pos2(rect.right(), cy + line_h)),
                    0.0,
                    theme.yellow.gamma_multiply(0.14),
                );
            }
        }
    }

    // Active line tint.
    if focused {
        let cy = row_y(folds.row_of(buffer.cursor.line));
        if cy + line_h > text_rect.top() && cy < text_rect.bottom() {
            painter.rect_filled(
                Rect::from_min_max(pos2(text_rect.left(), cy), pos2(rect.right(), cy + line_h)),
                0.0,
                theme.line_hl,
            );
        }
    }

    // Inline working-tree change markers: green for added lines, amber for
    // modified ones, with a matching bar at the edge of the gutter.
    let inline: std::collections::HashMap<usize, crate::git::LineMark> = view
        .inline_marks
        .iter()
        .cloned()
        .map(|m| (m.line, m))
        .collect();
    if !inline.is_empty() {
        for row in first..last {
            let line = folds.line_at_row(row);
            let Some(mark) = inline.get(&line) else {
                continue;
            };
            let cy = row_y(row);
            let (tint, _) = inline_colors(mark.kind, theme);
            painter.rect_filled(
                Rect::from_min_max(pos2(text_rect.left(), cy), pos2(rect.right(), cy + line_h)),
                0.0,
                tint,
            );
        }
    }

    // Bracket matching on the bracket next to the caret.
    if let Some((a, b)) = bracket_pair(buffer, buffer.cursor.line, buffer.cursor.col) {
        for p in [a, b] {
            let chars = buffer.line_chars(p.line);
            let map = char_map(&chars, 4);
            let x = text_rect.left() + map[p.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let cy = row_y(folds.row_of(p.line));
            if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
                continue;
            }
            let r = Rect::from_min_size(pos2(x - 1.0, cy + 1.0), vec2(char_w + 2.0, line_h - 2.0));
            painter.rect_filled(r, 2.0, theme.selection);
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(1.0, theme.accent.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
        }
    }

    let selection = buffer.selection();
    if let Some((start, end)) = selection {
        for line in start.line..=end.line.min(buffer.line_count().saturating_sub(1)) {
            if folds.hidden(line) {
                continue;
            }
            let chars = buffer.line_chars(line);
            let map = char_map(&chars, 4);
            let from = if line == start.line { start.col } else { 0 };
            let to = if line == end.line {
                end.col
            } else {
                chars.len()
            };
            let x0 = text_rect.left() + map[from.min(chars.len())] as f32 * char_w - view.scroll_x;
            let mut x1 =
                text_rect.left() + map[to.min(chars.len())] as f32 * char_w - view.scroll_x;
            if line == end.line && to < chars.len() {
                x1 += char_w;
            }
            let x1 = x1.max(x0 + 2.0);
            let cy = row_y(folds.row_of(line));
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, cy), pos2(x1, cy + line_h)),
                2.0,
                theme.selection,
            );
        }
    }

    // Column (box) selection: one rectangle per row across the line span.
    if let Some((lo, hi)) = buffer.box_sel {
        let last = hi.line.min(buffer.line_count().saturating_sub(1));
        for line in lo.line..=last {
            if folds.hidden(line) {
                continue;
            }
            let chars = buffer.line_chars(line);
            let map = char_map(&chars, 4);
            let from = lo.col.min(chars.len());
            let to = hi.col.min(chars.len()).max(from);
            let x0 = text_rect.left() + map[from] as f32 * char_w - view.scroll_x;
            let x1 = text_rect.left() + map[to] as f32 * char_w - view.scroll_x;
            let cy = row_y(folds.row_of(line));
            let width = if to > from {
                (x1 - x0).max(char_w)
            } else {
                2.0
            };
            painter.rect_filled(
                Rect::from_min_size(pos2(x0, cy), vec2(width, line_h)),
                2.0,
                theme.selection,
            );
        }
    }

    // Search highlights.
    if view.find_open && !view.find_query.is_empty() {
        for (idx, (start, end)) in view.find_matches.iter().enumerate() {
            if folds.hidden(start.line) {
                continue;
            }
            let chars = buffer.line_chars(start.line);
            let map = char_map(&chars, 4);
            let x0 =
                text_rect.left() + map[start.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let x1 =
                text_rect.left() + map[end.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let cy = row_y(folds.row_of(start.line));
            let is_current = idx == view.find_index;
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, cy), pos2(x1.max(x0 + char_w), cy + line_h)),
                2.0,
                if is_current {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 90)
                } else {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 32)
                },
            );
        }
    }

    // Compiler problems under the word they point at.
    for (line, col, is_error) in &style.problems {
        let line = line.saturating_sub(1);
        if line >= buffer.line_count() || folds.hidden(line) {
            continue;
        }
        let chars = buffer.line_chars(line);
        let map = char_map(&chars, 4);
        let from = col.saturating_sub(1).min(chars.len());
        let to = (from + 12).min(chars.len()).max(from);
        let x0 = text_rect.left() + map[from] as f32 * char_w - view.scroll_x;
        let x1 = text_rect.left() + map[to] as f32 * char_w - view.scroll_x;
        let cy = row_y(folds.row_of(line));
        if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
            continue;
        }
        let color = if *is_error { theme.red } else { theme.yellow };
        let y = cy + line_h - 1.5;
        painter.line_segment(
            [pos2(x0, y), pos2(x1.max(x0 + char_w * 0.6), y)],
            Stroke::new(1.5, color),
        );
    }

    // Extra carets and their selections.
    for (start, end) in buffer.extras.iter().copied() {
        if start != end {
            for line in start.line..=end.line.min(buffer.line_count().saturating_sub(1)) {
                if folds.hidden(line) {
                    continue;
                }
                let chars = buffer.line_chars(line);
                let map = char_map(&chars, 4);
                let from = if line == start.line { start.col } else { 0 };
                let to = if line == end.line {
                    end.col
                } else {
                    chars.len()
                };
                let x0 =
                    text_rect.left() + map[from.min(chars.len())] as f32 * char_w - view.scroll_x;
                let mut x1 =
                    text_rect.left() + map[to.min(chars.len())] as f32 * char_w - view.scroll_x;
                if line == end.line && to < chars.len() {
                    x1 += char_w;
                }
                let cy = row_y(folds.row_of(line));
                painter.rect_filled(
                    Rect::from_min_max(pos2(x0, cy), pos2(x1.max(x0 + 2.0), cy + line_h)),
                    2.0,
                    theme.selection,
                );
            }
        }
        if focused && caret_visible(now, view.last_input) {
            let chars = buffer.line_chars(end.line);
            let map = char_map(&chars, 4);
            let x =
                text_rect.left() + map[end.col.min(chars.len())] as f32 * char_w - view.scroll_x;
            let cy = row_y(folds.row_of(end.line));
            text_painter.rect_filled(
                Rect::from_min_size(
                    pos2(x, cy + 1.0),
                    vec2((char_w * 0.14).max(1.6), line_h - 2.0),
                ),
                1.0,
                theme.accent,
            );
        }
    }

    // Indent guides, on the painted row of each line so folds keep them aligned.
    if style.show_indents {
        let guide = theme.border_soft;
        let step = view.indent_step(style, buffer);
        for row in first..last {
            let line = folds.line_at_row(row);
            let chars = buffer.line_chars(line);
            let lead = chars
                .iter()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count();
            let map = char_map(&chars, 4);
            let width = map.get(lead).copied().unwrap_or(0);
            let cy = row_y(row);
            let mut col = 0;
            while col + step <= width {
                let x = text_rect.left() + col as f32 * char_w - view.scroll_x + 0.5;
                painter.line_segment(
                    [pos2(x, cy + 2.0), pos2(x, cy + line_h - 2.0)],
                    Stroke::new(1.0, guide),
                );
                col += step;
            }
        }
    }

    // Text.
    paint_ruler(
        &painter,
        text_rect,
        style.ruler,
        char_w,
        view.scroll_x,
        theme,
    );
    for row in first..last {
        let line = folds.line_at_row(row);
        let cy = row_y(row);
        if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
            continue;
        }
        let galley = ui
            .painter()
            .layout_job(line_job(buffer, spans, line, theme, font, line_h));
        text_painter.galley(
            pos2(text_rect.left() - view.scroll_x, cy),
            galley,
            theme.text,
        );
    }

    // Whitespace marks over the text: dots for spaces, arrows for tabs.
    if style.whitespace != WhitespaceMode::Off {
        let color = theme.text_faint.gamma_multiply(0.55);
        for row in first..last {
            let line = folds.line_at_row(row);
            let cy = row_y(row);
            if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
                continue;
            }
            let chars = buffer.line_chars(line);
            if chars.len() > 4000 {
                continue;
            }
            let range = match style.whitespace {
                WhitespaceMode::All => None,
                WhitespaceMode::Selection => {
                    match selection_range(selection, line, chars.len()) {
                        Some(r) => Some(r),
                        None => continue,
                    }
                }
                WhitespaceMode::Off => continue,
            };
            for (col, mark) in whitespace_marks(&chars, 4, range) {
                let x = text_rect.left() + col as f32 * char_w - view.scroll_x;
                if x > text_rect.right() || x + char_w < text_rect.left() {
                    continue;
                }
                paint_whitespace_mark(&text_painter, x, cy, char_w, line_h, mark, color);
            }
        }
    }

    // Rainbow brackets, drawn over the token colour of each bracket glyph.
    for row in first..last {
        if !style.rainbow {
            break;
        }
        let line = folds.line_at_row(row);
        let chars = buffer.line_chars(line);
        if chars.len() > 2000 {
            continue;
        }
        let cy = row_y(row);
        if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
            continue;
        }
        let (marks, _) = scan_brackets(&chars, view.depth_at(line));
        if marks.is_empty() {
            continue;
        }
        let map = char_map(&chars, 4);
        for (col, depth) in marks {
            let x = text_rect.left() + map.get(col).copied().unwrap_or(0) as f32 * char_w
                - view.scroll_x;
            if x < text_rect.left() - char_w || x > text_rect.right() {
                continue;
            }
            let color = bracket_color(theme, depth);
            let galley = text_painter.layout_no_wrap(chars[col].to_string(), font.clone(), color);
            text_painter.galley(
                pos2(x, cy + (line_h - galley.size().y) * 0.5),
                galley,
                color,
            );
        }
    }

    // Gutter.
    let gutter_rect = Rect::from_min_max(rect.min, pos2(text_rect.left(), rect.bottom()));
    let gutter_painter = painter.with_clip_rect(gutter_rect);
    gutter_painter.line_segment(
        [
            pos2(text_rect.left() - 0.5, rect.top()),
            pos2(text_rect.left() - 0.5, rect.bottom()),
        ],
        Stroke::new(1.0, theme.border_soft),
    );
    if style.line_numbers {
        for row in first..last {
            let line = folds.line_at_row(row);
            let cy = row_y(row);
            let is_current = line == buffer.cursor.line;
            let color = if is_current {
                theme.text_dim
            } else {
                theme.text_faint
            };
            let nf = theme::mono_font(style.font_size - 1.0);
            let galley = gutter_painter.layout_no_wrap((line + 1).to_string(), nf, color);
            let pos = pos2(
                text_rect.left() - 10.0 - galley.size().x,
                cy + (line_h - galley.size().y) * 0.5,
            );
            gutter_painter.galley(pos, galley, color);
        }
    }
    if !inline.is_empty() {
        for row in first..last {
            let line = folds.line_at_row(row);
            let Some(mark) = inline.get(&line) else {
                continue;
            };
            let cy = row_y(row);
            let (_, bar) = inline_colors(mark.kind, theme);
            gutter_painter.rect_filled(
                Rect::from_min_size(
                    pos2(text_rect.left() - 5.0, cy + 2.0),
                    vec2(3.0, line_h - 4.0),
                ),
                CornerRadius::same(1),
                bar,
            );
        }
    }

    // Breakpoint dots and the debugger's execution arrow, in the breakpoint
    // column between the fold chevrons and the test markers.
    for &(line, enabled) in &style.breakpoints {
        let line = line as usize;
        if line >= buffer.line_count() || folds.hidden(line) {
            continue;
        }
        let row = folds.row_of(line);
        if row < first || row >= last {
            continue;
        }
        let cy = row_y(row);
        if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
            continue;
        }
        let center = pos2(rect.left() + 16.0 + BP_COL * 0.5, cy + line_h * 0.5);
        if enabled {
            gutter_painter.circle_filled(center, 4.5, theme.red);
        } else {
            gutter_painter.circle_stroke(center, 4.0, Stroke::new(1.4, theme.text_disabled));
        }
    }
    if let Some(exec) = style.execution_line {
        if exec < buffer.line_count() && !folds.hidden(exec) {
            let row = folds.row_of(exec);
            if row >= first && row < last {
                let cy = row_y(row);
                if cy + line_h >= text_rect.top() && cy <= text_rect.bottom() {
                    let center = pos2(rect.left() + 16.0 + BP_COL * 0.5, cy + line_h * 0.5);
                    let tri = vec![
                        pos2(center.x - 4.0, center.y - 4.5),
                        pos2(center.x - 4.0, center.y + 4.5),
                        pos2(center.x + 4.5, center.y),
                    ];
                    gutter_painter.add(egui::Shape::convex_polygon(
                        tri,
                        theme.yellow,
                        Stroke::NONE,
                    ));
                }
            }
        }
    }

    // Fold chevrons in the gutter and a badge on collapsed lines.
    if wrap.is_none() {
        for row in first..last {
            let line = folds.line_at_row(row);
            if folds.fold_at(line).is_none() {
                continue;
            }
            let cy = row_y(row);
            if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
                continue;
            }
            let box_rect = Rect::from_min_size(
                pos2(rect.left() + 2.0, cy + (line_h - 14.0) * 0.5),
                vec2(14.0, 14.0),
            );
            let hovered = ui.rect_contains_pointer(box_rect);
            let color = if hovered {
                theme.text
            } else {
                theme.text_faint
            };
            if hovered {
                gutter_painter.rect_filled(box_rect, CornerRadius::same(3), theme.wash(14));
            }
            crate::icons::paint(
                &gutter_painter,
                box_rect.shrink(3.0),
                if folds.is_folded(line) {
                    crate::icons::Icon::ChevronRight
                } else {
                    crate::icons::Icon::ChevronDown
                },
                color,
                1.4,
            );
            if folds.is_folded(line) {
                let chars = buffer.line_chars(line);
                let map = char_map(&chars, 4);
                let x = text_rect.left() + map[chars.len()] as f32 * char_w - view.scroll_x;
                paint_fold_pill(
                    &text_painter,
                    pos2(x, cy),
                    line_h,
                    folds.hidden_count(line),
                    style.font_size,
                    theme,
                );
            }
        }
    }

    // Test markers: a play triangle per test function, replaced by the run's
    // pass/fail state once it has finished.
    if !test_fns.is_empty() {
        for tf in test_fns {
            if folds.hidden(tf.line) {
                continue;
            }
            let row = folds.row_of(tf.line);
            if row < first || row >= last {
                continue;
            }
            let cy = row_y(row);
            if cy + line_h < text_rect.top() || cy > text_rect.bottom() {
                continue;
            }
            let box_rect = Rect::from_min_size(
                pos2(
                    rect.left() + 16.0 + BP_COL + 2.0,
                    cy + (line_h - 14.0) * 0.5,
                ),
                vec2(14.0, 14.0),
            );
            let hovered = ui.rect_contains_pointer(box_rect);
            let state = buffer
                .path
                .as_deref()
                .and_then(|p| crate::test_runner::mark_for(p, tf.line));
            crate::ui::tests_view::paint_marker(&gutter_painter, box_rect, state, hovered, theme);
        }
    }

    // Sticky scopes: the enclosing block headers that scrolled off the top,
    // pinned so the eye keeps its place, the way VS Code's sticky scroll does.
    let sticky = sticky_scopes(
        folds,
        folds.line_at_row(first),
        view.scroll_y > PAD_TOP + first as f32 * line_h + 0.5,
        style.sticky,
    );
    if !sticky.is_empty() {
        let band = Rect::from_min_max(
            pos2(rect.left(), text_rect.top()),
            pos2(rect.right(), text_rect.top() + sticky.len() as f32 * line_h),
        );
        painter.rect_filled(band, 0.0, sticky_fill(theme));
        for (row, line) in sticky.iter().enumerate() {
            let y = text_rect.top() + row as f32 * line_h;
            let row_rect = Rect::from_min_max(
                pos2(text_rect.left(), y),
                pos2(text_rect.right(), y + line_h),
            );
            if !buffer.line(*line).is_empty() {
                let indent = indent_of(buffer.line(*line)) as f32 * char_w;
                let job = line_job(buffer, spans, *line, theme, font, line_h);
                let galley = ui.painter().layout_job(job);
                painter.with_clip_rect(row_rect).galley(
                    pos2(text_rect.left() + indent - view.scroll_x, y),
                    galley,
                    theme.text,
                );
            }
        }
        painter.line_segment(
            [band.left_bottom(), band.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );
    }

    // Caret.
    if focused {
        let blink = caret_visible(now, view.last_input);
        if blink {
            let chars = buffer.line_chars(buffer.cursor.line);
            let map = char_map(&chars, 4);
            let x = text_rect.left() + map[buffer.cursor.col.min(chars.len())] as f32 * char_w
                - view.scroll_x;
            let cy = row_y(folds.row_of(buffer.cursor.line));
            text_painter.rect_filled(
                Rect::from_min_size(
                    pos2(x, cy + 1.0),
                    vec2((char_w * 0.14).max(1.6), line_h - 2.0),
                ),
                1.0,
                theme.accent,
            );
        }
    }
}

/// Layout for one unwrapped line: the syntax spans of the line turned into a
/// job that paints one row tall.
fn line_job(
    buffer: &Buffer,
    spans: &[Vec<Span>],
    line: usize,
    theme: &Theme,
    font: &FontId,
    line_h: f32,
) -> egui::text::LayoutJob {
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let expanded = expand_tabs(&chars, 4);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.first_row_min_height = line_h;
    let line_spans = spans.get(line).map(|s| s.as_slice()).unwrap_or(&[]);
    let mut cursor = 0usize;
    for span in line_spans {
        if span.start >= chars.len() || span.end <= span.start {
            continue;
        }
        let start = span.start.max(cursor).min(chars.len());
        let end = span.end.min(chars.len());
        if end <= start {
            continue;
        }
        let s = map[start];
        let e = if end >= chars.len() {
            expanded.len()
        } else {
            map[end]
        };
        if s > cursor {
            let plain: String = expanded.chars().skip(cursor).take(s - cursor).collect();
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
        let text: String = expanded.chars().skip(s).take(e.saturating_sub(s)).collect();
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: theme::syntax_color(theme, span.tok),
                ..Default::default()
            },
        );
        cursor = e;
    }
    if cursor < expanded.len() {
        let rest: String = expanded.chars().skip(cursor).collect();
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
    job
}

/// Deepest the sticky band may stack, so it never eats the editor.
pub const MAX_STICKY_LEVELS: usize = 2;

/// Block headers pinned to the top of the view, outermost first.
///
/// `top_line` is the first line visible in the viewport and `top_clipped` says
/// whether that line has already scrolled partly under the top edge. Ancestors
/// of the first visible line are always pinned; the line itself joins the band
/// only once it is clipped, so a header that is still fully visible is left to
/// its own row. The band stacks at most [`MAX_STICKY_LEVELS`] deep.
pub fn sticky_scopes(
    folds: &FoldState,
    top_line: usize,
    top_clipped: bool,
    max: usize,
) -> Vec<usize> {
    let cap = max.min(MAX_STICKY_LEVELS);
    if cap == 0 {
        return Vec::new();
    }
    let mut scopes = folds.ancestors(top_line);
    if top_clipped
        && folds.fold_at(top_line).is_some()
        && !folds.hidden(top_line)
        && !scopes.contains(&top_line)
    {
        scopes.push(top_line);
    }
    if scopes.len() > cap {
        scopes.drain(..scopes.len() - cap);
    }
    scopes
}

/// Fill for the pinned sticky band: the editor background lifted slightly
/// toward the theme's surface colour, so the band reads as an overlay row
/// without hiding the rows beneath its edges.
pub fn sticky_fill(theme: &Theme) -> Color32 {
    let (bg, hi) = (theme.bg, theme.surface_hi);
    let mix = |a: u8, b: u8| ((u16::from(a) * 3 + u16::from(b)) / 4) as u8;
    Color32::from_rgb(
        mix(bg.r(), hi.r()),
        mix(bg.g(), hi.g()),
        mix(bg.b(), hi.b()),
    )
}

/// Kind of whitespace mark drawn on a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhitespaceMark {
    Space,
    Tab,
}

/// Whitespace glyphs of one line in expanded cell columns: a dot for every
/// space and an arrow at the first cell of every tab. `range` limits the
/// marks to a char-column span (used when only the selection is rendered).
pub fn whitespace_marks(
    chars: &[char],
    tab: usize,
    range: Option<(usize, usize)>,
) -> Vec<(usize, WhitespaceMark)> {
    let mut out = Vec::new();
    let mut col = 0usize;
    for (index, ch) in chars.iter().enumerate() {
        let inside = range.map_or(true, |(from, to)| index >= from && index < to);
        match ch {
            ' ' => {
                if inside {
                    out.push((col, WhitespaceMark::Space));
                }
                col += 1;
            }
            '\t' => {
                if inside {
                    out.push((col, WhitespaceMark::Tab));
                }
                col = (col / tab.max(1) + 1) * tab.max(1);
            }
            _ => col += 1,
        }
    }
    out
}

/// Char-column span the selection covers on `line`, if any.
pub fn selection_range(
    selection: Option<(Pos, Pos)>,
    line: usize,
    len: usize,
) -> Option<(usize, usize)> {
    let (start, end) = selection?;
    let (start, end) = if (start.line, start.col) <= (end.line, end.col) {
        (start, end)
    } else {
        (end, start)
    };
    if line < start.line || line > end.line {
        return None;
    }
    let from = if line == start.line { start.col } else { 0 };
    let to = if line == end.line { end.col } else { len };
    (to > from).then_some((from, to))
}

/// X position of the vertical ruler for `column`, or `None` when it is off or
/// scrolled past the text area.
pub fn ruler_x(
    text_left: f32,
    text_right: f32,
    column: usize,
    char_w: f32,
    scroll_x: f32,
) -> Option<f32> {
    if column == 0 {
        return None;
    }
    let x = text_left + column as f32 * char_w - scroll_x;
    (x > text_left && x < text_right).then_some(x)
}

// Painted whitespace and the ruler, shared by the wrapped and unwrapped paths.
fn paint_whitespace_mark(
    painter: &egui::Painter,
    x: f32,
    y_top: f32,
    char_w: f32,
    row_h: f32,
    mark: WhitespaceMark,
    color: Color32,
) {
    let cy = y_top + row_h * 0.5;
    match mark {
        WhitespaceMark::Space => {
            painter.circle_filled(pos2(x + char_w * 0.5, cy), 1.0, color);
        }
        WhitespaceMark::Tab => {
            let x0 = x + 1.5;
            let x1 = x + (char_w - 1.5).max(4.0);
            painter.line_segment([pos2(x0, cy), pos2(x1, cy)], Stroke::new(1.0, color));
            painter.line_segment(
                [pos2(x1 - 3.0, cy - 2.5), pos2(x1, cy)],
                Stroke::new(1.0, color),
            );
            painter.line_segment(
                [pos2(x1 - 3.0, cy + 2.5), pos2(x1, cy)],
                Stroke::new(1.0, color),
            );
        }
    }
}

fn paint_ruler(
    painter: &egui::Painter,
    text_rect: Rect,
    ruler: usize,
    char_w: f32,
    scroll_x: f32,
    theme: &Theme,
) {
    let Some(x) = ruler_x(text_rect.left(), text_rect.right(), ruler, char_w, scroll_x) else {
        return;
    };
    painter.with_clip_rect(text_rect).rect_filled(
        Rect::from_min_size(pos2(x, text_rect.top()), vec2(1.0, text_rect.height())),
        0.0,
        theme.text_faint.gamma_multiply(0.28),
    );
}

/// Painting for soft-wrapped buffers: every line is placed at its cached top,
/// so selection, search hits, the caret and the gutter follow the wrapped rows.
#[allow(clippy::too_many_arguments)]
fn paint_wrapped(
    ui: &Ui,
    rect: Rect,
    text_rect: Rect,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    view: &ViewState,
    theme: &Theme,
    style: &EditorStyle,
    font: &FontId,
    wrap: &WrapLayout,
    wrap_w: f32,
    char_w: f32,
    focused: bool,
    now: f64,
    test_fns: &[crate::test_runner::TestFn],
) {
    if wrap.tops.is_empty() {
        return;
    }
    // Everything the editor paints is clipped to the editor's own rect: a
    // wrapped row scrolled above the view (the caret's line tint among them)
    // must never reach the tab strip or the breadcrumbs above it.
    let painter = ui.painter().with_clip_rect(rect);
    let text_painter = painter.with_clip_rect(text_rect);
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(font)).max(10.0);
    paint_ruler(&painter, text_rect, style.ruler, char_w, 0.0, theme);
    let first = wrap.line_at(view.scroll_y);
    let last = (wrap.line_at(view.scroll_y + text_rect.height()) + 1).min(buffer.line_count());
    let selection = buffer.selection();
    let caret = buffer.cursor;
    let brackets = bracket_pair(buffer, caret.line, caret.col);
    let inline: std::collections::HashMap<usize, crate::git::LineMark> = view
        .inline_marks
        .iter()
        .cloned()
        .map(|m| (m.line, m))
        .collect();
    let top_of = |line: usize| {
        // A cached layout can trail a buffer for one frame (a revert, a tab
        // swap); clamp rather than index past the rows it knows about.
        let index = line.min(wrap.tops.len().saturating_sub(1));
        text_rect.top() + wrap.tops[index] - view.scroll_y
    };

    // Fold chevrons and collapsed badges, on the wrapped layout's own tops.
    for (line, line_height) in wrap.heights.iter().enumerate().take(last).skip(first) {
        if view.folds.hidden(line) || view.folds.fold_at(line).is_none() {
            continue;
        }
        let top = top_of(line);
        let height = line_height.max(row_h);
        let box_rect = Rect::from_min_size(
            pos2(rect.left() + 2.0, top + (height - 14.0) * 0.5),
            vec2(14.0, 14.0),
        );
        let hovered = ui.rect_contains_pointer(box_rect);
        if hovered {
            painter.rect_filled(box_rect, CornerRadius::same(3), theme.wash(14));
        }
        crate::icons::paint(
            &painter.with_clip_rect(Rect::from_min_max(
                rect.min,
                pos2(text_rect.left(), rect.max.y),
            )),
            box_rect.shrink(3.0),
            if view.folds.is_folded(line) {
                crate::icons::Icon::ChevronRight
            } else {
                crate::icons::Icon::ChevronDown
            },
            if hovered {
                theme.text
            } else {
                theme.text_faint
            },
            1.4,
        );
        if view.folds.is_folded(line) {
            let galley = line_galley(
                ui.ctx(),
                buffer,
                spans,
                line,
                theme,
                font,
                row_h,
                wrap_w,
                char_w,
            );
            paint_fold_pill(
                &painter,
                pos2(text_rect.left() + galley.size().x, top),
                row_h,
                view.folds.hidden_count(line),
                style.font_size,
                theme,
            );
        }
    }

    if !test_fns.is_empty() {
        let gutter_painter = painter.with_clip_rect(Rect::from_min_max(
            rect.min,
            pos2(text_rect.left(), rect.max.y),
        ));
        for tf in test_fns {
            if tf.line < first || tf.line >= last || view.folds.hidden(tf.line) {
                continue;
            }
            let top = top_of(tf.line);
            let height = wrap
                .heights
                .get(tf.line)
                .copied()
                .unwrap_or(row_h)
                .max(row_h);
            let box_rect = Rect::from_min_size(
                pos2(
                    rect.left() + 16.0 + BP_COL + 2.0,
                    top + (height - 14.0) * 0.5,
                ),
                vec2(14.0, 14.0),
            );
            let hovered = ui.rect_contains_pointer(box_rect);
            let state = buffer
                .path
                .as_deref()
                .and_then(|p| crate::test_runner::mark_for(p, tf.line));
            crate::ui::tests_view::paint_marker(&gutter_painter, box_rect, state, hovered, theme);
        }
    }

    if let Some(exec) = style.execution_line {
        let exec = exec.min(buffer.line_count().saturating_sub(1));
        if !view.folds.hidden(exec) {
            let top = top_of(exec);
            let h = wrap.heights.get(exec).copied().unwrap_or(row_h).max(row_h);
            painter.rect_filled(
                Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), top + h)),
                0.0,
                theme.yellow.gamma_multiply(0.14),
            );
        }
    }
    {
        let gutter_painter = painter.with_clip_rect(Rect::from_min_max(
            rect.min,
            pos2(text_rect.left(), rect.max.y),
        ));
        for &(line, enabled) in &style.breakpoints {
            let line = line as usize;
            if line < first || line >= last || view.folds.hidden(line) {
                continue;
            }
            let top = top_of(line);
            let height = wrap.heights.get(line).copied().unwrap_or(row_h).max(row_h);
            let center = pos2(rect.left() + 16.0 + BP_COL * 0.5, top + height * 0.5);
            if enabled {
                gutter_painter.circle_filled(center, 4.5, theme.red);
            } else {
                gutter_painter.circle_stroke(center, 4.0, Stroke::new(1.4, theme.text_disabled));
            }
        }
        if let Some(exec) = style.execution_line {
            if exec >= first && exec < last && !view.folds.hidden(exec) {
                let top = top_of(exec);
                let height = wrap.heights.get(exec).copied().unwrap_or(row_h).max(row_h);
                let center = pos2(rect.left() + 16.0 + BP_COL * 0.5, top + height * 0.5);
                let tri = vec![
                    pos2(center.x - 4.0, center.y - 4.5),
                    pos2(center.x - 4.0, center.y + 4.5),
                    pos2(center.x + 4.5, center.y),
                ];
                gutter_painter.add(egui::Shape::convex_polygon(tri, theme.yellow, Stroke::NONE));
            }
        }
    }

    if focused {
        let top = top_of(caret.line);
        let h = wrap.heights[caret.line.min(wrap.heights.len().saturating_sub(1))];
        if top + h > text_rect.top() && top < text_rect.bottom() {
            painter.rect_filled(
                Rect::from_min_max(pos2(text_rect.left(), top), pos2(rect.right(), top + h)),
                0.0,
                theme.line_hl,
            );
        }
    }

    for line in first..last {
        if view.folds.hidden(line) {
            continue;
        }
        let galley = line_galley(
            ui.ctx(),
            buffer,
            spans,
            line,
            theme,
            font,
            row_h,
            wrap_w,
            char_w,
        );
        let top = top_of(line);
        let chars = buffer.line_chars(line);
        if let Some(mark) = inline.get(&line) {
            let height = wrap.heights.get(line).copied().unwrap_or(row_h).max(row_h);
            let (tint, bar) = inline_colors(mark.kind, theme);
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(text_rect.left(), top),
                    pos2(rect.right(), top + height),
                ),
                0.0,
                tint,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    pos2(text_rect.left() - 5.0, top + 2.0),
                    vec2(3.0, height - 4.0),
                ),
                CornerRadius::same(1),
                bar,
            );
        }

        if let Some((start, end)) = selection {
            if line >= start.line && line <= end.line {
                let from = if line == start.line { start.col } else { 0 };
                let to = if line == end.line {
                    end.col
                } else {
                    chars.len()
                };
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, from, to) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(text_rect.left() + x0, top + y0),
                            pos2(text_rect.left() + x1, top + y1),
                        ),
                        2.0,
                        theme.selection,
                    );
                }
            }
        }

        // Secondary selections on this line.
        for (start, end) in buffer.extras.iter().copied() {
            if start == end || line < start.line || line > end.line {
                continue;
            }
            let from = if line == start.line { start.col } else { 0 };
            let to = if line == end.line {
                end.col
            } else {
                chars.len()
            };
            for (x0, x1, y0, y1) in range_rows(&galley, &chars, from, to) {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(text_rect.left() + x0, top + y0),
                        pos2(text_rect.left() + x1, top + y1),
                    ),
                    2.0,
                    theme.selection,
                );
            }
        }

        // Column selection highlight on this row.
        if let Some((lo, hi)) = buffer.box_sel {
            if line >= lo.line && line <= hi.line {
                let from = lo.col.min(chars.len());
                let to = hi.col.min(chars.len()).max(from);
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, from, to) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(text_rect.left() + x0, top + y0),
                            pos2(text_rect.left() + x1, top + y1),
                        ),
                        2.0,
                        theme.selection,
                    );
                }
            }
        }

        if view.find_open && !view.find_query.is_empty() {
            for (idx, (start, end)) in view.find_matches.iter().enumerate() {
                if start.line != line {
                    continue;
                }
                let from = start.col;
                let to = if end.line == line {
                    end.col
                } else {
                    chars.len()
                };
                let color = if idx == view.find_index {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 90)
                } else {
                    Color32::from_rgba_unmultiplied(0x00, 0x7a, 0xff, 32)
                };
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, from, to) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(text_rect.left() + x0, top + y0),
                            pos2(text_rect.left() + x1, top + y1),
                        ),
                        2.0,
                        color,
                    );
                }
            }
        }
        for (pline, pcol, perr) in &style.problems {
            if pline.saturating_sub(1) != line {
                continue;
            }
            let from = pcol.saturating_sub(1).min(chars.len());
            let to = (from + 12).min(chars.len()).max(from);
            let color = if *perr { theme.red } else { theme.yellow };
            for (x0, x1, _y0, y1) in range_rows(&galley, &chars, from, to) {
                let y = top + y1 - 2.0;
                painter.line_segment(
                    [
                        pos2(text_rect.left() + x0, y),
                        pos2(text_rect.left() + x1, y),
                    ],
                    Stroke::new(1.5, color),
                );
            }
        }

        if let Some((a, b)) = brackets {
            for p in [a, b] {
                if p.line != line {
                    continue;
                }
                for (x0, x1, y0, y1) in range_rows(&galley, &chars, p.col, p.col + 1) {
                    let r = Rect::from_min_max(
                        pos2(text_rect.left() + x0 - 1.0, top + y0),
                        pos2(text_rect.left() + x1 + 1.0, top + y1),
                    );
                    painter.rect_filled(r, 2.0, theme.selection);
                    painter.rect_stroke(
                        r,
                        2.0,
                        Stroke::new(1.0, theme.accent.gamma_multiply(0.55)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }

        text_painter.galley(pos2(text_rect.left(), top), galley.clone(), theme.text);

        if style.whitespace != WhitespaceMode::Off && chars.len() <= 4000 {
            let range = match style.whitespace {
                WhitespaceMode::All => Some(None),
                WhitespaceMode::Selection => {
                    selection_range(selection, line, chars.len()).map(Some)
                }
                WhitespaceMode::Off => None,
            };
            if let Some(range) = range {
                let color = theme.text_faint.gamma_multiply(0.55);
                for (col, mark) in whitespace_marks(&chars, 4, range) {
                    let r = galley.pos_from_cursor(egui::text::CCursor::new(col));
                    paint_whitespace_mark(
                        &text_painter,
                        text_rect.left() + r.min.x,
                        top + r.min.y,
                        char_w,
                        r.height().max(row_h),
                        mark,
                        color,
                    );
                }
            }
        }

        if focused && caret.line == line {
            let blink = caret_visible(now, view.last_input);
            if blink {
                let map = char_map(&chars, 4);
                let idx = map[caret.col.min(chars.len())];
                let r = galley.pos_from_cursor(egui::text::CCursor {
                    index: idx.into(),
                    prefer_next_row: view.wrap_affinity,
                });
                text_painter.rect_filled(
                    Rect::from_min_size(
                        pos2(text_rect.left() + r.min.x, top + r.min.y + 1.0),
                        vec2(r.width().max(1.6), r.height() - 2.0),
                    ),
                    1.0,
                    theme.accent,
                );
            }
        }

        if style.line_numbers {
            let is_current = line == caret.line;
            let color = if is_current {
                theme.text_dim
            } else {
                theme.text_faint
            };
            let nf = theme::mono_font(style.font_size - 1.0);
            let galley = painter.layout_no_wrap((line + 1).to_string(), nf, color);
            let pos = pos2(
                text_rect.left() - 10.0 - galley.size().x,
                top + (row_h - galley.size().y) * 0.5,
            );
            painter
                .with_clip_rect(Rect::from_min_max(
                    rect.min,
                    pos2(text_rect.left(), rect.bottom()),
                ))
                .galley(pos, galley, color);
        }
    }

    // Extra carets on the wrapped geometry. Their selections are painted
    // before the text of each line, above in the same loop.
    for (_start, end) in buffer.extras.iter().copied() {
        if view.folds.hidden(end.line) {
            continue;
        }
        if !(focused && caret_visible(now, view.last_input)) {
            continue;
        }
        let galley = line_galley(
            ui.ctx(),
            buffer,
            spans,
            end.line,
            theme,
            font,
            row_h,
            wrap_w,
            char_w,
        );
        let chars = buffer.line_chars(end.line);
        let map = char_map(&chars, 4);
        let idx = map[end.col.min(chars.len())];
        let r = galley.pos_from_cursor(egui::text::CCursor {
            index: idx.into(),
            prefer_next_row: view.wrap_affinity,
        });
        text_painter.rect_filled(
            Rect::from_min_size(
                pos2(text_rect.left() + r.min.x, top_of(end.line) + r.min.y + 1.0),
                vec2(r.width().max(1.6), r.height() - 2.0),
            ),
            1.0,
            theme.accent,
        );
    }

    // Rainbow brackets over the token colours, on the wrapped geometry.
    for line in first..last {
        if !style.rainbow {
            break;
        }
        if view.folds.hidden(line) {
            continue;
        }
        let chars = buffer.line_chars(line);
        if chars.len() > 2000 {
            continue;
        }
        let (marks, _) = scan_brackets(&chars, view.depth_at(line));
        if marks.is_empty() {
            continue;
        }
        let galley = line_galley(
            ui.ctx(),
            buffer,
            spans,
            line,
            theme,
            font,
            row_h,
            wrap_w,
            char_w,
        );
        let map = char_map(&chars, 4);
        let top = top_of(line);
        for (col, depth) in marks {
            let idx = map.get(col).copied().unwrap_or(0);
            let r = galley.pos_from_cursor(egui::text::CCursor::new(idx));
            let color = bracket_color(theme, depth);
            let glyph = text_painter.layout_no_wrap(chars[col].to_string(), font.clone(), color);
            text_painter.galley(
                pos2(text_rect.left() + r.min.x, top + r.min.y),
                glyph,
                color,
            );
        }
    }

    // Sticky scopes pinned to the top of the pane.
    let sticky_line = wrap.line_at(view.scroll_y);
    let sticky_clipped = view.scroll_y
        > wrap
            .tops
            .get(sticky_line)
            .copied()
            .unwrap_or(0.0)
            + 0.5;
    let sticky = sticky_scopes(
        &view.folds,
        sticky_line,
        sticky_clipped,
        style.sticky,
    );
    if !sticky.is_empty() {
        let band = Rect::from_min_max(
            pos2(rect.left(), text_rect.top()),
            pos2(rect.right(), text_rect.top() + sticky.len() as f32 * row_h),
        );
        painter.rect_filled(band, 0.0, sticky_fill(theme));
        for (row, line) in sticky.iter().enumerate() {
            let y = text_rect.top() + row as f32 * row_h;
            let row_rect = Rect::from_min_max(
                pos2(text_rect.left(), y),
                pos2(text_rect.right(), y + row_h),
            );
            if !buffer.line(*line).is_empty() {
                let indent = indent_of(buffer.line(*line)) as f32 * char_w;
                let galley = line_galley(
                    ui.ctx(),
                    buffer,
                    spans,
                    *line,
                    theme,
                    font,
                    row_h,
                    wrap_w,
                    char_w,
                );
                painter.with_clip_rect(row_rect).galley(
                    pos2(text_rect.left() + indent, y),
                    galley,
                    theme.text,
                );
            }
        }
        painter.line_segment(
            [band.left_bottom(), band.right_bottom()],
            Stroke::new(1.0, theme.border_soft),
        );
    }

    if style.show_indents {
        let guide = theme.border_soft;
        let step = view.indent_step(style, buffer);
        for (line, height) in (first..last).zip(wrap.heights.iter().skip(first)) {
            let chars = buffer.line_chars(line);
            let lead = chars
                .iter()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count();
            let map = char_map(&chars, 4);
            let width = map[lead];
            let top = top_of(line);
            let mut col = 0;
            while col + step <= width {
                let x = text_rect.left() + col as f32 * char_w + 0.5;
                painter.line_segment(
                    [pos2(x, top + 2.0), pos2(x, top + height - 2.0)],
                    Stroke::new(1.0, guide),
                );
                col += step;
            }
        }
    }
}

/// The folded line whose `⋯ N lines` pill sits under the pointer, if any.
#[allow(clippy::too_many_arguments)]
fn fold_pill_at(
    ui: &Ui,
    p: egui::Pos2,
    text_rect: Rect,
    view: &ViewState,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    theme: &Theme,
    font: &FontId,
    row_h: f32,
    char_w: f32,
    wrap: Option<&WrapLayout>,
    wrap_w: f32,
) -> Option<usize> {
    let line = match wrap {
        Some(w) => {
            let line = w.line_at(p.y - text_rect.top() + view.scroll_y);
            view.folds.hiding_fold(line).unwrap_or(line)
        }
        None => {
            let row = ((p.y - text_rect.top() + view.scroll_y) / row_h)
                .floor()
                .max(0.0) as usize;
            view.folds.line_at_row(row)
        }
    };
    if !view.folds.is_folded(line) {
        return None;
    }
    let end = match wrap {
        Some(w) => {
            let top = text_rect.top() + w.tops.get(line).copied().unwrap_or(0.0) - view.scroll_y;
            let galley = line_galley(
                ui.ctx(),
                buffer,
                spans,
                line,
                theme,
                font,
                row_h,
                wrap_w,
                char_w,
            );
            pos2(text_rect.left() + galley.size().x, top)
        }
        None => {
            let chars = buffer.line_chars(line);
            let map = char_map(&chars, 4);
            let top = text_rect.top() + view.folds.row_of(line) as f32 * row_h - view.scroll_y;
            pos2(
                text_rect.left() + map[chars.len()] as f32 * char_w - view.scroll_x,
                top,
            )
        }
    };
    let size = fold_pill_size(ui.painter(), view.folds.hidden_count(line), font.size);
    fold_pill_rect(end, row_h, size).contains(p).then_some(line)
}

#[allow(clippy::too_many_arguments)]
fn hit_test(
    ui: &Ui,
    pointer: egui::Pos2,
    text_rect: Rect,
    view: &ViewState,
    buffer: &Buffer,
    spans: &[Vec<Span>],
    theme: &Theme,
    font: &FontId,
    row_h: f32,
    char_w: f32,
    wrap: Option<&WrapLayout>,
    wrap_w: f32,
) -> Pos {
    let local_y = pointer.y - text_rect.top() + view.scroll_y;
    let line = match wrap {
        Some(w) => {
            let line = w.line_at(local_y);
            view.folds.hiding_fold(line).unwrap_or(line)
        }
        None => {
            let row = (local_y / row_h).floor().max(0.0) as usize;
            view.folds.line_at_row(row)
        }
    }
    .min(buffer.line_count().saturating_sub(1));
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    if let Some(w) = wrap {
        let galley = line_galley(
            ui.ctx(),
            buffer,
            spans,
            line,
            theme,
            font,
            row_h,
            wrap_w,
            char_w,
        );
        let local = egui::vec2(
            pointer.x - text_rect.left(),
            local_y - w.tops.get(line).copied().unwrap_or(0.0),
        );
        let target: usize = galley.cursor_from_pos(local).index.into();
        let mut best = 0usize;
        for (i, &m) in map.iter().enumerate().take(chars.len() + 1) {
            if m <= target {
                best = i;
            }
        }
        return Pos::new(line, best);
    }
    let target = ((pointer.x - text_rect.left() + view.scroll_x) / char_w).max(0.0);
    let mut best = 0usize;
    for (i, &m) in map.iter().enumerate().take(chars.len() + 1) {
        if m as f32 <= target + 0.5 {
            best = i;
        }
    }
    Pos::new(line, best)
}

/// Ctrl+D / Add Next Occurrence: select the word under the caret, then step to
/// its next occurrence each time it is called again.
pub(crate) fn select_next_occurrence(buffer: &mut Buffer) {
    let selected = buffer.selection().map(|(a, b)| {
        if (a.line, a.col) <= (b.line, b.col) {
            (a, b)
        } else {
            (b, a)
        }
    });
    match selected {
        Some((start, end)) if start != end => {
            let text = buffer.selected_text();
            if let Some(found) = buffer
                .find_after(&text, end)
                .or_else(|| buffer.find_after(&text, Pos::new(0, 0)))
            {
                buffer.anchor = Some(found);
                buffer.cursor = Pos::new(found.line, found.col + text.chars().count());
            }
        }
        _ => {
            let chars = buffer.line_chars(buffer.cursor.line);
            let mut a = buffer.cursor.col.min(chars.len());
            let mut b = a;
            while a > 0 && crate::util::is_word_char(chars[a - 1]) {
                a -= 1;
            }
            while b < chars.len() && crate::util::is_word_char(chars[b]) {
                b += 1;
            }
            if a == b {
                // Between words: take the one the caret just left, as VS Code does.
                let mut end = a;
                while end > 0 && !crate::util::is_word_char(chars[end - 1]) {
                    end -= 1;
                }
                let mut start = end;
                while start > 0 && crate::util::is_word_char(chars[start - 1]) {
                    start -= 1;
                }
                if start == end {
                    return;
                }
                a = start;
                b = end;
            }
            buffer.set_cursor(Pos::new(buffer.cursor.line, a), false);
            buffer.anchor = Some(Pos::new(buffer.cursor.line, a));
            buffer.cursor = Pos::new(buffer.cursor.line, b);
        }
    }
}

/// One row of vertical movement: with word wrap on, an arrow walks the rows
/// the line is painted as, the way the mouse hit test picks a column. Without
/// wrap it is the neighbouring line at the same column.
fn vertical_move(
    buffer: &mut Buffer,
    view: &mut ViewState,
    wrap: Option<&WrapRows>,
    down: bool,
    extend: bool,
) {
    if let Some(rows) = wrap {
        wrapped_move(buffer, view, rows, down, extend);
        return;
    }
    let line = buffer.cursor.line;
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let caret = map
        .get(buffer.cursor.col.min(chars.len()))
        .copied()
        .unwrap_or(0) as f32;
    let goal = *view.caret_goal.get_or_insert(caret);
    // The next line that is actually on screen, at the same column.
    let Some(line) = visible_line(buffer, view, line, down) else {
        // No line that way: keep the caret where it is but remember the column.
        return;
    };
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let exp_len = map.last().copied().unwrap_or(0) as f32;
    let col = col_of_exp(&map, goal.max(0.0).min(exp_len));
    buffer.set_cursor(Pos::new(line, col), extend);
}

/// Word-wrapped vertical movement. The caret's row and its offset inside that
/// row come from the line's own galley, so a line that breaks at a word lands
/// the arrow on the row below it instead of a fixed character count further
/// on. Leaving a line lands on its last row going up and its first row going
/// down, as VS Code does, and the offset is remembered in points so passing
/// through short lines does not pull the caret left.
fn wrapped_move(
    buffer: &mut Buffer,
    view: &mut ViewState,
    rows: &WrapRows,
    down: bool,
    extend: bool,
) {
    let line = buffer.cursor.line;
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let galley = rows.galley(&chars);
    let caret = map
        .get(buffer.cursor.col.min(chars.len()))
        .copied()
        .unwrap_or(0);
    let (row, x) = caret_row(&galley, caret, view.wrap_affinity);
    let goal = *view.caret_goal.get_or_insert(x);

    let step = if down { 1 } else { -1 };
    let target = row as isize + step;
    if target >= 0 && (target as usize) < galley.rows.len().max(1) {
        let target = target as usize;
        let exp = col_in_row(&galley, target, goal);
        // Landing on the very start of a row puts the caret on the lower side
        // of the wrap break, so the next Down steps off that row again.
        view.wrap_affinity = exp == row_start(&galley, target);
        buffer.set_cursor(Pos::new(line, col_of_exp(&map, exp as f32)), extend);
        return;
    }

    let Some(line) = visible_line(buffer, view, line, down) else {
        return;
    };
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let galley = rows.galley(&chars);
    let row = if down {
        0
    } else {
        galley.rows.len().saturating_sub(1)
    };
    let exp = col_in_row(&galley, row, goal);
    view.wrap_affinity = exp == row_start(&galley, row);
    buffer.set_cursor(Pos::new(line, col_of_exp(&map, exp as f32)), extend);
}

/// The next line on screen in that direction, skipping folded ones.
fn visible_line(buffer: &Buffer, view: &ViewState, line: usize, down: bool) -> Option<usize> {
    let step = if down { 1 } else { -1 };
    let mut next = line as isize + step;
    while next >= 0 && (next as usize) < buffer.line_count() {
        if !view.folds.hidden(next as usize) {
            return Some(next as usize);
        }
        next += step;
    }
    None
}

/// The visual row a caret column sits on, and the x it holds inside that row.
/// `prefer_next_row` decides which row a caret exactly on a wrap break belongs
/// to, matching the way it is painted.
fn caret_row(galley: &egui::Galley, col: usize, prefer_next_row: bool) -> (usize, f32) {
    let cursor = egui::text::CCursor {
        index: col.into(),
        prefer_next_row,
    };
    let rect = galley.pos_from_cursor(cursor);
    let row = galley
        .rows
        .iter()
        .position(|row| rect.center().y <= row.max_y())
        .unwrap_or(galley.rows.len().saturating_sub(1));
    let offset = galley.rows.get(row).map(|r| r.pos.x).unwrap_or(0.0);
    (row, (rect.min.x - offset).max(0.0))
}

/// The first column of one visual row.
fn row_start(galley: &egui::Galley, row: usize) -> usize {
    galley
        .rows
        .iter()
        .take(row)
        .map(|r| usize::from(r.char_count_including_newline()))
        .sum()
}

/// The column `x` points at inside one visual row.
fn col_in_row(galley: &egui::Galley, row: usize, x: f32) -> usize {
    let Some(placed) = galley.rows.get(row) else {
        return 0;
    };
    let y = (placed.min_y() + placed.max_y()) * 0.5;
    let cursor = galley.cursor_from_pos(vec2(x + placed.pos.x, y));
    cursor.index.into()
}

/// Home and End inside a wrapped line walk the visual rows first: the edge of
/// the row the caret is on, then the edge of the line. `None` means the caller
/// should use the plain line-start/line-end move.
fn row_edge(buffer: &Buffer, rows: &WrapRows, home: bool, prefer_next_row: bool) -> Option<usize> {
    let line = buffer.cursor.line;
    let chars = buffer.line_chars(line);
    let map = char_map(&chars, 4);
    let galley = rows.galley(&chars);
    if galley.rows.len() < 2 {
        return None;
    }
    let caret = map
        .get(buffer.cursor.col.min(chars.len()))
        .copied()
        .unwrap_or(0);
    let (row, _) = caret_row(&galley, caret, prefer_next_row);
    let last = galley.rows.len() - 1;
    let col = if home {
        if row == 0 {
            return None;
        }
        let exp = col_in_row(&galley, row, 0.0);
        if caret <= exp {
            // Already at this row's start: go on to the line's own start.
            chars
                .iter()
                .take_while(|c| **c == ' ' || **c == '\t')
                .count()
        } else {
            col_of_exp(&map, exp as f32)
        }
    } else {
        if row == last {
            return None;
        }
        col_of_exp(&map, col_in_row(&galley, row, f32::INFINITY) as f32)
    };
    Some(col)
}

/// The character column whose cell is at most `target`, in expanded cells.
fn col_of_exp(map: &[usize], target: f32) -> usize {
    let mut best = 0usize;
    for (i, &m) in map.iter().enumerate() {
        if m as f32 <= target + 0.5 {
            best = i;
        }
    }
    best
}

/// VS Code's caret cadence: solid for half a second after any input, then a
/// steady blink. A stale `last_input` (nothing typed yet) keeps it solid.
fn caret_visible(now: f64, last_input: f64) -> bool {
    const HOLD: f64 = 0.5;
    const HALF: f64 = 0.53;
    if last_input < 0.0 {
        return true;
    }
    let since = (now - last_input).max(0.0);
    since < HOLD || ((since - HOLD) % (HALF * 2.0)) < HALF
}

/// Seconds until the caret changes visibility, so the blink animates even when
/// nothing else would wake the app for a repaint.
fn caret_hold(now: f64, last_input: f64) -> f64 {
    const HOLD: f64 = 0.5;
    const HALF: f64 = 0.53;
    if last_input < 0.0 {
        return HOLD;
    }
    let since = (now - last_input).max(0.0);
    if since < HOLD {
        return HOLD - since;
    }
    let phase = (since - HOLD) % (HALF * 2.0);
    if phase < HALF {
        HALF - phase
    } else {
        HALF * 2.0 - phase
    }
}

/// The word-wrapped rows a line is painted as, laid out in the editor font so
/// the keys land where the eye sees them. Painting, hit-testing and the arrows
/// all go through this, which is what keeps them agreeing at a word break.
#[derive(Clone)]
struct WrapRows {
    ctx: egui::Context,
    font: FontId,
    row_h: f32,
    width: f32,
    char_w: f32,
}

impl WrapRows {
    fn galley(&self, chars: &[char]) -> std::sync::Arc<egui::Galley> {
        let text = expand_tabs(chars, 4);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = self.width;
        job.first_row_min_height = self.row_h;
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id: self.font.clone(),
                color: Color32::WHITE,
                line_height: Some(self.row_h),
                ..Default::default()
            },
        );
        finish_job(&self.ctx, job, wrap_indent(chars, self.char_w, self.width))
    }
}

/// How the editor is drawn this frame: key handling needs the row height for
/// paging and the wrapped rows to know where the visual lines break.
#[derive(Clone)]
struct KeyMetrics {
    view_h: f32,
    row_h: f32,
    wrap: Option<WrapRows>,
}

fn handle_keys(
    ui: &Ui,
    buffer: &mut Buffer,
    view: &mut ViewState,
    out: &mut EditorOutput,
    metrics: KeyMetrics,
) {
    let KeyMetrics {
        view_h,
        row_h,
        wrap,
    } = metrics;
    let events = ui.input(|i| i.events.clone());
    let page = ((view_h / row_h) as usize).saturating_sub(1).max(1);
    let mut touched = false;
    for ev in events {
        // While a snippet is being filled in, keep the text as it was so the
        // edit this event makes can carry the snippet's Tab stops along.
        let snippet_before = view.snippet.as_ref().map(|_| buffer.text());
        match ev {
            Event::Text(text) => {
                if !text.is_empty() {
                    view.snippet_picker = None;
                    view.drop_goal();
                    if buffer.has_box_sel() {
                        buffer.box_insert(&text);
                    } else if buffer.multi() {
                        buffer.insert_all(&text);
                    } else {
                        let mut handled = false;
                        if view.auto_close && text.chars().count() == 1 {
                            handled = buffer.auto_pair(text.chars().next().unwrap_or(' '));
                        }
                        if !handled {
                            buffer.insert_text(&text);
                        }
                    }
                    touched = true;
                }
            }
            Event::Paste(text) => {
                view.snippet_picker = None;
                view.drop_goal();
                if buffer.has_box_sel() {
                    buffer.box_insert(&text);
                } else if buffer.multi() {
                    buffer.insert_all(&text);
                } else {
                    buffer.insert_text(&text);
                }
                touched = true;
            }
            // egui-winit turns Ctrl+C / Ctrl+X into these events and drops the
            // key press, so the clipboard only reaches the editor here.
            Event::Copy => {
                if let Some(text) = copy_selection(buffer) {
                    ui.ctx().copy_text(text);
                }
            }
            Event::Cut => {
                if let Some(text) = cut_selection(buffer) {
                    ui.ctx().copy_text(text);
                    touched = true;
                }
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let cmd = modifiers.command;
                let shift = modifiers.shift;
                let alt = modifiers.alt;
                // Only a plain Up/Down keeps aiming at a column; every other
                // key either moves horizontally or changes the text.
                if !matches!(key, Key::ArrowUp | Key::ArrowDown) || cmd || alt {
                    view.drop_goal();
                }
                // Any plain movement drops back to a single caret, as VS Code
                // does; Ctrl+Alt+arrows are how you stack more of them.
                if buffer.multi()
                    && !(cmd && alt)
                    && matches!(
                        key,
                        Key::ArrowLeft
                            | Key::ArrowRight
                            | Key::ArrowUp
                            | Key::ArrowDown
                            | Key::Home
                            | Key::End
                            | Key::PageUp
                            | Key::PageDown
                    )
                {
                    buffer.clear_extras();
                }
                match key {
                    Key::ArrowDown if view.snippet_picker.is_some() => {
                        if let Some(picker) = view.snippet_picker.as_mut() {
                            picker.cycle(true);
                        }
                        touched = true;
                    }
                    Key::ArrowUp if view.snippet_picker.is_some() => {
                        if let Some(picker) = view.snippet_picker.as_mut() {
                            picker.cycle(false);
                        }
                        touched = true;
                    }
                    Key::Enter | Key::Tab if view.snippet_picker.is_some() && !shift => {
                        accept_snippet_picker(buffer, view);
                        touched = true;
                    }
                    Key::Escape if view.snippet_picker.is_some() => {
                        view.snippet_picker = None;
                        touched = true;
                    }
                    Key::Tab if view.snippet.is_some() => {
                        if shift {
                            if let Some(session) = view.snippet.as_mut() {
                                if session.retreat() {
                                    select_snippet_stop(buffer, session);
                                }
                            }
                        } else {
                            let moved = if let Some(session) = view.snippet.as_mut() {
                                if session.advance() {
                                    select_snippet_stop(buffer, session);
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            };
                            if !moved {
                                // Tab on the final stop leaves snippet mode.
                                view.snippet = None;
                                buffer.anchor = None;
                            }
                        }
                        touched = true;
                    }
                    Key::Escape if view.snippet.is_some() => {
                        view.snippet = None;
                        buffer.anchor = None;
                        touched = true;
                    }
                    Key::ArrowUp if cmd && alt => {
                        buffer.add_caret_line(false);
                        touched = true;
                    }
                    Key::ArrowDown if cmd && alt => {
                        buffer.add_caret_line(true);
                        touched = true;
                    }
                    Key::Escape if buffer.has_box_sel() => {
                        buffer.clear_box_sel();
                        touched = true;
                    }
                    Key::Escape if buffer.multi() => {
                        buffer.clear_extras();
                        touched = true;
                    }
                    Key::Enter if buffer.has_box_sel() => {
                        buffer.box_insert("\n");
                        touched = true;
                    }
                    Key::Enter if cmd && shift => {
                        buffer.insert_line_above();
                        touched = true;
                    }
                    Key::Enter if cmd => {
                        buffer.insert_line_below();
                        touched = true;
                    }
                    Key::Enter => {
                        if buffer.multi() {
                            buffer.insert_all("\n");
                        } else {
                            buffer.newline();
                        }
                        touched = true;
                    }
                    Key::Backspace if buffer.has_box_sel() => {
                        buffer.box_delete();
                        touched = true;
                    }
                    Key::Backspace if cmd => {
                        buffer.delete_word_back();
                        touched = true;
                    }
                    Key::Backspace => {
                        if buffer.multi() {
                            buffer.backspace_all();
                        } else {
                            buffer.backspace();
                        }
                        touched = true;
                    }
                    Key::Delete if buffer.has_box_sel() => {
                        buffer.box_delete();
                        touched = true;
                    }
                    Key::Delete if cmd => {
                        buffer.delete_word_forward();
                        touched = true;
                    }
                    Key::Delete => {
                        if buffer.multi() {
                            buffer.delete_all();
                        } else {
                            buffer.delete_forward();
                        }
                        touched = true;
                    }
                    Key::Tab => {
                        if shift {
                            buffer.outdent();
                        } else if !tab_expand_snippet(buffer, view) {
                            buffer.indent();
                        }
                        touched = true;
                    }
                    // Alt+Left/Right is editor history, which the app owns.
                    Key::ArrowLeft if !alt => {
                        buffer.move_cursor(if cmd { Move::WordLeft } else { Move::Left }, shift);
                        touched = true;
                    }
                    Key::ArrowRight if !alt => {
                        buffer.move_cursor(if cmd { Move::WordRight } else { Move::Right }, shift);
                        touched = true;
                    }
                    Key::ArrowUp if cmd => {
                        // Ctrl+Up scrolls the view without moving the caret.
                        view.scroll_y = (view.scroll_y - row_h).max(0.0);
                    }
                    Key::ArrowDown if cmd => {
                        view.scroll_y += row_h;
                    }
                    Key::ArrowUp if alt && shift => {
                        buffer.duplicate_line_up();
                        touched = true;
                    }
                    Key::ArrowUp if alt => {
                        buffer.move_lines(false);
                        touched = true;
                    }
                    Key::ArrowUp => {
                        vertical_move(buffer, view, wrap.as_ref(), false, shift);
                        touched = true;
                    }
                    Key::ArrowDown if alt && shift => {
                        buffer.duplicate_line();
                        touched = true;
                    }
                    Key::ArrowDown if alt => {
                        buffer.move_lines(true);
                        touched = true;
                    }
                    Key::ArrowDown => {
                        vertical_move(buffer, view, wrap.as_ref(), true, shift);
                        touched = true;
                    }
                    Key::Home => {
                        if cmd {
                            buffer.move_cursor(Move::DocStart, shift);
                        } else if let Some(col) = wrap
                            .as_ref()
                            .and_then(|rows| row_edge(buffer, rows, true, view.wrap_affinity))
                        {
                            view.wrap_affinity = true;
                            buffer.set_cursor(Pos::new(buffer.cursor.line, col), shift);
                        } else {
                            view.wrap_affinity = false;
                            buffer.move_cursor(Move::Home, shift);
                        }
                        touched = true;
                    }
                    Key::End => {
                        if cmd {
                            buffer.move_cursor(Move::DocEnd, shift);
                        } else if let Some(col) = wrap
                            .as_ref()
                            .and_then(|rows| row_edge(buffer, rows, false, view.wrap_affinity))
                        {
                            view.wrap_affinity = false;
                            buffer.set_cursor(Pos::new(buffer.cursor.line, col), shift);
                        } else {
                            view.wrap_affinity = false;
                            buffer.move_cursor(Move::End, shift);
                        }
                        touched = true;
                    }
                    Key::PageUp | Key::PageDown => {
                        // Wrapped text pages by painted rows, so a long
                        // paragraph scrolls one screen the way plain text does.
                        let down = key == Key::PageDown;
                        match &wrap {
                            Some(rows) => {
                                for _ in 0..page {
                                    wrapped_move(buffer, view, rows, down, shift);
                                }
                            }
                            None => buffer.move_cursor(
                                if down {
                                    Move::PageDown(page)
                                } else {
                                    Move::PageUp(page)
                                },
                                shift,
                            ),
                        }
                        touched = true;
                    }
                    Key::F3 => {
                        if step_find(buffer, view, if shift { -1 } else { 1 }) {
                            reveal_match(view, row_h, view_h);
                            touched = true;
                        }
                    }
                    Key::A if cmd => {
                        buffer.select_all();
                        touched = true;
                    }
                    Key::C if cmd => {
                        if let Some(text) = copy_selection(buffer) {
                            ui.ctx().copy_text(text);
                        }
                    }
                    Key::X if cmd => {
                        if let Some(text) = cut_selection(buffer) {
                            ui.ctx().copy_text(text);
                            touched = true;
                        }
                    }
                    Key::Z if cmd => {
                        if shift {
                            buffer.redo();
                        } else {
                            buffer.undo();
                        }
                        touched = true;
                    }
                    Key::Y if cmd => {
                        buffer.redo();
                        touched = true;
                    }
                    Key::F if cmd => {
                        view.open_find(buffer, false);
                    }
                    Key::Slash if cmd => {
                        buffer.toggle_comment();
                        touched = true;
                    }
                    Key::OpenBracket if cmd && shift => {
                        view.folds.fold_here(buffer.cursor.line);
                        touched = true;
                    }
                    Key::CloseBracket if cmd && shift => {
                        view.folds.unfold_here(buffer.cursor.line);
                        touched = true;
                    }
                    Key::OpenBracket if cmd => {
                        buffer.outdent();
                        touched = true;
                    }
                    Key::CloseBracket if cmd => {
                        buffer.indent();
                        touched = true;
                    }
                    Key::Backslash if cmd && shift => {
                        if let Some((other, _)) =
                            bracket_pair(buffer, buffer.cursor.line, buffer.cursor.col)
                        {
                            buffer.set_cursor(other, false);
                            touched = true;
                        }
                    }
                    Key::L if cmd && !shift => {
                        buffer.select_line();
                        touched = true;
                    }
                    Key::D if cmd && shift => {
                        buffer.duplicate_line();
                        touched = true;
                    }
                    Key::D if cmd => {
                        if buffer.selection().is_none() {
                            buffer.select_word();
                        } else {
                            buffer.add_next_occurrence();
                        }
                        touched = true;
                    }
                    Key::L if cmd && shift => {
                        if buffer.selection().is_none() {
                            buffer.select_word();
                        }
                        while buffer.add_next_occurrence() {}
                        touched = true;
                    }
                    Key::U if cmd && !shift => {
                        buffer.pop_extra();
                        touched = true;
                    }
                    Key::K if cmd && shift => {
                        buffer.delete_line();
                        touched = true;
                    }
                    Key::H if cmd => {
                        view.open_find(buffer, true);
                    }
                    Key::Equals | Key::Plus if cmd => {
                        out.zoom += 0.5;
                    }
                    Key::Minus if cmd => {
                        out.zoom -= 0.5;
                    }
                    Key::Num0 if cmd => {
                        out.zoom = -1000.0;
                    }
                    Key::Escape => {
                        if view.find_open {
                            view.close_find();
                        } else {
                            buffer.anchor = None;
                        }
                        touched = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if let Some(before) = snippet_before {
            sync_snippet_after(buffer, view, &before);
        }
    }
    if touched {
        view.last_input = ui.input(|i| i.time);
    }
}

/// The text a Copy takes: the column selection, every caret's selection (one
/// per line), or the primary selection. A lone caret has nothing selected and
/// copies nothing.
pub fn copy_selection(buffer: &Buffer) -> Option<String> {
    if buffer.has_box_sel() {
        let text = buffer.box_text();
        return (!text.is_empty()).then_some(text);
    }
    if buffer.multi() {
        let parts: Vec<String> = buffer
            .all_ranges()
            .iter()
            .filter(|(start, end)| start != end)
            .map(|(start, end)| range_text(buffer, *start, *end))
            .collect();
        return (!parts.is_empty()).then(|| parts.join("\n"));
    }
    if buffer.has_selection() {
        let text = buffer.selected_text();
        return (!text.is_empty()).then_some(text);
    }
    None
}

/// Cut: the text Copy would take, then removed from the document in one step.
pub fn cut_selection(buffer: &mut Buffer) -> Option<String> {
    let text = copy_selection(buffer)?;
    if buffer.has_box_sel() {
        buffer.box_delete();
    } else if buffer.multi() {
        buffer.insert_all("");
    } else {
        buffer.delete_selection();
    }
    Some(text)
}

/// The document text between two ordered positions. With no selection at all
/// a lone caret gets nothing, which is what keeps Ctrl+C from silently copying
/// the line the caret sits on.
fn range_text(buffer: &Buffer, start: Pos, end: Pos) -> String {
    if start.line == end.line {
        return buffer
            .line(start.line)
            .chars()
            .skip(start.col)
            .take(end.col.saturating_sub(start.col))
            .collect();
    }
    let mut out: String = buffer.line(start.line).chars().skip(start.col).collect();
    out.push('\n');
    for line in start.line + 1..end.line {
        out.push_str(buffer.line(line));
        out.push('\n');
    }
    out.extend(buffer.line(end.line).chars().take(end.col));
    out
}

/// The identifier right before the caret, with where it starts on its line.
fn word_before_caret(buffer: &Buffer) -> (Pos, String) {
    let cursor = buffer.cursor;
    let chars = buffer.line_chars(cursor.line);
    let end = cursor.col.min(chars.len());
    let mut start = end;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let word: String = chars[start..end].iter().collect();
    (Pos::new(cursor.line, start), word)
}

/// Tab with no plain indentation to do: expand the snippet whose prefix was
/// just typed, or open the picker when more than one matches. False keeps the
/// usual indentation.
fn tab_expand_snippet(buffer: &mut Buffer, view: &mut ViewState) -> bool {
    if buffer.has_selection() || buffer.multi() || buffer.has_box_sel() {
        return false;
    }
    let cursor = buffer.cursor;
    let (start, word) = word_before_caret(buffer);
    if word.is_empty() {
        return false;
    }
    let all = crate::snippets::active_for(buffer.lang);
    let exact: Vec<crate::snippets::Snippet> =
        all.iter().filter(|s| s.prefix == word).cloned().collect();
    let candidates = if !exact.is_empty() {
        exact
    } else if word.chars().count() >= 2 {
        all.iter()
            .filter(|s| s.prefix.starts_with(&word))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    match candidates.len() {
        0 => false,
        1 => {
            expand_snippet(buffer, view, &candidates[0], start, cursor);
            true
        }
        _ => {
            view.snippet_picker = Some(crate::snippets::Picker {
                line: cursor.line,
                start: start.col,
                end: cursor.col,
                items: candidates,
                selected: 0,
            });
            true
        }
    }
}

/// Replace the text between `start` and `end` with `snippet`'s body, indented
/// to the line's leading whitespace, and land the caret on its first stop.
fn expand_snippet(
    buffer: &mut Buffer,
    view: &mut ViewState,
    snippet: &crate::snippets::Snippet,
    start: Pos,
    end: Pos,
) {
    let base = crate::snippets::flat_offset(buffer, start);
    let indent: String = buffer
        .line(start.line)
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let unit = buffer.indent_unit.clone();
    let expansion = crate::snippets::expand(&snippet.body, &indent, &unit);
    buffer.anchor = Some(start);
    buffer.cursor = end;
    buffer.insert_text(&expansion.text);
    let stops = expansion
        .stops
        .iter()
        .map(|(s, e)| (base + s, base + e))
        .collect();
    let session = crate::snippets::Session::new(snippet.prefix.clone(), stops);
    select_snippet_stop(buffer, &session);
    view.snippet = Some(session);
    view.snippet_picker = None;
}

/// Put the caret (and the selection) on the session's current placeholder so
/// typing replaces its default text.
fn select_snippet_stop(buffer: &mut Buffer, session: &crate::snippets::Session) {
    let (s, e) = session.active();
    let sp = crate::snippets::pos_of_offset(buffer, s);
    let ep = crate::snippets::pos_of_offset(buffer, e);
    buffer.cursor = ep;
    buffer.anchor = if sp == ep { None } else { Some(sp) };
}

fn accept_snippet_picker(buffer: &mut Buffer, view: &mut ViewState) {
    let Some(picker) = view.snippet_picker.take() else {
        return;
    };
    if buffer.cursor != Pos::new(picker.line, picker.end) {
        return;
    }
    let Some(item) = picker.chosen().cloned() else {
        return;
    };
    expand_snippet(
        buffer,
        view,
        &item,
        Pos::new(picker.line, picker.start),
        Pos::new(picker.line, picker.end),
    );
}

/// Follow an edit the key handler just made so the snippet's stops stay on
/// their text, and leave snippet mode once the caret wanders off its stop.
fn sync_snippet_after(buffer: &Buffer, view: &mut ViewState, before: &str) {
    if let Some(session) = view.snippet.as_mut() {
        let after = buffer.text();
        if after != before {
            let (at, del, ins) = crate::snippets::diff(before, &after);
            session.apply_edit(at, del, ins);
        }
    }
    sync_snippet_state(buffer, view);
}

fn sync_snippet_state(buffer: &Buffer, view: &mut ViewState) {
    if let Some(picker) = &view.snippet_picker {
        if buffer.cursor != Pos::new(picker.line, picker.end) {
            view.snippet_picker = None;
        }
    }
    let keep = match &view.snippet {
        Some(session) => {
            let cur = crate::snippets::flat_offset(buffer, buffer.cursor);
            let anchor = buffer
                .anchor
                .map(|a| crate::snippets::flat_offset(buffer, a));
            session.contains(cur, anchor)
        }
        None => true,
    };
    if !keep {
        view.snippet = None;
    }
}

/// The small list of matching snippets shown under the caret when a typed
/// prefix is ambiguous.
#[allow(clippy::too_many_arguments)]
fn snippet_picker_popup(
    ui: &Ui,
    buffer: &mut Buffer,
    view: &mut ViewState,
    theme: &Theme,
    text_rect: Rect,
    char_w: f32,
    row_h: f32,
    wrap: Option<&WrapLayout>,
) {
    let Some(mut picker) = view.snippet_picker.clone() else {
        return;
    };
    if picker.items.is_empty() {
        return;
    }
    let cursor = buffer.cursor;
    let y = match wrap {
        Some(w) => {
            let top = w.tops.get(cursor.line).copied().unwrap_or(0.0);
            text_rect.top() + top + row_h - view.scroll_y
        }
        None => {
            text_rect.top() + (view.folds.row_of(cursor.line) + 1) as f32 * row_h - view.scroll_y
        }
    };
    let x = text_rect.left() + (cursor.col as f32 * char_w - view.scroll_x).max(0.0);
    let x = x.clamp(
        text_rect.left(),
        (text_rect.right() - 280.0).max(text_rect.left()),
    );
    let y = y.clamp(
        text_rect.top(),
        (text_rect.bottom() - 30.0).max(text_rect.top()),
    );
    let mut accept = false;
    egui::Area::new(egui::Id::unique("snippet-picker"))
        .order(crate::ui::MODAL_ORDER)
        .fixed_pos(pos2(x, y))
        .interactable(true)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(theme::space::RADIUS_S))
                .inner_margin(Margin::symmetric(4, 4))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(160),
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                    for (idx, item) in picker.items.iter().enumerate() {
                        let selected = idx == picker.selected;
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(248.0, 24.0), Sense::click());
                        let resp = crate::ui::pointer(resp);
                        if selected || resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(theme::space::RADIUS_S),
                                theme.surface_hi,
                            );
                        }
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect.shrink2(vec2(8.0, 2.0)))
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        child.label(
                            RichText::new(&item.prefix)
                                .monospace()
                                .size(11.5)
                                .color(if selected { theme.accent } else { theme.text }),
                        );
                        child.add_space(6.0);
                        let label = if item.description.is_empty() {
                            item.name.as_str()
                        } else {
                            item.description.as_str()
                        };
                        child.label(RichText::new(label).size(11.0).color(theme.text_faint));
                        if resp.clicked() {
                            picker.selected = idx;
                            accept = true;
                        }
                    }
                });
        });
    if accept {
        view.snippet_picker = Some(picker);
        accept_snippet_picker(buffer, view);
    }
}

fn find_word_boundary(line: &str, start: usize, end: usize) -> bool {
    let before_ok = start == 0
        || !line[..start]
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
    let after_ok = end >= line.len()
        || !line[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
    before_ok && after_ok
}

fn find_regex_line(
    line: &str,
    re: &regex_lite::Regex,
    whole_word: bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for m in re.find_iter(line) {
        if m.start() == m.end() || (whole_word && !find_word_boundary(line, m.start(), m.end())) {
            continue;
        }
        let start = line[..m.start()].chars().count();
        let end = line[..m.end()].chars().count();
        out.push((start, end));
    }
    out
}

fn find_matches(buffer: &Buffer, view: &mut ViewState) -> Vec<(Pos, Pos)> {
    if view.find_query.is_empty() {
        view.find_matches.clear();
        view.find_rev = buffer.rev;
        view.find_query_cache.clear();
        view.find_error = None;
        return Vec::new();
    }
    if view.find_rev != buffer.rev
        || view.find_query_cache != view.find_query
        || view.find_case_cache != view.find_case
        || view.find_whole_cache != view.find_whole_word
        || view.find_regex_cache != view.find_regex
        || view.find_scope_cache != view.find_scope
    {
        let mut matches = Vec::new();
        view.find_error = None;
        let regex = if view.find_regex {
            match regex_lite::RegexBuilder::new(&view.find_query)
                .case_insensitive(!view.find_case)
                .build()
            {
                Ok(re) => Some(re),
                Err(err) => {
                    view.find_error = Some(format!("Invalid pattern: {err}"));
                    None
                }
            }
        } else {
            None
        };
        if !view.find_regex || regex.is_some() {
            for (line, text) in buffer.lines.iter().enumerate() {
                let hits = if let Some(re) = &regex {
                    find_regex_line(text, re, view.find_whole_word)
                } else {
                    crate::fs_ops::find_in_line_opt(
                        text,
                        &view.find_query,
                        view.find_case,
                        view.find_whole_word,
                    )
                };
                for (start, end) in hits {
                    let found = (Pos::new(line, start), Pos::new(line, end));
                    if let Some((lo, hi)) = view.find_scope {
                        if found.0 < lo || found.1 > hi {
                            continue;
                        }
                    }
                    matches.push(found);
                }
            }
        }
        view.find_matches = matches;
        view.find_rev = buffer.rev;
        view.find_query_cache = view.find_query.clone();
        view.find_case_cache = view.find_case;
        view.find_whole_cache = view.find_whole_word;
        view.find_regex_cache = view.find_regex;
        view.find_scope_cache = view.find_scope;
        view.find_index = view
            .find_index
            .min(view.find_matches.len().saturating_sub(1));
    }
    view.find_matches.clone()
}

fn regex_expanded_replacement(view: &ViewState, matched: &str, replacement: &str) -> String {
    if !view.find_regex {
        return replacement.to_string();
    }
    let Ok(re) = regex_lite::RegexBuilder::new(&view.find_query)
        .case_insensitive(!view.find_case)
        .build()
    else {
        return replacement.to_string();
    };
    let Some(caps) = re.captures(matched) else {
        return replacement.to_string();
    };
    let mut out = String::new();
    caps.expand(replacement, &mut out);
    out
}

fn replace_find_matches(
    buffer: &mut Buffer,
    view: &ViewState,
    ranges: &[(Pos, Pos)],
    replacement: &str,
) {
    if !view.find_regex {
        buffer.replace_ranges(ranges, replacement);
        return;
    }
    for &(start, end) in ranges.iter().rev() {
        let line_text = buffer.line(start.line).to_string();
        let bstart = crate::util::byte_of_char(&line_text, start.col);
        let bend = crate::util::byte_of_char(&line_text, end.col);
        if bstart > bend || bend > line_text.len() {
            continue;
        }
        let matched = &line_text[bstart..bend];
        let expanded = regex_expanded_replacement(view, matched, replacement);
        buffer.replace_ranges(&[(start, end)], &expanded);
    }
}

/// Height of the Find/Replace input row.
const FIND_ROW_H: f32 = 28.0;
/// Square size of the inline toggles and the chevron/close buttons.
const FIND_SQUARE: f32 = 22.0;
/// Gap between compact 22px controls and inside the toggle cluster.
const FIND_GAP: f32 = 4.0;
/// Card padding and the widest the floating find card is allowed to grow.
const FIND_PAD: f32 = 8.0;
const FIND_CARD_W: f32 = 480.0;
/// Width reserved for the match counter ("12 of 240" / "No results").
const FIND_COUNT_W: f32 = 72.0;

/// Query to seed the Find field with: a single-line selection, otherwise the
/// word under the caret.
pub fn find_seed(buffer: &Buffer) -> Option<String> {
    if let Some((a, b)) = buffer.selection() {
        if a < b {
            let text = buffer.selected_text();
            if !text.is_empty() && !text.contains('\n') {
                return Some(text);
            }
        }
    }
    let chars = buffer.line_chars(buffer.cursor.line);
    let col = buffer.cursor.col.min(chars.len());
    let mut start = col;
    while start > 0 && crate::util::is_word_char(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col;
    while end < chars.len() && crate::util::is_word_char(chars[end]) {
        end += 1;
    }
    (start < end).then(|| chars[start..end].iter().collect())
}

/// The counter beside the Find field: empty for an empty query, `No results`
/// when nothing matched, otherwise `n of m` with the current match counted
/// from one.
pub fn find_count_text(query: &str, index: usize, total: usize) -> String {
    if query.is_empty() {
        return String::new();
    }
    if total == 0 {
        return "No results".to_string();
    }
    format!("{} of {}", index.min(total - 1) + 1, total)
}

/// Step the current match by `step`, wrapping at both ends, and select it in
/// the editor. Returns false when there is nothing to step through.
fn step_find(buffer: &mut Buffer, view: &mut ViewState, step: i32) -> bool {
    if view.find_matches.is_empty() {
        return false;
    }
    let n = view.find_matches.len() as i32;
    let next = ((view.find_index as i32 + step) % n + n) % n;
    view.find_index = next as usize;
    let (start, end) = view.find_matches[view.find_index];
    buffer.anchor = Some(start);
    buffer.cursor = end;
    true
}

/// Scroll the current match into view when it sits outside the visible rows.
fn reveal_match(view: &mut ViewState, row_h: f32, view_h: f32) {
    let Some(&(start, _)) = view.find_matches.get(view.find_index) else {
        return;
    };
    let y = start.line as f32 * row_h;
    if y < view.scroll_y || y + row_h > view.scroll_y + view_h.max(row_h) {
        view.scroll_y = (y - view_h * 0.4).max(0.0);
    }
}

/// Select the current match in the editor and bring it into view, so the
/// match the counter points at is the one the person sees.
fn select_current_match(buffer: &mut Buffer, view: &mut ViewState, row_h: f32, view_h: f32) {
    let Some(&(start, end)) = view.find_matches.get(view.find_index) else {
        return;
    };
    buffer.anchor = Some(start);
    buffer.cursor = end;
    reveal_match(view, row_h, view_h);
}

/// Replace the current match and step on to the next one.
fn replace_current(buffer: &mut Buffer, view: &mut ViewState, row_h: f32, view_h: f32) -> bool {
    let Some(&m) = view.find_matches.get(view.find_index) else {
        return false;
    };
    replace_find_matches(buffer, view, &[m], &view.replace_text);
    find_matches(buffer, view);
    if view.find_matches.is_empty() {
        view.find_index = 0;
    } else {
        view.find_index = view.find_index.min(view.find_matches.len() - 1);
        select_current_match(buffer, view, row_h, view_h);
    }
    true
}

/// Replace every match in one go and report how many were replaced.
fn replace_all_find(buffer: &mut Buffer, view: &mut ViewState, row_h: f32, view_h: f32) -> usize {
    if view.find_matches.is_empty() {
        return 0;
    }
    let all = view.find_matches.clone();
    replace_find_matches(buffer, view, &all, &view.replace_text);
    find_matches(buffer, view);
    view.find_index = 0;
    select_current_match(buffer, view, row_h, view_h);
    all.len()
}

/// Layout of the find card's first row: the field box, the icon inside it and
/// the controls to its right. Kept free of egui so the vertical centring can
/// be asserted headlessly.
pub struct FindBarLayout {
    pub card_w: f32,
    pub field_w: f32,
    pub row1: Rect,
    pub field: Rect,
    pub icon: Rect,
    pub input: Rect,
    pub toggles: [Rect; 3],
    pub count: Rect,
    pub prev: Rect,
    pub next: Rect,
    pub close: Rect,
}

/// Geometry for a find card anchored top-right of `editor`: pinned inside the
/// editor rect so it can never ride up over the tab strip.
pub fn find_bar_layout(editor: Rect, field_w: f32, right_w: f32) -> FindBarLayout {
    let card_w = (editor.width() - 24.0).clamp(320.0, FIND_CARD_W);
    let inner_w = card_w - 2.0 * FIND_PAD;
    let field_w = field_w.min(inner_w - FIND_PAD - right_w).max(120.0);
    let pos = pos2(
        (editor.right() - card_w - 12.0).max(editor.left() + 12.0),
        editor.top() + 8.0,
    );
    let row1 = Rect::from_min_size(pos + vec2(FIND_PAD, FIND_PAD), vec2(inner_w, FIND_ROW_H));
    let field = Rect::from_min_size(row1.min, vec2(field_w, FIND_ROW_H));
    let icon = Rect::from_center_size(
        pos2(field.left() + FIND_PAD + 7.0, field.center().y),
        vec2(14.0, 14.0),
    );
    let toggles_w = 3.0 * FIND_SQUARE + 2.0 * FIND_GAP;
    let toggles_x = field.right() - 3.0 - toggles_w;
    let input = Rect::from_min_max(
        pos2(field.left() + FIND_PAD + 14.0 + FIND_PAD, field.top()),
        pos2(toggles_x - FIND_GAP, field.bottom()),
    );
    let ty = field.center().y - FIND_SQUARE * 0.5;
    let toggle_at = |i: usize| {
        Rect::from_min_size(
            pos2(toggles_x + i as f32 * (FIND_SQUARE + FIND_GAP), ty),
            vec2(FIND_SQUARE, FIND_SQUARE),
        )
    };
    let mut cx = field.right() + FIND_PAD;
    let count = Rect::from_min_size(pos2(cx, row1.top()), vec2(FIND_COUNT_W, FIND_ROW_H));
    cx += FIND_COUNT_W + 6.0;
    let by = row1.center().y - FIND_SQUARE * 0.5;
    let prev = Rect::from_min_size(pos2(cx, by), vec2(FIND_SQUARE, FIND_SQUARE));
    cx += FIND_SQUARE + FIND_GAP;
    let next = Rect::from_min_size(pos2(cx, by), vec2(FIND_SQUARE, FIND_SQUARE));
    cx += FIND_SQUARE + FIND_GAP;
    let close = Rect::from_min_size(pos2(cx, by), vec2(FIND_SQUARE, FIND_SQUARE));
    FindBarLayout {
        card_w,
        field_w,
        row1,
        field,
        icon,
        input,
        toggles: [toggle_at(0), toggle_at(1), toggle_at(2)],
        count,
        prev,
        next,
        close,
    }
}

fn select_all_text(ui: &Ui, id: egui::Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
    state.store(ui.ctx(), id);
}

fn paint_centered_text(
    painter: &egui::Painter,
    center: egui::Pos2,
    text: &str,
    font: egui::FontId,
    color: Color32,
) {
    if text.is_empty() {
        return;
    }
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    let pos = crate::design::ink_centered_pos(&galley, center);
    painter.galley(pos, galley, color);
}

/// Compact 22px square toggle ("Aa", "ab", ".*") centred in its rect.
fn find_toggle(ui: &mut Ui, rect: Rect, label: &str, tip: &str, active: bool, theme: &Theme) -> bool {
    let resp = crate::ui::pointer(ui.interact(
        rect,
        ui.scope_id().with(("find-toggle", label)),
        Sense::click(),
    ));
    if active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(space::RADIUS_S),
            theme::tint_alpha(theme.accent, 0.22, theme.bg),
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), theme.wash(12));
    }
    paint_centered_text(
        ui.painter(),
        rect.center(),
        label,
        theme::ui_font(11.0),
        if active { theme.accent_text } else { theme.text_dim },
    );
    if resp.hovered() {
        resp.clone()
            .on_hover_text(RichText::new(tip).size(11.5).color(theme.text_dim));
    }
    resp.clicked()
}

/// Compact 22px square icon button (previous/next/close) centred in its rect.
fn find_square_icon(ui: &mut Ui, rect: Rect, icon: Icon, tip: &str, theme: &Theme) -> bool {
    let resp = crate::ui::pointer(ui.interact(
        rect,
        ui.scope_id().with(("find-icon", tip)),
        Sense::click(),
    ));
    let (fill, color) = if resp.is_pointer_button_down_on() {
        (Color32::from_white_alpha(14), theme.text)
    } else if resp.hovered() {
        (Color32::from_white_alpha(9), theme.text)
    } else {
        (Color32::TRANSPARENT, theme.text_dim)
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::RADIUS_S), fill);
    }
    crate::icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(14.0, 14.0)),
        icon,
        color,
        1.4,
    );
    if resp.hovered() {
        resp.clone()
            .on_hover_text(RichText::new(tip).size(11.5).color(theme.text_dim));
    }
    resp.clicked()
}

/// Compact text button (Replace / Replace All) for the second row.
fn find_text_button(ui: &mut Ui, rect: Rect, label: &str, theme: &Theme, enabled: bool) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(("find-button", label)), Sense::click());
    let fill = if !enabled {
        theme.surface
    } else if resp.is_pointer_button_down_on() {
        theme.surface_hi.gamma_multiply(1.35)
    } else if resp.hovered() {
        theme.surface_hi
    } else {
        theme.surface
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(space::RADIUS_S), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(space::RADIUS_S),
        Stroke::new(1.0, theme.border_strong),
        egui::StrokeKind::Inside,
    );
    paint_centered_text(
        ui.painter(),
        rect.center(),
        label,
        theme::ui_medium(11.0),
        if enabled {
            theme.text_dim
        } else {
            theme.text_disabled
        },
    );
    enabled && crate::ui::pointer(resp).clicked()
}

#[allow(clippy::too_many_arguments)]
fn find_bar(
    ui: &mut Ui,
    file: &mut OpenFile,
    theme: &Theme,
    rect: Rect,
    text_rect: Rect,
    row_h: f32,
    _out: &mut EditorOutput,
) {
    let OpenFile { buffer, view, .. } = file;
    let id = ui.scope_id().with("findbar");
    let view_h = text_rect.height().max(row_h);
    let btn_font = theme::ui_medium(11.0);
    let btn_replace_w = ui
        .painter()
        .layout_no_wrap("Replace".to_owned(), btn_font.clone(), theme.text)
        .size()
        .x
        + 16.0;
    let btn_all_w = ui
        .painter()
        .layout_no_wrap("Replace All".to_owned(), btn_font, theme.text)
        .size()
        .x
        + 16.0;
    let row2_w = btn_replace_w + FIND_GAP + btn_all_w;
    let right_w = (FIND_COUNT_W + 6.0 + 3.0 * FIND_SQUARE + 2.0 * FIND_GAP).max(row2_w);
    let card_w = (rect.width() - 24.0).clamp(320.0, FIND_CARD_W);
    let inner_w = card_w - 2.0 * FIND_PAD;
    let lay = find_bar_layout(rect, (inner_w - FIND_PAD - right_w).max(120.0), right_w);

    let mut close = false;
    let mut navigate = 0i32;
    let mut replace_one = false;
    let mut replace_all = false;
    let mut refocus: Option<egui::Id> = None;
    let mut hold_keys = false;
    let mut field_focused = false;

    egui::Area::new(id)
        .fixed_pos(pos2(lay.row1.left() - FIND_PAD, lay.row1.top() - FIND_PAD))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme.surface)
                .stroke(Stroke::new(1.0, theme.border_strong))
                .corner_radius(CornerRadius::same(space::RADIUS_M))
                .inner_margin(Margin::same(FIND_PAD as i8))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    let _row1 =
                        ui.allocate_exact_size(vec2(inner_w, FIND_ROW_H), Sense::hover());
                    let field = Rect::from_min_size(lay.row1.min, lay.field.size());

                    // --- Find field: magnifier, input, inline toggles --------
                    ui.painter().rect_filled(
                        field,
                        CornerRadius::same(space::RADIUS_S),
                        theme.bg,
                    );
                    crate::icons::paint(
                        ui.painter(),
                        lay.icon,
                        Icon::Search,
                        theme.text_faint,
                        1.3,
                    );
                    let input_rect = lay.input;
                    let edit = crate::ui::input(
                        ui,
                        input_rect,
                        &mut view.find_query,
                        crate::ui::Field::new("find-input", 12.5, theme)
                            .hint("Find")
                            .mono(),
                    );
                    let find_id = edit.id;
                    if view.find_focus {
                        edit.request_focus();
                        if !view.find_query.is_empty() {
                            select_all_text(ui, find_id, &view.find_query);
                        }
                        view.find_focus = false;
                        view.find_select_all = false;
                        view.find_typing = true;
                        hold_keys = true;
                    } else if view.find_select_all {
                        if edit.has_focus() && !view.find_query.is_empty() {
                            select_all_text(ui, find_id, &view.find_query);
                        }
                        view.find_select_all = false;
                    }
                    let find_focused = edit.has_focus();
                    field_focused |= find_focused;
                    if edit.changed() {
                        view.find_index = 0;
                        find_matches(buffer, view);
                        select_current_match(buffer, view, row_h, view_h);
                    }
                    let pad_rect =
                        Rect::from_min_max(field.min, pos2(input_rect.left(), field.bottom()));
                    let pad = ui.interact(pad_rect, ui.scope_id().with("find-pad"), Sense::click());
                    if pad.clicked() {
                        edit.request_focus();
                    }
                    let field_stroke = if find_focused {
                        theme.accent_line
                    } else {
                        theme.border
                    };
                    ui.painter().rect_stroke(
                        field,
                        CornerRadius::same(space::RADIUS_S),
                        Stroke::new(1.0, field_stroke),
                        egui::StrokeKind::Inside,
                    );
                    let toggle_labels = ["Aa", "ab", ".*"];
                    let toggle_tips = [
                        "Match Case",
                        "Match Whole Word",
                        "Use Regular Expression",
                    ];
                    let toggle_active = [view.find_case, view.find_whole_word, view.find_regex];
                    for i in 0..3 {
                        if find_toggle(
                            ui,
                            lay.toggles[i],
                            toggle_labels[i],
                            toggle_tips[i],
                            toggle_active[i],
                            theme,
                        ) {
                            match i {
                                0 => view.find_case = !view.find_case,
                                1 => view.find_whole_word = !view.find_whole_word,
                                _ => {
                                    view.find_regex = !view.find_regex;
                                    view.find_error = None;
                                }
                            }
                            view.find_index = 0;
                            find_matches(buffer, view);
                            select_current_match(buffer, view, row_h, view_h);
                            refocus = Some(find_id);
                        }
                    }

                    // --- Counter, previous/next, close ----------------------
                    let total = view.find_matches.len();
                    let (count_label, count_color) = if view.find_error.is_some() {
                        ("Invalid pattern".to_string(), theme.red)
                    } else if total == 0 && !view.find_query.is_empty() {
                        (
                            find_count_text(&view.find_query, 0, 0),
                            theme.text_faint,
                        )
                    } else {
                        (
                            find_count_text(&view.find_query, view.find_index, total),
                            theme.text_dim,
                        )
                    };
                    paint_centered_text(
                        ui.painter(),
                        lay.count.center(),
                        &count_label,
                        theme::ui_font(11.0),
                        count_color,
                    );
                    if let Some(err) = &view.find_error {
                        let resp =
                            ui.interact(lay.count, ui.scope_id().with("find-error"), Sense::hover());
                        resp.on_hover_text(
                            RichText::new(err.as_str()).size(11.0).color(theme.text_dim),
                        );
                    }
                    if find_square_icon(
                        ui,
                        lay.prev,
                        Icon::ChevronUp,
                        "Previous Match (Shift+Enter)",
                        theme,
                    ) {
                        navigate = -1;
                    }
                    if find_square_icon(
                        ui,
                        lay.next,
                        Icon::ChevronDown,
                        "Next Match (Enter)",
                        theme,
                    ) {
                        navigate = 1;
                    }
                    if find_square_icon(ui, lay.close, Icon::Close, "Close (Escape)", theme) {
                        close = true;
                    }
                    if navigate != 0 && find_focused {
                        refocus = Some(find_id);
                    }

                    if find_focused && !close && navigate == 0 {
                        let (enter, f3, shift) = ui.input(|i| {
                            (
                                i.key_pressed(Key::Enter),
                                i.key_pressed(Key::F3),
                                i.modifiers.shift,
                            )
                        });
                        if f3 || enter {
                            navigate = if shift { -1 } else { 1 };
                            refocus = Some(find_id);
                        }
                    }

                    // --- Replace row ---------------------------------------
                    let mut replace_focus_id: Option<egui::Id> = None;
                    let mut replace_focused = false;
                    if view.replace_open {
                        ui.add_space(6.0);
                        let (row2, _) =
                            ui.allocate_exact_size(vec2(inner_w, FIND_ROW_H), Sense::hover());
                        let rfield = Rect::from_min_size(row2.min, lay.field.size());
                        ui.painter().rect_filled(
                            rfield,
                            CornerRadius::same(space::RADIUS_S),
                            theme.bg,
                        );
                        let r_input = Rect::from_min_max(
                            pos2(rfield.left() + FIND_PAD, rfield.top()),
                            pos2(rfield.right() - FIND_PAD, rfield.bottom()),
                        );
                        let redit = crate::ui::input(
                            ui,
                            r_input,
                            &mut view.replace_text,
                            crate::ui::Field::new("replace-input", 12.5, theme)
                                .hint("Replace")
                                .mono(),
                        );
                        let replace_id = redit.id;
                        replace_focus_id = Some(replace_id);
                        if view.replace_focus {
                            redit.request_focus();
                            if !view.replace_text.is_empty() {
                                select_all_text(ui, replace_id, &view.replace_text);
                            }
                            view.replace_focus = false;
                            view.find_focus = false;
                            view.find_typing = true;
                            hold_keys = true;
                        }
                        replace_focused = redit.has_focus();
                        field_focused |= replace_focused;
                        let rstroke = if replace_focused {
                            theme.accent_line
                        } else {
                            theme.border
                        };
                        ui.painter().rect_stroke(
                            rfield,
                            CornerRadius::same(space::RADIUS_S),
                            Stroke::new(1.0, rstroke),
                            egui::StrokeKind::Inside,
                        );
                        if replace_focused && !close && navigate == 0 {
                            let (enter, f3, shift) = ui.input(|i| {
                                (
                                    i.key_pressed(Key::Enter),
                                    i.key_pressed(Key::F3),
                                    i.modifiers.shift,
                                )
                            });
                            if enter {
                                // Enter in the Replace field replaces the current
                                // match and steps on; F3 still walks matches.
                                replace_one = true;
                                refocus = Some(replace_id);
                            } else if f3 {
                                navigate = if shift { -1 } else { 1 };
                                refocus = Some(replace_id);
                            }
                        }
                        let mut bx = rfield.right() + FIND_PAD;
                        let by = row2.center().y - 12.0;
                        let enabled = !view.find_matches.is_empty();
                        for (label, w, all) in [
                            ("Replace", btn_replace_w, false),
                            ("Replace All", btn_all_w, true),
                        ] {
                            let r = Rect::from_min_size(pos2(bx, by), vec2(w, 24.0));
                            if find_text_button(ui, r, label, theme, enabled) {
                                if all {
                                    replace_all = true;
                                } else {
                                    replace_one = true;
                                }
                                refocus = Some(if replace_focused {
                                    replace_id
                                } else {
                                    find_id
                                });
                            }
                            bx += w + FIND_GAP;
                        }
                    }
                    // Clicking a chevron or the close X must not drop the
                    // caret out of whichever field held it.
                    if navigate != 0 && !close {
                        refocus = Some(match replace_focus_id {
                            Some(rid) if replace_focused => rid,
                            _ => find_id,
                        });
                    }
                });
        });

    if let Some(fid) = refocus {
        ui.memory_mut(|m| m.request_focus(fid));
        hold_keys = true;
        field_focused = true;
    }
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    if close || escape {
        view.close_find();
        return;
    }
    view.find_typing = hold_keys || field_focused;
    if navigate != 0 && step_find(buffer, view, navigate) {
        reveal_match(view, row_h, view_h);
    }
    if replace_one {
        replace_current(buffer, view, row_h, view_h);
    }
    if replace_all {
        replace_all_find(buffer, view, row_h, view_h);
    }
}

fn expand_tabs(chars: &[char], tab: usize) -> String {
    let mut out = String::with_capacity(chars.len());
    let mut col = 0usize;
    for ch in chars {
        if *ch == '\t' {
            let next = (col / tab + 1) * tab;
            for _ in col..next {
                out.push(' ');
            }
            col = next;
        } else {
            out.push(*ch);
            col += 1;
        }
    }
    out
}

fn is_bracket(ch: char) -> bool {
    matches!(ch, '(' | ')' | '[' | ']' | '{' | '}')
}

/// Finds the bracket at or just before the caret and its partner, scanning the
/// whole buffer so matches across lines work. Strings and comments are not
/// skipped, which keeps this allocation-free and predictable on every frame.
fn bracket_pair(buffer: &Buffer, line: usize, col: usize) -> Option<(Pos, Pos)> {
    let chars = buffer.line_chars(line);
    let (bl, bc, ch) = if col < chars.len() && is_bracket(chars[col]) {
        (line, col, chars[col])
    } else if col > 0 && is_bracket(chars[col - 1]) {
        (line, col - 1, chars[col - 1])
    } else {
        return None;
    };
    let want = match ch {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => return None,
    };
    let forward = matches!(ch, '(' | '[' | '{');
    let mut depth = 0i32;
    if forward {
        for l in bl..buffer.line_count() {
            let cs = buffer.line_chars(l);
            let start = if l == bl { bc + 1 } else { 0 };
            for (c, x) in cs.iter().enumerate().skip(start) {
                if *x == ch {
                    depth += 1;
                } else if *x == want {
                    if depth == 0 {
                        return Some((Pos::new(bl, bc), Pos::new(l, c)));
                    }
                    depth -= 1;
                }
            }
        }
    } else {
        for l in (0..=bl).rev() {
            let cs = buffer.line_chars(l);
            let end = if l == bl { bc } else { cs.len() };
            for c in (0..end).rev() {
                let x = cs[c];
                if x == ch {
                    depth += 1;
                } else if x == want {
                    if depth == 0 {
                        return Some((Pos::new(bl, bc), Pos::new(l, c)));
                    }
                    depth -= 1;
                }
            }
        }
    }
    None
}

const PILL_H: f32 = 15.0;

/// Label on a collapsed line: how many lines the fold hides.
fn fold_pill_label(hidden: usize) -> String {
    format!("⋯ {hidden} {}", if hidden == 1 { "line" } else { "lines" })
}

fn fold_pill_size(painter: &egui::Painter, hidden: usize, font_size: f32) -> egui::Vec2 {
    let font = theme::mono_font((font_size - 1.5).max(8.0));
    let galley = painter.layout_no_wrap(fold_pill_label(hidden), font, Color32::PLACEHOLDER);
    vec2(galley.size().x + 12.0, PILL_H)
}

/// Rect of the `⋯ N lines` pill that sits after the line's text. `end` is the
/// top-right corner of the code text on the folded row.
fn fold_pill_rect(end: egui::Pos2, row_h: f32, size: egui::Vec2) -> Rect {
    Rect::from_min_size(
        pos2(end.x + 6.0, end.y + (row_h - size.y) * 0.5),
        vec2(size.x, size.y.min(row_h)),
    )
}

fn paint_fold_pill(
    painter: &egui::Painter,
    end: egui::Pos2,
    row_h: f32,
    hidden: usize,
    font_size: f32,
    theme: &Theme,
) -> Rect {
    let font = theme::mono_font((font_size - 1.5).max(8.0));
    let galley = painter.layout_no_wrap(fold_pill_label(hidden), font, theme.text_dim);
    let size = vec2(galley.size().x + 12.0, PILL_H);
    let rect = fold_pill_rect(end, row_h, size);
    painter.rect_filled(rect, CornerRadius::same(3), theme.surface_hi);
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, theme.border_strong),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        theme.text_dim,
    );
    rect
}

fn char_map(chars: &[char], tab: usize) -> Vec<usize> {
    let mut map = Vec::with_capacity(chars.len() + 1);
    let mut col = 0usize;
    for ch in chars {
        map.push(col);
        if *ch == '\t' {
            col = (col / tab + 1) * tab;
        } else {
            col += 1;
        }
    }
    map.push(col);
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav_buffer(text: &str) -> Buffer {
        Buffer::from_text(Some(std::path::PathBuf::from("nav.txt")), text)
    }

    /// Wrapped-row geometry with room for exactly `cells` characters per row.
    fn wrap_rows(cells: f32) -> WrapRows {
        let ctx = context();
        let font = crate::theme::mono_font(12.5);
        let advance = ctx
            .fonts_mut(|f| f.layout_no_wrap("x".to_owned(), font.clone(), Color32::WHITE))
            .size()
            .x;
        WrapRows {
            ctx,
            font,
            row_h: 18.0,
            width: advance * cells + 0.5,
            char_w: advance,
        }
    }

    /// The visual row the caret is painted on, from the line's own galley.
    fn painted_row(buffer: &Buffer, view: &ViewState, rows: &WrapRows) -> usize {
        let chars = buffer.line_chars(buffer.cursor.line);
        let map = char_map(&chars, 4);
        let galley = rows.galley(&chars);
        caret_row(
            &galley,
            map[buffer.cursor.col.min(chars.len())],
            view.wrap_affinity,
        )
        .0
    }

    #[test]
    fn arrows_do_not_stall_on_a_wrap_break() {
        // A caret that lands exactly on a wrap break belongs to the row below
        // it; otherwise the next Down lands on the same column again and the
        // arrow looks dead.
        let rows = wrap_rows(10.0);
        let mut buffer = nav_buffer(
            "abcdefghijklmnopqrstuvwxyz
tail",
        );
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 0), false);
        view.drop_goal();

        let mut seen = vec![buffer.cursor];
        for _ in 0..3 {
            vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
            assert!(
                !seen.contains(&buffer.cursor),
                "the arrow went back to where it was: {:?}",
                buffer.cursor
            );
            seen.push(buffer.cursor);
        }
        assert_eq!(seen[1], Pos::new(0, 10), "start of the second row");
        assert_eq!(seen[2], Pos::new(0, 20), "start of the third row");
        assert_eq!(seen[3], Pos::new(1, 0), "the next line");

        let mut rows_seen = Vec::new();
        buffer.set_cursor(Pos::new(0, 0), false);
        view.drop_goal();
        for _ in 0..3 {
            rows_seen.push(painted_row(&buffer, &view, &rows));
            vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
        }
        assert_eq!(rows_seen, vec![0, 1, 2], "one painted row at a time");
    }

    #[test]
    fn arrows_walk_wrapped_rows_not_logical_lines() {
        // Room for ten characters per row, so the first line paints as
        // "abcdefghij" over "klmnopqrst".
        let rows = wrap_rows(10.0);
        let mut buffer = nav_buffer(
            "abcdefghijklmnopqrst
uvwxyzabcdef
last",
        );
        let mut view = ViewState::default();

        buffer.set_cursor(Pos::new(0, 8), false);
        view.caret_goal = None;
        vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
        assert_eq!(buffer.cursor, Pos::new(0, 18), "row two of the same line");

        vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
        assert_eq!(buffer.cursor, Pos::new(1, 8), "next line, same offset");

        vertical_move(&mut buffer, &mut view, Some(&rows), false, false);
        assert_eq!(buffer.cursor, Pos::new(0, 18), "up onto the row above");
    }

    #[test]
    fn arrows_follow_a_row_that_breaks_at_a_word() {
        // Word wrap, not a character grid: the first row ends at the space
        // after "two", so the caret below it is nowhere near column eleven.
        let rows = wrap_rows(11.0);
        let mut buffer = nav_buffer(
            "one two three four
tail",
        );
        let mut view = ViewState::default();
        let chars = buffer.line_chars(0);
        let galley = rows.galley(&chars);
        assert!(galley.rows.len() > 1, "the line wraps");
        let first_row_cols: usize = galley.rows[0].char_count_excluding_newline().into();
        assert!(
            first_row_cols < 11,
            "it breaks at the space, not at the edge"
        );

        buffer.set_cursor(Pos::new(0, 1), false);
        view.caret_goal = None;
        vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
        assert_eq!(buffer.cursor.line, 0, "still the same logical line");
        assert_eq!(
            painted_row(&buffer, &view, &rows),
            1,
            "one painted row down"
        );
        assert!(
            buffer.cursor.col.abs_diff(first_row_cols) <= 1,
            "caret sits at the top of the next row, not a fixed grid column: {}",
            buffer.cursor.col
        );
    }

    #[test]
    fn arrows_land_on_the_first_and_last_row_of_a_neighbour() {
        let rows = wrap_rows(10.0);
        let mut buffer = nav_buffer(
            "abcdefghijklmnopqrst
second
abcdefghijklmnopqrst",
        );
        let mut view = ViewState::default();
        // Down off the last row of a line lands on the next line's first row;
        // up off its first row lands on the previous line's last row.
        buffer.set_cursor(Pos::new(0, 18), false);
        view.caret_goal = None;
        vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
        assert_eq!(buffer.cursor, Pos::new(1, 6), "next line clamps to its end");
        vertical_move(&mut buffer, &mut view, Some(&rows), true, false);
        assert_eq!(buffer.cursor, Pos::new(2, 8), "first row of the next line");
        vertical_move(&mut buffer, &mut view, Some(&rows), false, false);
        assert_eq!(buffer.cursor, Pos::new(1, 6), "back onto its only row");
    }

    #[test]
    fn home_and_end_walk_wrapped_rows() {
        let rows = wrap_rows(10.0);
        let mut buffer = nav_buffer(
            "abcdefghijklmnopqrst
    short",
        );
        let mut view = ViewState::default();
        let _ = &mut view;
        // Where each painted row of the first line begins.
        let starts: Vec<usize> = {
            let mut starts = vec![0usize];
            let mut cum = 0usize;
            for row in &rows.galley(&buffer.line_chars(0)).rows {
                let n: usize = row.char_count_including_newline().into();
                if n > 0 {
                    cum += n;
                    starts.push(cum);
                }
            }
            starts
        };
        assert_eq!(starts.len(), 3, "two painted rows plus the line end");

        buffer.set_cursor(Pos::new(0, 3), false);
        assert_eq!(
            row_edge(&buffer, &rows, false, false),
            Some(starts[1]),
            "End stops at the end of the row the caret is on"
        );
        assert_eq!(
            row_edge(&buffer, &rows, true, false),
            None,
            "Home on the first row falls back to the line start"
        );

        buffer.set_cursor(Pos::new(0, starts[1] + 3), false);
        assert_eq!(
            row_edge(&buffer, &rows, true, false),
            Some(starts[1]),
            "Home stops at the start of the wrapped row"
        );
        assert_eq!(
            row_edge(&buffer, &rows, false, false),
            None,
            "End on the last row falls back to the line end"
        );

        // A caret at the row break belongs to the row above it, so Home there
        // walks on to the line's own start.
        buffer.set_cursor(Pos::new(0, starts[1]), false);
        assert_eq!(row_edge(&buffer, &rows, true, false), None);

        buffer.set_cursor(Pos::new(1, 8), false);
        assert_eq!(
            row_edge(&buffer, &rows, true, false),
            None,
            "a line that fits gets plain Home"
        );
        assert_eq!(
            row_edge(&buffer, &rows, false, false),
            None,
            "and plain End"
        );
    }

    #[test]
    fn paging_walks_wrapped_rows() {
        let rows = wrap_rows(10.0);
        // One logical line, long enough to paint as many rows.
        let text: String = (0..250).map(|i| (b'a' + (i % 26) as u8) as char).collect();
        let mut buffer = nav_buffer(&text);
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 5), false);

        // A 400px pane of 18px rows pages 21 painted rows.
        run_keys_with(
            &mut buffer,
            &mut view,
            vec![key_event(egui::Key::PageDown, false)],
            Some(rows.clone()),
        );
        assert_eq!(
            buffer.cursor.line, 0,
            "paging stays inside the wrapped line"
        );
        assert_eq!(
            painted_row(&buffer, &view, &rows),
            21,
            "one screen of rows down"
        );
        assert!(
            (210..=216).contains(&buffer.cursor.col),
            "kept the offset, moved by rows: {}",
            buffer.cursor.col
        );

        run_keys_with(
            &mut buffer,
            &mut view,
            vec![key_event(egui::Key::PageUp, false)],
            Some(rows.clone()),
        );
        assert_eq!(
            painted_row(&buffer, &view, &rows),
            0,
            "back to the first row"
        );
        assert!(
            (5..=11).contains(&buffer.cursor.col),
            "offset remembered on the way back: {}",
            buffer.cursor.col
        );
    }

    #[test]
    fn arrows_keep_aiming_through_short_lines() {
        let mut buffer = nav_buffer(
            "a long first line here
x
target column",
        );
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 12), false);
        view.caret_goal = None;
        vertical_move(&mut buffer, &mut view, None, true, false);
        assert_eq!(buffer.cursor, Pos::new(1, 1), "clamped to the short line");
        vertical_move(&mut buffer, &mut view, None, true, false);
        assert_eq!(buffer.cursor, Pos::new(2, 12), "column is remembered");
        vertical_move(&mut buffer, &mut view, None, false, false);
        assert_eq!(buffer.cursor, Pos::new(1, 1), "up clamps the same way");
        vertical_move(&mut buffer, &mut view, None, false, false);
        assert_eq!(buffer.cursor, Pos::new(0, 12), "up keeps the column too");
    }

    #[test]
    fn arrows_do_not_move_without_a_line_that_way() {
        let mut buffer = nav_buffer("only line");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 3), false);
        view.caret_goal = None;
        vertical_move(&mut buffer, &mut view, None, true, false);
        assert_eq!(buffer.cursor, Pos::new(0, 3));
        vertical_move(&mut buffer, &mut view, None, false, false);
        assert_eq!(buffer.cursor, Pos::new(0, 3));
    }

    fn key_event(key: egui::Key, repeat: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: egui::Modifiers::default(),
        }
    }

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        ctx
    }

    fn raw(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
            focused: true,
            events,
            ..Default::default()
        }
    }

    /// Feed key events straight into the editor's key handler.
    fn run_keys(buffer: &mut Buffer, view: &mut ViewState, events: Vec<egui::Event>) {
        run_keys_with(buffer, view, events, None);
    }

    fn run_keys_with(
        buffer: &mut Buffer,
        view: &mut ViewState,
        events: Vec<egui::Event>,
        wrap: Option<WrapRows>,
    ) {
        let _ = clipboard_from_keys(buffer, view, events, wrap);
    }

    /// Feed events to the editor's key handler and return every text it asked
    /// the OS clipboard to take, the way egui-winit would have shipped it.
    fn clipboard_from_keys(
        buffer: &mut Buffer,
        view: &mut ViewState,
        events: Vec<egui::Event>,
        wrap: Option<WrapRows>,
    ) -> Vec<String> {
        let ctx = context();
        let mut out = EditorOutput {
            save: false,
            zoom: 0.0,
            command: None,
            selection_action: None,
            run_test: None,
            toggle_breakpoint: None,
            selection_anchor: None,
        };
        let mut frame = ctx.run_ui(raw(events), |ui| {
            handle_keys(
                ui,
                buffer,
                view,
                &mut out,
                KeyMetrics {
                    view_h: 400.0,
                    row_h: 18.0,
                    wrap: wrap.clone(),
                },
            );
        });
        frame.textures_delta.clear();
        copied_texts(&frame)
    }

    fn copied_texts(frame: &egui::FullOutput) -> Vec<String> {
        frame
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Draw the real editor widget for one frame and return the clipboard
    /// writes it made.
    fn draw_copy(
        ctx: &egui::Context,
        file: &mut OpenFile,
        events: Vec<egui::Event>,
    ) -> Vec<String> {
        let theme = crate::theme::DARK;
        let mut frame = ctx.run_ui(raw(events), |ui| {
            let _ = show(ui, file, &theme, &style());
        });
        frame.textures_delta.clear();
        copied_texts(&frame)
    }

    fn style() -> EditorStyle {
        EditorStyle {
            font_size: 13.0,
            line_numbers: true,
            show_indents: false,
            wrap: false,
            rainbow: false,
            sticky: 0,
            whitespace: crate::config::WhitespaceMode::Off,
            ruler: 0,
            minimap: false,
            indent: None,
            problems: Vec::new(),
            breakpoints: Vec::new(),
            execution_line: None,
        }
    }

    /// Draw the real editor widget for one frame, returning its output.
    fn draw(ctx: &egui::Context, file: &mut OpenFile, events: Vec<egui::Event>) {
        let theme = crate::theme::DARK;
        let mut frame = ctx.run_ui(raw(events), |ui| {
            let _ = show(ui, file, &theme, &style());
        });
        frame.textures_delta.clear();
    }

    /// The caret is a thin rect in the accent colour, taller than it is wide.
    fn caret_rects(frame: &egui::FullOutput) -> Vec<Rect> {
        let accent = crate::theme::DARK.accent;
        frame
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Rect(r)
                    if r.fill == accent && r.rect.width() <= 4.0 && r.rect.height() > 6.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect()
    }

    fn draw_at(
        ctx: &egui::Context,
        file: &mut OpenFile,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let theme = crate::theme::DARK;
        let mut input = raw(events);
        input.time = Some(time);
        let mut frame = ctx.run_ui(input, |ui| {
            let _ = show(ui, file, &theme, &style());
        });
        frame.textures_delta.clear();
        frame
    }

    /// Draw the editor beside a rival focusable widget, the way the real app
    /// has menus, fields and buttons around it.
    fn draw_with_rival(
        ctx: &egui::Context,
        file: &mut OpenFile,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let theme = crate::theme::DARK;
        let mut input = raw(events);
        input.time = Some(time);
        let mut frame = ctx.run_ui(input, |ui| {
            // A field in a side panel, like the agent composer beside the
            // editor, so spatial focus navigation has a target.
            egui::Panel::right("rival-panel")
                .exact_size(220.0)
                .show(ui, |ui| {
                    let mut rival = String::new();
                    let _ = crate::ui::field(
                        ui,
                        180.0,
                        &mut rival,
                        crate::ui::Field::new("rival-field", 12.0, &theme),
                        &theme,
                    );
                });
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = show(ui, file, &theme, &style());
            });
        });
        frame.textures_delta.clear();
        frame
    }

    #[test]
    fn arrow_keys_keep_the_keyboard_in_the_editor() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("lock.txt")),
            "abcdef",
        ));
        file.view.want_focus = true;
        draw_with_rival(&ctx, &mut file, 1.0, Vec::new());
        assert!(file.view.keyboard, "the editor took the keyboard");

        // egui reads a bare arrow as focus navigation unless the focused widget
        // locks the keys; with the lock, the editor keeps the keyboard.
        draw_with_rival(
            &ctx,
            &mut file,
            1.1,
            vec![key_event(egui::Key::ArrowRight, false)],
        );
        assert_eq!(
            file.buffer.cursor,
            Pos::new(0, 1),
            "the arrow moved the caret"
        );
        let frame = draw_with_rival(&ctx, &mut file, 1.2, Vec::new());
        assert!(
            file.view.keyboard,
            "the editor lost the keyboard to another widget after an arrow key"
        );
        assert!(
            !caret_rects(&frame).is_empty(),
            "so the caret is still drawn"
        );

        draw_with_rival(
            &ctx,
            &mut file,
            1.3,
            vec![key_event(egui::Key::ArrowRight, false)],
        );
        assert_eq!(
            file.buffer.cursor,
            Pos::new(0, 2),
            "and the next arrow still reaches the text"
        );
    }

    #[test]
    fn tab_indents_instead_of_moving_focus() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("tab.txt")),
            "x",
        ));
        file.view.want_focus = true;
        draw_with_rival(&ctx, &mut file, 1.0, Vec::new());
        draw_with_rival(&ctx, &mut file, 1.1, vec![key_event(egui::Key::Tab, false)]);
        let line = file.buffer.line(0).to_string();
        assert!(line.starts_with(' '), "Tab indented, got {line:?}");
        draw_with_rival(&ctx, &mut file, 1.2, Vec::new());
        assert!(
            file.view.keyboard,
            "Tab moved the focus out of the editor instead of indenting"
        );
    }

    #[test]
    fn typing_fn_and_tab_inserts_a_rust_fn_snippet() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("main.rs")),
            "",
        ));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![egui::Event::Text("fn".into())]);
        assert_eq!(file.buffer.line(0), "fn");
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        let text = file.buffer.text();
        assert_eq!(text, "fn name(args) {\n    \n}");
        assert!(file.view.snippet.is_some(), "snippet mode is live");
        assert_eq!(file.buffer.selected_text(), "name");
        assert_eq!(file.buffer.cursor, Pos::new(0, 7));

        // Typing replaces the selected placeholder.
        draw(&ctx, &mut file, vec![egui::Event::Text("run".into())]);
        assert_eq!(file.buffer.line(0), "fn run(args) {");

        // Tab walks to the next placeholder, then to the final caret, then out.
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert_eq!(file.buffer.selected_text(), "args");
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert_eq!(file.buffer.selected_text(), "");
        assert_eq!(file.buffer.cursor, Pos::new(1, 4));
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert!(file.view.snippet.is_none(), "Tab on $0 leaves snippet mode");
    }

    #[test]
    fn snippet_expansion_indents_to_the_current_line() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("main.rs")),
            "    ",
        ));
        file.buffer.cursor = Pos::new(0, 4);
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![egui::Event::Text("for".into())]);
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert_eq!(
            file.buffer.text(),
            "    for item in iter {\n        \n    }"
        );
        assert_eq!(file.buffer.selected_text(), "item");
    }

    #[test]
    fn escape_and_caret_moves_exit_snippet_mode() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("main.rs")),
            "",
        ));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![egui::Event::Text("if".into())]);
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert!(file.view.snippet.is_some());
        draw(&ctx, &mut file, vec![key_event(egui::Key::Escape, false)]);
        assert!(file.view.snippet.is_none(), "Esc leaves snippet mode");

        // A fresh file: expand, then move the caret out of the placeholder.
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("main.rs")),
            "",
        ));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![egui::Event::Text("fn".into())]);
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert!(file.view.snippet.is_some());
        // The first Left collapses the placeholder selection onto its start.
        draw(
            &ctx,
            &mut file,
            vec![key_event(egui::Key::ArrowLeft, false)],
        );
        assert!(file.view.snippet.is_some());
        // The next one steps off the placeholder, which ends snippet mode.
        draw(
            &ctx,
            &mut file,
            vec![key_event(egui::Key::ArrowLeft, false)],
        );
        draw(&ctx, &mut file, Vec::new());
        assert!(file.view.snippet.is_none(), "moving off the stop exits");
    }

    #[test]
    fn shift_tab_walks_back_through_the_stops() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("main.rs")),
            "",
        ));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![egui::Event::Text("fn".into())]);
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert_eq!(file.buffer.selected_text(), "args");
        let back = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                shift: true,
                ..Default::default()
            },
        };
        draw(&ctx, &mut file, vec![back]);
        assert_eq!(file.buffer.selected_text(), "name");
    }

    #[test]
    fn tab_without_a_snippet_prefix_still_indents() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("main.rs")),
            "zed",
        ));
        file.buffer.cursor = Pos::new(0, 3);
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        assert_eq!(file.buffer.line(0), "    zed");
        assert!(file.view.snippet.is_none());
        assert!(file.view.snippet_picker.is_none());
    }

    #[test]
    fn ambiguous_prefix_opens_the_inline_picker_and_enter_inserts() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("app.js")),
            "",
        ));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        draw(&ctx, &mut file, vec![egui::Event::Text("fo".into())]);
        draw(&ctx, &mut file, vec![key_event(egui::Key::Tab, false)]);
        let picker = file.view.snippet_picker.as_ref().expect("picker opened");
        let prefixes: Vec<&str> = picker.items.iter().map(|s| s.prefix.as_str()).collect();
        assert_eq!(prefixes, vec!["for", "foreach"]);
        // Down picks the second match, Enter expands it over the typed prefix.
        draw(
            &ctx,
            &mut file,
            vec![key_event(egui::Key::ArrowDown, false)],
        );
        let picker = file.view.snippet_picker.as_ref().unwrap();
        let picked = picker.items[picker.selected].prefix.clone();
        assert_eq!(picked, "foreach");
        draw(&ctx, &mut file, vec![key_event(egui::Key::Enter, false)]);
        assert!(file.view.snippet_picker.is_none());
        assert_eq!(file.buffer.text(), "items.forEach((item) => {\n    \n});");
        assert_eq!(file.buffer.selected_text(), "items");
        assert!(file.view.snippet.is_some());
    }

    #[test]
    fn the_caret_stays_solid_after_input_and_then_blinks() {
        assert!(caret_visible(10.0, 9.9), "solid right after a key");
        assert!(caret_visible(10.2, 9.9), "still solid inside the hold");
        assert!(caret_visible(10.6, 9.9), "first blink phase is on");
        assert!(!caret_visible(11.1, 9.9), "second blink phase is off");
        assert!(caret_visible(11.7, 9.9), "and back on again");
        assert!(caret_visible(3.0, -10.0), "a fresh editor shows its caret");
    }

    #[test]
    fn the_blink_always_asks_to_be_woken_at_the_next_turn() {
        for i in 0..200 {
            let now = i as f64 * 0.07;
            let hold = caret_hold(now, 1.0);
            assert!(
                hold > 0.0 && hold <= 0.531,
                "hold {hold} at t={now} would stall or spin the blink"
            );
        }
        assert!(caret_hold(1.1, 1.0).abs() < 0.001 + 0.4);
    }

    #[test]
    fn an_arrow_key_paints_the_caret_even_after_a_long_idle() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("caret.txt")),
            "abcdef",
        ));
        file.view.want_focus = true;
        // A first frame, then a big jump in time before the arrow: the old
        // clock read the blink phase off a stale input and drew nothing.
        draw_at(&ctx, &mut file, 0.0, Vec::new());
        let frame = draw_at(
            &ctx,
            &mut file,
            12.0,
            vec![key_event(egui::Key::ArrowRight, false)],
        );
        assert_eq!(
            file.buffer.cursor,
            Pos::new(0, 1),
            "the arrow moved the caret"
        );
        assert!(
            !caret_rects(&frame).is_empty(),
            "the caret indicator must be painted right after a key"
        );
        // And it keeps blinking from there: on again at 0.6s after the key,
        // off inside the second phase, so the indicator never freezes in one
        // state the way it did when nothing scheduled the next frame.
        let on = draw_at(&ctx, &mut file, 12.6, Vec::new());
        assert!(!caret_rects(&on).is_empty(), "the caret is on at 0.6s");
        let off = draw_at(&ctx, &mut file, 13.2, Vec::new());
        assert!(
            caret_rects(&off).is_empty(),
            "and off inside the next phase"
        );
        let back = draw_at(&ctx, &mut file, 13.8, Vec::new());
        assert!(!caret_rects(&back).is_empty(), "and back on again");
    }

    #[test]
    fn arrows_work_with_nothing_else_holding_the_keyboard() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("free.txt")),
            "abcdef",
        ));
        // No click, no tab activation: the editor is simply the only thing on
        // screen, so the arrows belong to it.
        let frame = draw_at(
            &ctx,
            &mut file,
            1.0,
            vec![
                key_event(egui::Key::ArrowRight, false),
                key_event(egui::Key::ArrowRight, false),
                key_event(egui::Key::ArrowRight, false),
            ],
        );
        assert_eq!(file.buffer.cursor, Pos::new(0, 3));
        assert!(!caret_rects(&frame).is_empty(), "and the caret is drawn");
    }

    #[test]
    fn holding_a_key_keeps_the_caret_solid() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("hold.txt")),
            "abcdefghijklmnopqrstuvwxyz",
        ));
        file.view.want_focus = true;
        draw_at(&ctx, &mut file, 0.0, Vec::new());
        // A held key arrives every ~30ms; the caret must never blank out.
        let mut t = 1.0;
        for _ in 0..12 {
            let frame = draw_at(
                &ctx,
                &mut file,
                t,
                vec![key_event(egui::Key::ArrowRight, true)],
            );
            assert!(
                !caret_rects(&frame).is_empty(),
                "the caret blanked while the key was held at t={t}"
            );
            t += 0.03;
        }
        assert_eq!(file.buffer.cursor, Pos::new(0, 12), "twelve repeats landed");
    }

    #[test]
    fn the_caret_keeps_blinking_over_time() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("blink.txt")),
            "abcdef",
        ));
        file.view.want_focus = true;
        draw_at(&ctx, &mut file, 0.0, Vec::new());
        // One key at t=1.0 sets the clock, then watch three seconds of idling.
        draw_at(
            &ctx,
            &mut file,
            1.0,
            vec![key_event(egui::Key::ArrowRight, false)],
        );
        // Sample past the solid hold, so this measures the blink itself.
        let mut states = Vec::new();
        let mut t = 1.6;
        while t < 4.6 {
            let frame = draw_at(&ctx, &mut file, t, Vec::new());
            states.push(!caret_rects(&frame).is_empty());
            t += 0.05;
        }
        let toggles = states.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(
            toggles >= 4,
            "the caret should blink several times in three seconds, saw {toggles} toggles"
        );
        let visible = states.iter().filter(|v| **v).count();
        let share = visible as f32 / states.len() as f32;
        assert!(
            (0.4..=0.6).contains(&share),
            "the caret should be on about half the time, was {share}"
        );
    }

    #[test]
    fn held_arrows_move_one_character_per_repeat() {
        let mut buffer = nav_buffer("abcdefghijklmnop");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 4), false);
        run_keys(
            &mut buffer,
            &mut view,
            vec![key_event(egui::Key::ArrowRight, true); 6],
        );
        assert_eq!(buffer.cursor, Pos::new(0, 10), "six held rights");
        run_keys(
            &mut buffer,
            &mut view,
            vec![key_event(egui::Key::ArrowLeft, true); 3],
        );
        assert_eq!(buffer.cursor, Pos::new(0, 7), "three held lefts");
    }

    #[test]
    fn alt_arrows_leave_the_caret_for_history_navigation() {
        let mut buffer = nav_buffer("abcdef");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 3), false);
        let alt_left = egui::Event::Key {
            key: egui::Key::ArrowLeft,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                alt: true,
                ..Default::default()
            },
        };
        run_keys(&mut buffer, &mut view, vec![alt_left]);
        assert_eq!(
            buffer.cursor,
            Pos::new(0, 3),
            "Alt+Left is history, not movement"
        );
    }

    #[test]
    fn arrows_cross_line_boundaries_both_ways() {
        let mut buffer = nav_buffer("first line\nsecond");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 10), false);
        run_keys(
            &mut buffer,
            &mut view,
            vec![key_event(egui::Key::ArrowRight, false)],
        );
        assert_eq!(
            buffer.cursor,
            Pos::new(1, 0),
            "right wraps to the next line"
        );
        run_keys(
            &mut buffer,
            &mut view,
            vec![key_event(egui::Key::ArrowLeft, false)],
        );
        assert_eq!(
            buffer.cursor,
            Pos::new(0, 10),
            "left wraps to the end of the line above"
        );
    }

    #[test]
    fn an_opened_tab_takes_the_keyboard() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("focus.txt")),
            "abcdef",
        ));
        file.view.want_focus = true;
        // First frame: the editor takes the keyboard without a click.
        draw(&ctx, &mut file, Vec::new());
        assert!(!file.view.want_focus, "the request is spent once used");
        // Second frame: plain arrows move the caret with no click in between.
        draw(
            &ctx,
            &mut file,
            vec![
                key_event(egui::Key::ArrowRight, false),
                key_event(egui::Key::ArrowRight, false),
            ],
        );
        assert_eq!(
            file.buffer.cursor,
            Pos::new(0, 2),
            "arrows reached the editor"
        );
        draw(&ctx, &mut file, vec![key_event(egui::Key::ArrowLeft, true)]);
        assert_eq!(
            file.buffer.cursor,
            Pos::new(0, 1),
            "a held key reached it too"
        );
    }

    #[test]
    fn the_keyboard_stays_with_the_editor_across_redraws() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("stay.txt")),
            "hello",
        ));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        for _ in 0..3 {
            draw(&ctx, &mut file, Vec::new());
        }
        draw(
            &ctx,
            &mut file,
            vec![key_event(egui::Key::ArrowRight, false)],
        );
        assert_eq!(file.buffer.cursor, Pos::new(0, 1));
    }

    fn tab(name: &str, preview: bool) -> OpenFile {
        let mut file = OpenFile::new(Buffer::from_text(Some(std::path::PathBuf::from(name)), ""));
        file.preview = preview;
        file
    }

    fn names(open: &[OpenFile]) -> Vec<String> {
        open.iter()
            .map(|f| {
                f.buffer
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn a_preview_tab_is_replaced_in_place() {
        let mut open = vec![tab("a.rs", false), tab("b.rs", true)];
        let mut active = Some(1);
        place_tab(&mut open, &mut active, tab("c.rs", true));
        assert_eq!(names(&open), ["a.rs", "c.rs"]);
        assert_eq!(active, Some(1));
        assert!(!open[0].preview);
        assert!(open[1].preview);
    }

    #[test]
    fn a_permanent_open_also_takes_the_preview_slot() {
        let mut open = vec![tab("a.rs", false), tab("b.rs", true)];
        let mut active = Some(0);
        place_tab(&mut open, &mut active, tab("c.rs", false));
        assert_eq!(names(&open), ["a.rs", "c.rs"]);
        assert_eq!(active, Some(1));
        assert!(!open[1].preview);
    }

    #[test]
    fn without_a_preview_tabs_append() {
        let mut open = vec![tab("a.rs", false)];
        let mut active = Some(0);
        place_tab(&mut open, &mut active, tab("b.rs", true));
        assert_eq!(names(&open), ["a.rs", "b.rs"]);
        assert_eq!(active, Some(1));
    }

    #[test]
    fn ctrl_d_walks_through_occurrences() {
        let mut b = Buffer::from_text(None, "let id = id + id;");
        b.set_cursor(Pos::new(0, 4), false);
        select_next_occurrence(&mut b);
        assert_eq!(
            b.selected_text(),
            "id",
            "the word under the caret is picked"
        );
        let first = b.selection().unwrap().0;
        select_next_occurrence(&mut b);
        assert_eq!(b.selected_text(), "id");
        let second = b.selection().unwrap().0;
        assert!(second.col > first.col, "the selection steps forward");
        select_next_occurrence(&mut b);
        assert_eq!(b.selected_text(), "id");
        assert!(b.selection().unwrap().0.col > second.col);
    }

    #[test]
    fn find_respects_case_whole_word_and_regex_toggles() {
        let b = Buffer::from_text(None, "Cat cat cats\ncat_cat");
        let mut view = ViewState::default();
        view.find_query = "cat".into();
        assert_eq!(find_matches(&b, &mut view).len(), 5);
        view.find_case = true;
        assert_eq!(find_matches(&b, &mut view).len(), 4);
        view.find_case = false;
        view.find_whole_word = true;
        assert_eq!(find_matches(&b, &mut view).len(), 2);
        view.find_whole_word = false;
        view.find_regex = true;
        view.find_query = "c.t".into();
        assert_eq!(find_matches(&b, &mut view).len(), 5);
        view.find_query = "(".into();
        assert!(find_matches(&b, &mut view).is_empty());
        assert!(view.find_error.is_some(), "invalid regex reports an error");
        assert!(view.find_error.as_deref().unwrap().contains("Invalid pattern"));
    }

    #[test]
    fn regex_replace_expands_captures_in_the_active_file() {
        let mut b = Buffer::from_text(None, "x=1\ny=2");
        let mut view = ViewState::default();
        view.find_query = r"(\w)=(\d)".into();
        view.find_regex = true;
        let ranges = find_matches(&b, &mut view);
        assert_eq!(ranges.len(), 2);
        replace_find_matches(&mut b, &view, &ranges, "$2=$1");
        assert_eq!(b.text(), "1=x\n2=y");
    }

    #[test]
    fn find_in_selection_restricts_matches_and_replace_to_the_selected_range() {
        let mut b = Buffer::from_text(None, "id id id\nid\nid id");
        let mut view = ViewState::default();
        view.find_query = "id".into();
        view.find_case = true;
        assert_eq!(find_matches(&b, &mut view).len(), 6, "file-wide by default");
        view.find_scope = Some((Pos::new(0, 3), Pos::new(1, 2)));
        let scoped = find_matches(&b, &mut view);
        assert_eq!(
            scoped,
            vec![
                (Pos::new(0, 3), Pos::new(0, 5)),
                (Pos::new(0, 6), Pos::new(0, 8)),
                (Pos::new(1, 0), Pos::new(1, 2))
            ]
        );
        b.replace_ranges(&scoped, "X");
        assert_eq!(b.text(), "id X X\nX\nid id");
        view.find_scope = Some((Pos::new(1, 0), Pos::new(2, 5)));
        assert_eq!(find_matches(&b, &mut view).len(), 2);
        view.find_scope = None;
        assert_eq!(
            find_matches(&b, &mut view).len(),
            3,
            "clearing returns to file-wide"
        );
    }

    #[test]
    fn tabs_expand_to_stops() {
        let chars: Vec<char> = "\tx\ty".chars().collect();
        assert_eq!(expand_tabs(&chars, 4), "    x   y");
        assert_eq!(char_map(&chars, 4), vec![0, 4, 5, 8, 9]);
    }

    #[test]
    fn matches_brackets_on_the_same_line() {
        let buffer = Buffer::from_text(
            None,
            "fn main() {}
",
        );
        let pair = bracket_pair(&buffer, 0, 7).expect("paren at col 7");
        assert_eq!(pair.0, Pos::new(0, 7));
        assert_eq!(pair.1, Pos::new(0, 8));
    }

    #[test]
    fn matches_nested_brackets_across_lines() {
        let buffer = Buffer::from_text(
            None,
            "fn f() {
    g(1);
}
",
        );
        let pair = bracket_pair(&buffer, 0, 8).expect("outer brace");
        assert_eq!(pair.1, Pos::new(2, 0));
        let inner = bracket_pair(&buffer, 1, 5).expect("inner paren");
        assert_eq!(inner.1, Pos::new(1, 7));
    }

    #[test]
    fn ignores_non_bracket_carets() {
        let buffer = Buffer::from_text(
            None,
            "let x = 1;
",
        );
        assert!(bracket_pair(&buffer, 0, 4).is_none());
    }
    #[test]
    fn bracket_depths_track_nesting_and_skip_strings() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn main() {\n    let v = vec![1, 2];\n    println!(\")\");\n}\n",
        );
        let depths = line_depths(&buffer);
        assert_eq!(depths, [0, 1, 1, 1, 0]);
    }

    #[test]
    fn bracket_marks_colour_by_nesting() {
        let chars: Vec<char> = "a(b[c])".chars().collect();
        let (marks, end) = scan_brackets(&chars, 0);
        assert_eq!(marks, [(1, 0), (3, 1), (5, 1), (6, 0)]);
        assert_eq!(end, 0);
    }

    #[test]
    fn sticky_scopes_list_enclosing_blocks() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn outer() {\n    if a {\n        b();\n    }\n}\n",
        );
        let mut folds = FoldState::default();
        folds.ensure(&buffer);
        assert_eq!(folds.ancestors(2), [0, 1]);
        assert!(folds.ancestors(0).is_empty());
    }

    #[test]
    fn sticky_headers_pin_ancestors_and_skip_visible_headers() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn outer() {\n    if a {\n        b();\n    }\n}\n",
        );
        let mut folds = FoldState::default();
        folds.ensure(&buffer);
        // Both enclosing headers pin while line 2 scrolls past them.
        assert_eq!(sticky_scopes(&folds, 2, false, 2), [0, 1]);
        // A header whose own row is still at the top of the view stays there.
        assert_eq!(sticky_scopes(&folds, 1, false, 2), [0]);
        // Once clipped under the top edge, that header joins the band.
        assert_eq!(sticky_scopes(&folds, 1, true, 2), [0, 1]);
        // Body lines never pin themselves, clipped or not.
        assert_eq!(sticky_scopes(&folds, 2, true, 2), [0, 1]);
        // Zero turns sticky off; asking for more than two levels still caps.
        assert!(sticky_scopes(&folds, 2, true, 0).is_empty());
        assert_eq!(sticky_scopes(&folds, 2, true, 5), [0, 1]);
    }

    #[test]
    fn sticky_headers_cap_at_two_levels_in_deep_nesting() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn outer() {\n    if a {\n        while b {\n            c();\n        }\n    }\n}\n",
        );
        let mut folds = FoldState::default();
        folds.ensure(&buffer);
        assert_eq!(folds.ancestors(3), [0, 1, 2]);
        let pinned = sticky_scopes(&folds, 3, false, 9);
        assert_eq!(pinned, [1, 2], "only the two innermost levels pin");
    }

    #[test]
    fn whitespace_marks_place_dots_and_arrows_in_expanded_columns() {
        let chars: Vec<char> = "\tlet x = 1; // hi".chars().collect();
        let marks = whitespace_marks(&chars, 4, None);
        assert_eq!(
            marks,
            vec![
                (0, WhitespaceMark::Tab),
                (7, WhitespaceMark::Space),
                (9, WhitespaceMark::Space),
                (11, WhitespaceMark::Space),
                (14, WhitespaceMark::Space),
                (17, WhitespaceMark::Space),
            ]
        );
        // Selection restricts the marks to the selected char columns.
        let selected = whitespace_marks(&chars, 4, Some((5, 9)));
        assert_eq!(
            selected,
            vec![(9, WhitespaceMark::Space), (11, WhitespaceMark::Space)]
        );
        assert!(whitespace_marks(&chars, 4, Some((0, 0))).is_empty());
    }

    #[test]
    fn ruler_x_follows_the_column_and_horizontal_scroll() {
        assert_eq!(ruler_x(100.0, 600.0, 0, 8.0, 0.0), None, "0 = off");
        assert_eq!(ruler_x(100.0, 600.0, 50, 8.0, 0.0), Some(500.0));
        assert_eq!(ruler_x(100.0, 600.0, 50, 8.0, 120.0), Some(380.0));
        assert_eq!(
            ruler_x(100.0, 600.0, 100, 8.0, 0.0),
            None,
            "past the right edge the ruler is clipped away"
        );
    }

    #[test]
    fn sticky_fill_is_a_slight_tint_over_the_background() {
        let dark = crate::theme::DARK;
        let fill = sticky_fill(&dark);
        assert_ne!(fill, dark.bg);
        assert_ne!(fill, dark.surface_hi);
        assert!(fill.r() > dark.bg.r() && fill.r() < dark.surface_hi.r());
    }

    #[test]
    fn folds_survive_a_save_and_restore() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn outer() {\n    if a {\n        b();\n    }\n}\n",
        );
        let mut folds = FoldState::default();
        folds.ensure(&buffer);
        folds.toggle(0);
        let saved = folds.folded_lines();
        assert_eq!(saved, [0]);
        assert!(folds.take_dirty());
        let mut again = FoldState::default();
        again.ensure(&buffer);
        again.restore(&saved);
        assert!(again.is_folded(0));
        assert!(again.hidden(2));
        assert!(
            again.hidden(4),
            "the closing brace folds with the rest of the brace block"
        );
        assert_eq!(again.hidden_count(0), 4);
        assert_eq!(again.hiding_fold(3), Some(0));
        assert_eq!(again.total_rows(), 2);
    }

    #[test]
    fn fold_keys_collapse_and_expand_the_block_at_the_caret() {
        let mut buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn outer() {\n    if a {\n        b();\n    }\n}\n",
        );
        let mut view = ViewState::default();
        view.folds.ensure(&buffer);
        buffer.set_cursor(Pos::new(2, 4), false);
        let mods = egui::Modifiers {
            command: true,
            shift: true,
            ..Default::default()
        };
        run_keys(
            &mut buffer,
            &mut view,
            vec![egui::Event::Key {
                key: Key::OpenBracket,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            }],
        );
        assert!(
            view.folds.is_folded(1),
            "Ctrl+Shift+[ folds the innermost block around the caret"
        );
        assert!(view.folds.hidden(2));
        run_keys(
            &mut buffer,
            &mut view,
            vec![egui::Event::Key {
                key: Key::CloseBracket,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            }],
        );
        assert!(
            !view.folds.is_folded(1),
            "Ctrl+Shift+] unfolds the block around the caret"
        );
        assert!(!view.folds.hidden(2));
    }

    #[test]
    fn brace_folds_follow_matching_braces_not_indentation() {
        let buffer = Buffer::from_text(
            Some(std::path::PathBuf::from("a.rs")),
            "fn odd() {\n  let a = 1;\n        let b = 2;\n}\nafter();\n",
        );
        let mut folds = FoldState::default();
        folds.ensure(&buffer);
        assert_eq!(folds.fold_at(0), Some((0, 3)));
        folds.toggle(0);
        assert!(folds.hidden(1));
        assert!(folds.hidden(3));
        assert!(!folds.hidden(4));
    }

    #[test]
    fn bracket_colors_come_from_the_theme() {
        let theme = crate::theme::DARK;
        let colors: Vec<Color32> = (0..4).map(|d| bracket_color(&theme, d)).collect();
        for i in 0..colors.len() {
            for j in i + 1..colors.len() {
                assert_ne!(colors[i], colors[j], "depth {i} and {j} share a colour");
            }
        }
        assert_eq!(bracket_color(&theme, 4), colors[0], "colours cycle");
        assert_eq!(
            bracket_color(&crate::theme::LIGHT, 0),
            crate::theme::LIGHT.syn_num
        );
    }

    #[test]
    fn fold_pill_label_names_the_hidden_count() {
        assert_eq!(fold_pill_label(1), "⋯ 1 line");
        assert_eq!(fold_pill_label(4), "⋯ 4 lines");
    }

    fn rows_of(galley: &egui::Galley) -> Vec<String> {
        galley
            .rows
            .iter()
            .map(|row| row.glyphs.iter().map(|g| g.chr).collect::<String>())
            .collect()
    }

    #[test]
    fn word_wrap_breaks_at_word_boundaries() {
        let rows = wrap_rows(12.0);
        let chars: Vec<char> = "alpha beta gamma delta epsilon".chars().collect();
        let galley = rows.galley(&chars);
        assert_eq!(
            rows_of(&galley),
            vec!["alpha beta ", "gamma delta ", "epsilon"],
            "rows fill the width and break after the space before the next word"
        );
        for row in &galley.rows {
            assert!(
                row.rect().max.x <= rows.width + 1.0,
                "row overflows the wrap width: {:?} of {}",
                row.rect(),
                rows.width
            );
        }
    }

    #[test]
    fn word_wrap_breaks_after_punctuation_separators() {
        let rows = wrap_rows(8.0);
        let chars: Vec<char> = "some/path/to/file".chars().collect();
        let galley = rows.galley(&chars);
        assert_eq!(
            rows_of(&galley),
            vec!["some/", "path/to/", "file"],
            "a word is never cut where a separator fits"
        );
    }

    #[test]
    fn a_token_longer_than_the_row_breaks_inside_itself() {
        let rows = wrap_rows(10.0);
        let chars: Vec<char> = "short abcdefghijklmnop tail".chars().collect();
        assert_eq!(
            rows_of(&rows.galley(&chars)),
            vec!["short ", "abcdefghij", "klmnop ", "tail"],
            "only the oversized token is split, and only once it fills the row"
        );
        let unbreakable: Vec<char> = "abcdefghijklmnop".chars().collect();
        assert_eq!(
            rows_of(&rows.galley(&unbreakable)),
            vec!["abcdefghij", "klmnop"]
        );
    }

    #[test]
    fn wrapped_rows_repeat_the_lines_indentation() {
        let rows = wrap_rows(24.0);
        let chars: Vec<char> = "\tif value.matches(pattern) && other_value {"
            .chars()
            .collect();
        let galley = rows.galley(&chars);
        assert!(galley.rows.len() > 1, "the line wraps");
        let indent = rows.char_w * 4.0;
        assert_eq!(galley.rows[0].pos.x, 0.0);
        for row in &galley.rows[1..] {
            assert!(
                (row.pos.x - indent).abs() < 0.01,
                "continuation rows repeat the tab-expanded indent: {:?}",
                row.pos.x
            );
            assert!(
                row.rect().max.x <= rows.width + 0.01,
                "indented row overflows: {:?}",
                row.rect()
            );
        }
        let flat: Vec<char> = "if value.matches(pattern) && other_value {"
            .chars()
            .collect();
        for row in rows.galley(&flat).rows.iter().skip(1) {
            assert_eq!(
                row.pos.x, 0.0,
                "no leading whitespace, no continuation indent"
            );
        }
    }

    #[test]
    fn deep_indentation_is_capped_so_wrapped_text_keeps_room() {
        let rows = wrap_rows(20.0);
        let text = format!("{}let value = compute(alpha, beta, gamma);", " ".repeat(40));
        let chars: Vec<char> = text.chars().collect();
        let galley = rows.galley(&chars);
        assert!(galley.rows.len() > 2);
        let cap = rows.width * 0.4;
        for row in &galley.rows[1..] {
            assert!(
                (row.pos.x - cap).abs() < 0.5,
                "continuation indent is capped at 40% of the width: {:?}",
                row.pos.x
            );
        }
    }

    #[test]
    fn trailing_spaces_keep_their_cells_when_wrapping() {
        let rows = wrap_rows(10.0);
        let chars: Vec<char> = "alpha beta   ".chars().collect();
        let galley = rows.galley(&chars);
        let joined: String = rows_of(&galley).concat();
        assert_eq!(joined, "alpha beta   ", "no character is dropped");
        let total: usize = galley
            .rows
            .iter()
            .map(|r| usize::from(r.char_count_excluding_newline()))
            .sum();
        assert_eq!(total, chars.len());
        let end = galley.pos_from_cursor(egui::text::CCursor::new(chars.len()));
        let last = galley.rows.last().unwrap();
        assert!(
            end.min.y >= last.min_y() - 0.01,
            "the caret after the trailing spaces sits on the last row"
        );
    }

    #[test]
    fn selection_rectangles_follow_each_wrapped_row() {
        let rows = wrap_rows(16.0);
        let chars: Vec<char> = "\tlet total = alpha + beta;".chars().collect();
        let galley = rows.galley(&chars);
        assert!(galley.rows.len() >= 2, "the line wraps");
        let rects = range_rows(&galley, &chars, 0, chars.len());
        assert_eq!(
            rects.len(),
            galley.rows.len(),
            "a selection covers every wrapped row"
        );
        let indent = rows.char_w * 4.0;
        for (i, (x0, x1, y0, y1)) in rects.iter().enumerate() {
            let row = &galley.rows[i];
            assert!(
                (*y0 - row.min_y()).abs() < 0.01 && (*y1 - row.max_y()).abs() < 0.01,
                "row {i} rectangle covers the row's own band: {y0}..{y1} vs {}..{}",
                row.min_y(),
                row.max_y()
            );
            assert!(
                *y0 >= row.pos.y - 0.01 && *y1 <= row.pos.y + row.size.y + 0.01,
                "row {i} rectangle stays inside its row"
            );
            assert!(*x1 <= rows.width + 1.0, "row {i} rectangle overflows: {x1}");
            if i > 0 {
                assert!(
                    *x0 >= indent - 0.01,
                    "row {i} rectangle starts at the continuation indent: {x0}"
                );
            }
        }
        let first = range_rows(&galley, &chars, 0, 4);
        assert!(
            !first.is_empty() && first.iter().all(|r| r.2 < rows.row_h),
            "a selection in the first word stays on the first row"
        );
    }

    #[test]
    fn hit_testing_and_the_caret_agree_on_wrapped_rows() {
        let rows = wrap_rows(16.0);
        let chars: Vec<char> = "\tlet answer = compute(alpha, beta);".chars().collect();
        let map = char_map(&chars, 4);
        let galley = rows.galley(&chars);
        assert!(galley.rows.len() >= 2, "the line wraps");
        for col in 0..chars.len() {
            let exp = map[col];
            let (row, x) = caret_row(&galley, exp, true);
            let placed = &galley.rows[row];
            let probe = vec2(
                placed.pos.x + x + rows.char_w * 0.25,
                (placed.min_y() + placed.max_y()) * 0.5,
            );
            let hit: usize = galley.cursor_from_pos(probe).index.into();
            assert_eq!(
                hit, exp,
                "clicking on the caret's own cell lands on column {col} (row {row})"
            );
        }
    }

    #[test]
    fn wrap_layout_heights_match_the_painted_wrapped_rows() {
        let ctx = context();
        let font = crate::theme::mono_font(12.5);
        let (row_h, char_w) = ctx.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
        let row_h = row_h.max(10.0);
        let char_w = char_w.max(4.0);
        let text = "fn main() {\n\tlet total = arguments.into_iter().filter(|a| a.valid()).fold(0, |acc, a| acc + a.value());\n    short\n}\n";
        let buffer = Buffer::from_text(Some(std::path::PathBuf::from("wrap.rs")), text);
        let folds = FoldState::default();
        let width = char_w * 30.0 + 0.5;
        let layout = build_wrap(&ctx, &buffer, &font, width, 12.5, row_h, &folds, char_w);
        let spans = vec![Vec::new(); buffer.line_count()];
        for line in 0..buffer.line_count() {
            let painted = line_galley(
                &ctx,
                &buffer,
                &spans,
                line,
                &crate::theme::DARK,
                &font,
                row_h,
                width,
                char_w,
            );
            let want = painted.size().y.max(row_h);
            assert!(
                (layout.heights()[line] - want).abs() <= 0.51,
                "line {line}: cached height {} but painted rows {} need {want}",
                layout.heights()[line],
                painted.rows.len()
            );
        }
        assert!(layout.heights()[1] > row_h * 1.5, "the long line wraps");
        assert!(
            (layout.heights()[2] - row_h).abs() <= 0.51,
            "short line keeps one row"
        );
    }

    #[test]
    fn ctrl_f_and_ctrl_h_open_the_widget_with_the_right_field_focused() {
        let mut b = Buffer::from_text(None, "let total = count + count;\nlet other = 1;");
        b.set_cursor(Pos::new(0, 6), false);
        let mut view = ViewState::default();
        // Ctrl+F: Find focused, Replace collapsed, query seeded from the word.
        view.open_find(&b, false);
        assert!(view.find_open && view.find_focus);
        assert!(!view.replace_open && !view.replace_focus);
        assert_eq!(view.find_query, "total", "the word under the caret seeds Find");
        assert!(view.find_typing, "the editor must not steal focus back");
        // Ctrl+H: Replace row open with focus in the Replace field.
        let mut view = ViewState::default();
        view.open_find(&b, true);
        assert!(view.find_open && view.replace_open);
        assert!(view.replace_focus && !view.find_focus);
        assert_eq!(view.find_query, "total");
        // Escape closes and hands the keyboard back to the editor.
        view.close_find();
        assert!(!view.find_open && !view.replace_open);
        assert!(!view.find_focus && !view.replace_focus && !view.find_typing);
        assert!(view.want_focus, "closing returns focus to the editor");
    }

    #[test]
    fn find_seeds_from_a_selection_but_skips_multiline_ones() {
        let mut b = Buffer::from_text(None, "alpha beta\ngamma alpha");
        b.set_cursor(Pos::new(0, 0), false);
        b.set_cursor(Pos::new(0, 5), true);
        assert_eq!(find_seed(&b), Some("alpha".to_string()));
        b.set_cursor(Pos::new(0, 2), false);
        b.set_cursor(Pos::new(1, 3), true);
        assert_eq!(
            find_seed(&b),
            Some("gamma".to_string()),
            "a multiline selection falls back to the word under the caret"
        );
        let mut empty = Buffer::from_text(None, "   ");
        empty.set_cursor(Pos::new(0, 1), false);
        assert_eq!(find_seed(&empty), None);
    }

    #[test]
    fn find_count_reads_n_of_m_or_no_results() {
        assert_eq!(find_count_text("", 0, 0), "");
        assert_eq!(find_count_text("id", 0, 0), "No results");
        assert_eq!(find_count_text("id", 0, 3), "1 of 3");
        assert_eq!(find_count_text("id", 2, 3), "3 of 3");
        assert_eq!(
            find_count_text("id", 9, 3),
            "3 of 3",
            "a stale index never prints past the total"
        );
    }

    #[test]
    fn find_navigation_wraps_at_both_ends() {
        let mut b = Buffer::from_text(None, "id one\nid two\nid three");
        let mut view = ViewState::default();
        view.find_query = "id".into();
        assert_eq!(find_matches(&b, &mut view).len(), 3);
        assert!(step_find(&mut b, &mut view, -1));
        assert_eq!(view.find_index, 2, "previous from the first wraps to the last");
        assert_eq!(b.selected_text(), "id");
        assert_eq!(b.selection().unwrap().0.line, 2);
        assert!(step_find(&mut b, &mut view, 1));
        assert_eq!(view.find_index, 0, "next from the last wraps to the first");
        assert_eq!(b.selection().unwrap().0.line, 0);
        assert!(step_find(&mut b, &mut view, 1));
        assert_eq!(view.find_index, 1);
        let mut none = ViewState::default();
        assert!(!step_find(&mut b, &mut none, 1));
    }

    #[test]
    fn replace_single_steps_on_and_replace_all_rewrites_every_match() {
        let mut b = Buffer::from_text(None, "let id = id + id;\nid");
        let mut view = ViewState::default();
        view.find_query = "id".into();
        view.replace_text = "key".into();
        assert_eq!(find_matches(&b, &mut view).len(), 4);
        assert!(replace_current(&mut b, &mut view, 18.0, 400.0));
        assert_eq!(
            b.text(),
            "let key = id + id;\nid",
            "only the current match is replaced"
        );
        assert_eq!(view.find_matches.len(), 3);
        assert_eq!(view.find_index, 0, "the next match takes the same slot");
        assert_eq!(b.selected_text(), "id");
        assert_eq!(b.selection().unwrap().0.col, 10);
        let all = replace_all_find(&mut b, &mut view, 18.0, 400.0);
        assert_eq!(all, 3);
        assert_eq!(b.text(), "let key = key + key;\nkey");
        assert!(view.find_matches.is_empty());
        assert_eq!(view.find_index, 0);
    }

    #[test]
    fn replace_single_wraps_to_the_first_match_after_the_last() {
        let mut b = Buffer::from_text(None, "id id");
        let mut view = ViewState::default();
        view.find_query = "id".into();
        view.replace_text = "x".into();
        find_matches(&b, &mut view);
        view.find_index = 1;
        assert!(replace_current(&mut b, &mut view, 18.0, 400.0));
        assert_eq!(b.text(), "id x");
        assert_eq!(view.find_index, 0);
        assert_eq!(b.selection().unwrap().0.col, 0);
        assert!(replace_current(&mut b, &mut view, 18.0, 400.0));
        assert_eq!(b.text(), "x x");
        assert!(view.find_matches.is_empty());
    }

    #[test]
    fn find_card_geometry_centres_icon_toggles_and_controls_on_the_row() {
        for editor in [
            Rect::from_min_size(pos2(0.0, 36.0), vec2(1280.0, 660.0)),
            Rect::from_min_size(pos2(248.0, 36.0), vec2(752.0, 560.0)),
        ] {
            let right_w = FIND_COUNT_W + 6.0 + 3.0 * FIND_SQUARE + 2.0 * FIND_GAP;
            let lay = find_bar_layout(editor, 280.0, right_w);
            let row_cy = lay.row1.center().y;
            assert!(
                (lay.icon.center().y - row_cy).abs() < 0.01,
                "the magnifier sits on the text row's centre line"
            );
            assert!((lay.field.center().y - row_cy).abs() < 0.01);
            assert_eq!(lay.field.height(), FIND_ROW_H);
            assert!((lay.input.center().y - row_cy).abs() < 0.01);
            for t in lay.toggles {
                assert_eq!(t.size(), vec2(FIND_SQUARE, FIND_SQUARE));
                assert!((t.center().y - row_cy).abs() < 0.01, "toggle centred");
            }
            assert_eq!(
                lay.toggles[1].left() - lay.toggles[0].right(),
                FIND_GAP,
                "toggles sit on 4px gaps"
            );
            assert_eq!(
                lay.toggles[2].left() - lay.toggles[1].right(),
                FIND_GAP
            );
            for (name, r) in [
                ("count", lay.count),
                ("prev", lay.prev),
                ("next", lay.next),
                ("close", lay.close),
            ] {
                assert!(
                    (r.center().y - row_cy).abs() < 0.01,
                    "{name} is vertically centred on the row"
                );
            }
            assert!(
                lay.row1.top() >= editor.top() + FIND_PAD,
                "the card stays inside the editor, never over the tab strip"
            );
            assert!(lay.close.right() <= lay.row1.right() + 0.01);
            assert!(lay.field.right() < lay.count.left(), "controls clear the field");
        }
    }

    fn selected(buffer: &mut Buffer, from: Pos, to: Pos) {
        buffer.set_cursor(from, false);
        buffer.set_cursor(to, true);
    }

    fn cmd_key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn copy_event_copies_the_selected_text_without_editing() {
        let mut buffer = Buffer::from_text(Some(std::path::PathBuf::from("a.txt")), "hello world");
        let mut view = ViewState::default();
        selected(&mut buffer, Pos::new(0, 6), Pos::new(0, 11));
        let copied = clipboard_from_keys(&mut buffer, &mut view, vec![egui::Event::Copy], None);
        assert_eq!(copied, vec!["world".to_string()]);
        assert_eq!(buffer.text(), "hello world");
    }

    #[test]
    fn copy_event_spans_lines() {
        let mut buffer = Buffer::from_text(Some(std::path::PathBuf::from("a.txt")), "one\ntwo");
        let mut view = ViewState::default();
        selected(&mut buffer, Pos::new(0, 1), Pos::new(1, 2));
        let copied = clipboard_from_keys(&mut buffer, &mut view, vec![egui::Event::Copy], None);
        assert_eq!(copied, vec!["ne\ntw".to_string()]);
    }

    #[test]
    fn a_lone_caret_copies_nothing() {
        let mut buffer = Buffer::from_text(Some(std::path::PathBuf::from("a.txt")), "one\ntwo");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(1, 1), false);
        let copied = clipboard_from_keys(
            &mut buffer,
            &mut view,
            vec![egui::Event::Copy, cmd_key(Key::C)],
            None,
        );
        assert!(copied.is_empty(), "no selection means no clipboard write");
        assert_eq!(buffer.text(), "one\ntwo");
    }

    #[test]
    fn cut_event_copies_and_removes_the_selection() {
        let mut buffer = Buffer::from_text(Some(std::path::PathBuf::from("a.txt")), "hello world");
        let mut view = ViewState::default();
        selected(&mut buffer, Pos::new(0, 6), Pos::new(0, 11));
        let copied = clipboard_from_keys(&mut buffer, &mut view, vec![egui::Event::Cut], None);
        assert_eq!(copied, vec!["world".to_string()]);
        assert_eq!(buffer.text(), "hello ");
        assert_eq!(buffer.cursor, Pos::new(0, 6));
    }

    #[test]
    fn cutting_with_nothing_selected_keeps_the_line() {
        let mut buffer = Buffer::from_text(Some(std::path::PathBuf::from("a.txt")), "one\ntwo");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 2), false);
        let copied = clipboard_from_keys(
            &mut buffer,
            &mut view,
            vec![egui::Event::Cut, cmd_key(Key::X)],
            None,
        );
        assert!(copied.is_empty(), "no selection means no clipboard write");
        assert_eq!(buffer.text(), "one\ntwo");
    }

    #[test]
    fn paste_event_replaces_the_selection_and_inserts_at_the_caret() {
        let mut buffer = Buffer::from_text(Some(std::path::PathBuf::from("a.txt")), "hello world");
        let mut view = ViewState::default();
        selected(&mut buffer, Pos::new(0, 6), Pos::new(0, 11));
        clipboard_from_keys(
            &mut buffer,
            &mut view,
            vec![egui::Event::Paste("there".to_string())],
            None,
        );
        assert_eq!(buffer.text(), "hello there");
        buffer.set_cursor(Pos::new(0, 11), false);
        clipboard_from_keys(
            &mut buffer,
            &mut view,
            vec![egui::Event::Paste("!".to_string())],
            None,
        );
        assert_eq!(buffer.text(), "hello there!");
        assert_eq!(buffer.cursor, Pos::new(0, 12));
    }

    #[test]
    fn multi_cursor_copy_takes_every_selection() {
        let mut buffer =
            Buffer::from_text(Some(std::path::PathBuf::from("a.rs")), "foo bar\nfoo baz");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 0), false);
        buffer.select_word();
        assert!(buffer.add_next_occurrence());
        assert!(buffer.multi());
        let copied = clipboard_from_keys(&mut buffer, &mut view, vec![egui::Event::Copy], None);
        assert_eq!(copied, vec!["foo\nfoo".to_string()]);
        assert_eq!(buffer.text(), "foo bar\nfoo baz");
    }

    #[test]
    fn multi_cursor_cut_removes_every_selection() {
        let mut buffer =
            Buffer::from_text(Some(std::path::PathBuf::from("a.rs")), "foo bar\nfoo baz");
        let mut view = ViewState::default();
        buffer.set_cursor(Pos::new(0, 0), false);
        buffer.select_word();
        assert!(buffer.add_next_occurrence());
        let copied = clipboard_from_keys(&mut buffer, &mut view, vec![egui::Event::Cut], None);
        assert_eq!(copied, vec!["foo\nfoo".to_string()]);
        assert_eq!(buffer.text(), " bar\n baz");
    }

    #[test]
    fn widget_copy_and_cut_events_reach_the_clipboard() {
        let ctx = context();
        let mut file = OpenFile::new(Buffer::from_text(
            Some(std::path::PathBuf::from("copy.txt")),
            "hello world",
        ));
        selected(&mut file.buffer, Pos::new(0, 6), Pos::new(0, 11));
        file.view.want_focus = true;
        draw(&ctx, &mut file, Vec::new());
        let copied = draw_copy(&ctx, &mut file, vec![egui::Event::Copy]);
        assert_eq!(copied, vec!["world".to_string()]);
        let copied = draw_copy(&ctx, &mut file, vec![egui::Event::Cut]);
        assert_eq!(copied, vec!["world".to_string()]);
        assert_eq!(file.buffer.text(), "hello ");
    }
}
