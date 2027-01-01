//! Settings, in the shape VS Code taught everyone: one searchable list, a
//! category rail on the left, and one row per setting with its value on the
//! right. Opening settings takes over the editor area the way a settings tab
//! does in VS Code, so the sidebar and the agent panel stay where they are.

use crate::agent::types::{AgentStatus, Profile, Usage};
use crate::config::Settings;
use crate::icons::{self, Icon};
use crate::notify;
use crate::theme::{self, Theme};
use crate::update::{Phase, Updater};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Layout, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

#[derive(Default)]
pub struct SettingsAction {
    pub edited: bool,
    pub restart: bool,
    pub refresh: bool,
    pub sign_in: bool,
    pub sign_in_again: bool,
    pub sign_out: bool,
    pub test_sound: bool,
    pub add_model: bool,
    pub add_provider: bool,
    pub check_updates: bool,
    pub install_update: bool,
    pub open_releases: bool,
    pub install_shell: bool,
    pub uninstall_shell: bool,
    pub open_tasks_json: bool,
    pub open_settings_json: bool,
    pub open_workspace_settings_json: bool,
    pub import_theme: bool,
    /// Stored theme key to delete from the themes folder.
    pub remove_theme: Option<String>,
    pub close: bool,
}

/// Which settings file the view is editing: the user's, or the folder's
/// `.oxicode/settings.json`, exactly like VS Code's two settings tabs.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    User,
    Workspace,
}

impl Scope {
    fn label(self) -> &'static str {
        match self {
            Scope::User => "User",
            Scope::Workspace => "Workspace",
        }
    }
}

/// The categories in the left rail, in VS Code's order and wording.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// One page for the things people reach for first: font, size, indentation,
    /// theme and accent.
    EditorFonts,
    #[default]
    TextEditor,
    Workbench,
    Window,
    Features,
    Application,
    SystemIntegration,
    /// File associations and exclude patterns for search and indexing.
    Workspace,
    Keybindings,
    /// Log file location, recent log lines and the diagnostics export.
    Diagnostics,
}

impl Page {
    const ALL: [Page; 10] = [
        Page::EditorFonts,
        Page::TextEditor,
        Page::Workbench,
        Page::Window,
        Page::Features,
        Page::Application,
        Page::SystemIntegration,
        Page::Workspace,
        Page::Keybindings,
        Page::Diagnostics,
    ];

    fn label(self) -> &'static str {
        match self {
            Page::EditorFonts => "Editor & Fonts",
            Page::TextEditor => "Text Editor",
            Page::Workbench => "Workbench",
            Page::Window => "Window",
            Page::Features => "Features",
            Page::Application => "Application",
            Page::SystemIntegration => "System Integration",
            Page::Workspace => "Workspace & Files",
            Page::Keybindings => "Keyboard Shortcuts",
            Page::Diagnostics => "Diagnostics & Logs",
        }
    }

    fn index(self) -> usize {
        Page::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

pub struct View<'a> {
    pub status: &'a AgentStatus,
    pub has_workspace: bool,
    /// Values a row compares against for its "modified" mark and resets to:
    /// the shipped defaults on the User tab, the user's own values on the
    /// Workspace tab.
    pub baseline: &'a Settings,
    pub model_label: &'a str,
    pub usage: Usage,
    pub profile: Option<&'a Profile>,
    pub update: &'a Updater,
}

/// Title strip of the settings tab.
const TAB_H: f32 = 35.0;
/// The fixed header rows: the search field, then the row that holds the
/// User / Workspace scope tabs with the JSON buttons (the buttons wrap onto
/// their own row when the pane is too narrow to hold them side by side).
const SEARCH_H: f32 = 44.0;
const SCOPE_H: f32 = 34.0;
/// The note shown when the workspace settings file overrides the user's.
const NOTE_H: f32 = 20.0;
/// Width of the category rail.
const TOC_W: f32 = 190.0;
/// Slimmer rail for a narrow editor pane, so the rows still have room.
const TOC_NARROW_W: f32 = 156.0;
/// Below this body width the rail collapses to a page picker on the scope row.
const RAIL_MIN_W: f32 = 420.0;
/// Left inset of a setting's text, matching VS Code's content gutter.
const PAD: f32 = 20.0;
/// Gap between the text column and the control column's right edge.
const EDGE: f32 = 20.0;
/// Width of the right-hand control column: every row's control sits in this
/// zone, so the right edges line up from page to page. It shrinks with the
/// pane, never below `MIN_CONTROL_W` above `STACK_ROW_W` (where the control
/// wraps under its description instead).
const CONTROL_W: f32 = 300.0;
const MIN_CONTROL_W: f32 = 200.0;
const MIN_TEXT_W: f32 = 220.0;

/// Width of the category rail for a body of `body_w` pixels. Always positive
/// above the compact threshold; below it the rail becomes a dropdown.
fn rail_width(body_w: f32) -> f32 {
    if body_w >= 760.0 {
        TOC_W
    } else if body_w >= RAIL_MIN_W {
        TOC_NARROW_W
    } else {
        0.0
    }
}

/// Below this row width the control wraps under its description and spans the
/// full row, so a narrow pane never leaves an empty right-hand column.
const STACK_ROW_W: f32 = 520.0;

/// Width of the right-hand control column for a row of `row_w` pixels.
fn control_column_w(row_w: f32) -> f32 {
    if row_w < STACK_ROW_W {
        (row_w - PAD * 2.0).clamp(140.0, CONTROL_W)
    } else {
        (row_w - PAD * 2.0 - 30.0 - MIN_TEXT_W).clamp(MIN_CONTROL_W, CONTROL_W)
    }
}

/// Width of a scope tab painted by `scope_tabs`.
fn scope_tab_w(ui: &Ui, theme: &Theme, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(label.to_owned(), theme::ui_font(13.0), theme.text)
        .size()
        .x
        + 24.0
}

/// Combined width of the User / Workspace tabs.
fn scope_tabs_width(ui: &Ui, theme: &Theme) -> f32 {
    scope_tab_w(ui, theme, "User") + scope_tab_w(ui, theme, "Workspace")
}

/// The note shown above the settings list when the workspace overrides keys.
fn override_note(overrides: usize) -> Option<String> {
    if overrides == 0 {
        None
    } else if overrides == 1 {
        Some("1 setting is overridden by .oxicode/settings.json".to_string())
    } else {
        Some(format!(
            "{overrides} settings are overridden by .oxicode/settings.json"
        ))
    }
}

/// Width of a secondary/ghost button painted with `label`, matching
/// `crate::ui::button`'s padding.
fn button_label_w(ui: &Ui, theme: &Theme, label: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::ui_medium(12.0), theme.text);
    galley.size().x + 22.0
}
/// Widest the settings list grows, so a 2000px editor does not stretch a row
/// across the whole window.
const CONTENT_MAX_W: f32 = 1040.0;
/// Fixed keybinding control widths: chord field, Rebind button, Reset slot and
/// the conflict note. Fixed so the chords line up vertically like a table.
const CHORD_W: f32 = 112.0;
const REBIND_W: f32 = 64.0;
const RESET_W: f32 = 50.0;
const CONFLICT_W: f32 = 52.0;

/// Cross-frame state: the query, the pending scroll jump and where each
/// section started last frame.
#[derive(Clone, Default)]
struct State {
    query: String,
    focus_search: bool,
    offset: f32,
    sections: Vec<(Page, f32)>,
    jump: Option<Page>,
    counts: [usize; 10],
    total: usize,
    /// Action id whose shortcut is waiting for the next key chord.
    capture: Option<String>,
    /// Which category the rail last settled on, so a change made outside the
    /// view (the update badge opening Application) still scrolls there.
    applied: Option<Page>,
}

fn state_id() -> egui::Id {
    egui::Id::unique("settings-state")
}

fn override_count_id() -> egui::Id {
    egui::Id::unique("oxicode.settings.workspace_overrides")
}

/// How many setting keys the open workspace's `.oxicode/settings.json`
/// overrides, for the note above the settings list.
pub fn set_workspace_override_count(ctx: &egui::Context, count: usize) {
    ctx.data_mut(|d| d.insert_temp(override_count_id(), count));
}

/// True while a shortcut row is waiting for its next key chord, so the app's
/// global shortcut handler stays out of the way.
pub fn capturing(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<State>(state_id())
            .is_some_and(|st| st.capture.is_some())
    })
}

pub fn show(
    ui: &mut Ui,
    settings: &mut Settings,
    view: View<'_>,
    page: &mut Page,
    scope: &mut Scope,
    theme: &Theme,
) -> SettingsAction {
    show_impl(ui, settings, view, page, scope, theme, true)
}

/// Settings as an editor tab: the editor tab strip already carries the
/// "Settings" tab and its close control, so this variant skips the view's own
/// title strip and keeps the search box and pages.
pub fn show_tab(
    ui: &mut Ui,
    settings: &mut Settings,
    view: View<'_>,
    page: &mut Page,
    scope: &mut Scope,
    theme: &Theme,
) -> SettingsAction {
    show_impl(ui, settings, view, page, scope, theme, false)
}

fn show_impl(
    ui: &mut Ui,
    settings: &mut Settings,
    view: View<'_>,
    page: &mut Page,
    scope: &mut Scope,
    theme: &Theme,
    with_tab: bool,
) -> SettingsAction {
    let View {
        status,
        has_workspace,
        baseline,
        model_label,
        usage,
        profile,
        update,
    } = view;
    let mut action = SettingsAction::default();
    let ctx = ui.ctx().clone();
    let mut st = ctx.data(|d| d.get_temp::<State>(state_id()).unwrap_or_default());
    let was_capturing = st.capture.is_some();
    if let Some(id) = st.capture.clone() {
        let captured = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        if let Some((key, modifiers)) = captured {
            st.capture = None;
            if key != egui::Key::Escape {
                let chord = crate::keymap::chord_from_event(&modifiers, key);
                let text = crate::keymap::format_chord(&chord);
                let default = crate::keymap::action(&id)
                    .map(|a| a.default)
                    .unwrap_or_default();
                if text.eq_ignore_ascii_case(default) {
                    settings.keybindings.remove(&id);
                } else {
                    settings.keybindings.insert(id.clone(), text);
                }
                action.edited = true;
            }
            ctx.request_repaint();
        }
    }
    if !was_capturing && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        action.close = true;
    }
    if st.applied != Some(*page) {
        st.jump = Some(*page);
    }

    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, theme.bg);

    let tab_h = if with_tab { TAB_H } else { 0.0 };
    let tab_rect = egui::Rect::from_min_max(full.min, pos2(full.right(), full.top() + tab_h));
    if with_tab {
        settings_tab(ui, tab_rect, theme, &mut action);
    }
    let rail_w = rail_width(full.width());

    // ── Fixed header: the search field, the scope tabs and the JSON buttons.
    // It never scrolls; the list below is clipped at the divider so a scrolled
    // row can never paint under or behind it.
    let mut y = tab_rect.bottom();
    let search_rect =
        egui::Rect::from_min_max(pos2(full.left(), y), pos2(full.right(), y + SEARCH_H));
    y += SEARCH_H;
    let inner_w = (full.width() - PAD * 2.0).max(0.0);
    let tabs_w = scope_tabs_width(ui, theme);
    let picker_w = if rail_w <= 0.0 {
        170.0f32.min((inner_w - tabs_w - 16.0).max(60.0))
    } else {
        0.0
    };
    let scope_line_w = tabs_w + if picker_w > 0.0 { 12.0 + picker_w } else { 0.0 };
    let buttons_w = button_label_w(ui, theme, "Open Workspace Settings (JSON)")
        + button_label_w(ui, theme, "Open Settings (JSON)")
        + 8.0;
    let buttons_inline = scope_line_w + 16.0 + buttons_w <= inner_w;
    let scope_rect =
        egui::Rect::from_min_max(pos2(full.left(), y), pos2(full.right(), y + SCOPE_H));
    y += SCOPE_H;
    let mut button_rects: Vec<egui::Rect> = Vec::new();
    if buttons_inline {
        button_rects.push(scope_rect);
    } else {
        let rows = if buttons_w <= inner_w { 1 } else { 2 };
        for _ in 0..rows {
            button_rects.push(egui::Rect::from_min_max(
                pos2(full.left(), y),
                pos2(full.right(), y + SCOPE_H),
            ));
            y += SCOPE_H;
        }
    }
    let overrides = ctx.data(|d| d.get_temp::<usize>(override_count_id()).unwrap_or(0));
    let note_text = override_note(overrides);
    let note_rect = note_text.as_ref().map(|_| {
        let rect = egui::Rect::from_min_max(pos2(full.left(), y), pos2(full.right(), y + NOTE_H));
        y += NOTE_H;
        rect
    });
    let header_bottom = y;
    ui.painter().line_segment(
        [
            pos2(full.left(), header_bottom),
            pos2(full.right(), header_bottom),
        ],
        Stroke::new(1.0, theme.border),
    );
    let body = egui::Rect::from_min_max(pos2(full.left(), header_bottom + 1.0), full.max);

    let query_changed = search_row(ui, search_rect, theme, &mut st, &mut action);
    let was = *scope;
    let tabs_end = scope_tabs(
        ui,
        scope_rect,
        theme,
        full.left() + PAD,
        scope,
        has_workspace,
    );
    if rail_w <= 0.0 {
        // Compact pane: the rail collapses into a page picker on the scope
        // row so every category stays reachable.
        let labels: Vec<&str> = Page::ALL.iter().map(|p| p.label()).collect();
        let index = page.index();
        let x = (tabs_end + 8.0).max(scope_rect.right() - PAD - picker_w);
        let w = (scope_rect.right() - PAD - x).max(60.0);
        let pick = egui::Rect::from_min_size(
            pos2(x, scope_rect.top() + 4.0),
            vec2(w, scope_rect.height() - 8.0),
        );
        let mut pick_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(pick)
                .layout(Layout::left_to_right(egui::Align::Min)),
        );
        if let Some(picked) = dropdown_in(
            &mut pick_ui,
            theme,
            "settings-page-picker",
            &labels,
            index,
            pick,
            w,
        ) {
            let target = Page::ALL[picked];
            if target != *page {
                *page = target;
                st.jump = Some(target);
            }
        }
    }
    let settings_button = ("Open Settings (JSON)", false);
    let workspace_button = ("Open Workspace Settings (JSON)", true);
    match button_rects.as_slice() {
        [single] => json_buttons(
            ui,
            *single,
            theme,
            &[workspace_button, settings_button],
            &mut action,
        ),
        [first, second, ..] => {
            json_buttons(ui, *first, theme, &[settings_button], &mut action);
            json_buttons(ui, *second, theme, &[workspace_button], &mut action);
        }
        [] => {}
    }
    if let (Some(rect), Some(text)) = (note_rect, note_text) {
        ui.painter().text(
            pos2(rect.left() + PAD, rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::design::ellipsize(&text, rect.width() - PAD * 2.0, 5.6),
            theme::ui_font(11.5),
            theme.text_dim,
        );
    }
    if *scope != was {
        st.offset = 0.0;
        st.jump = Some(Page::ALL[0]);
        *page = Page::ALL[0];
    }
    if query_changed {
        st.offset = 0.0;
        st.jump = Some(Page::ALL[0]);
        *page = Page::ALL[0];
    }

    let defaults = baseline;
    let searching = !st.query.is_empty();

    // Pass one while searching: count matches per category without painting
    // anything, so empty sections stay out of the rail and the list.
    let mut counts = [0usize; 10];
    if searching {
        let mut dry = Rows::counting(&st.query);
        let mut sink = SettingsAction::default();
        let mut mark = 0usize;
        editor_fonts(ui, settings, defaults, theme, &mut dry, &mut sink);
        counts[0] = dry.total - mark;
        mark = dry.total;
        text_editor(ui, settings, defaults, theme, &mut dry, &mut sink);
        counts[1] = dry.total - mark;
        mark = dry.total;
        workbench(ui, settings, defaults, theme, &mut dry, &mut sink);
        counts[2] = dry.total - mark;
        mark = dry.total;
        window(ui, settings, defaults, theme, &mut dry, &mut sink);
        counts[3] = dry.total - mark;
        mark = dry.total;
        features(ui, settings, defaults, theme, &mut dry, &mut sink);
        counts[4] = dry.total - mark;
        mark = dry.total;
        application(
            ui,
            settings,
            defaults,
            status,
            model_label,
            usage,
            profile,
            update,
            theme,
            &mut dry,
            &mut sink,
        );
        counts[5] = dry.total - mark;
        mark = dry.total;
        system_integration(ui, theme, &mut dry, &mut sink);
        counts[6] = dry.total - mark;
        mark = dry.total;
        workspace_files(ui, settings, defaults, theme, &mut dry, &mut sink);
        counts[7] = dry.total - mark;
        mark = dry.total;
        keybindings(
            ui,
            settings,
            defaults,
            theme,
            &mut dry,
            &mut sink,
            &mut st.capture,
        );
        counts[8] = dry.total - mark;
        mark = dry.total;
        diagnostics(ui, theme, &mut dry);
        counts[9] = dry.total - mark;
        st.counts = counts;
        st.total = dry.total;
    }

    // ── Category rail. Visible at every width above the compact threshold
    // (a really narrow pane collapses it to the page picker on the scope row).
    if rail_w > 0.0 {
        let toc = egui::Rect::from_min_max(body.min, pos2(body.left() + rail_w, body.bottom()));
        ui.painter().rect_filled(toc, 0.0, theme.bg);
        ui.painter().line_segment(
            [
                pos2(toc.right(), toc.top()),
                pos2(toc.right(), toc.bottom()),
            ],
            Stroke::new(1.0, theme.border_soft),
        );
        let inner = egui::Rect::from_min_max(
            pos2(toc.left() + 8.0, toc.top() + 10.0),
            pos2(
                toc.right() - 4.0,
                (toc.bottom() - 10.0).max(toc.top() + 20.0),
            ),
        );
        let mut toc_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(egui::Align::Min)),
        );
        toc_ui.spacing_mut().item_spacing.y = 0.0;
        let toc_scroll = crate::ui::vscroll(&mut toc_ui, "settings-rail")
            .auto_shrink([false, false])
            .max_height(inner.height());
        toc_scroll.show(&mut toc_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(ui.available_width());
            for candidate in Page::ALL {
                let count = counts[candidate.index()];
                if searching && count == 0 {
                    continue;
                }
                if toc_item(
                    ui,
                    theme,
                    candidate,
                    *page,
                    if searching { Some(count) } else { None },
                )
                .clicked()
                {
                    *page = candidate;
                    st.jump = Some(candidate);
                }
            }
        });
    }

    // ── The list itself. It starts right below the header divider and the
    // scroll viewport is clipped to the content rectangle, so scrolled rows
    // stop at the header edge instead of sliding under it.
    let list_rect = egui::Rect::from_min_max(
        pos2(
            body.left() + if rail_w > 0.0 { rail_w + 1.0 } else { 0.0 },
            body.top(),
        ),
        body.max,
    );
    let content = list_rect;
    let mut content_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    content_ui.set_clip_rect(content.intersect(ui.clip_rect()));
    content_ui.spacing_mut().item_spacing.y = 0.0;
    if searching {
        content_ui.add_space(12.0);
        let text = if st.total == 1 {
            "1 setting found".to_string()
        } else {
            format!("{} settings found", st.total)
        };
        content_ui.horizontal(|ui| {
            ui.add_space(PAD);
            ui.label(RichText::new(text).size(12.0).color(theme.text_faint));
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(EDGE);
                if crate::ui::ghost_button(ui, "Clear Search", theme).clicked() {
                    st.query.clear();
                    st.jump = Some(Page::ALL[0]);
                }
            });
        });
    }

    let mut rows = Rows::new(&st.query);
    let mut scroll = crate::ui::vscroll(&mut content_ui, "settings-list")
        .auto_shrink([false, false])
        .max_height(content_ui.available_height());
    if st.query.is_empty() {
        if let Some(target) = st.jump.take() {
            let wanted = st
                .sections
                .iter()
                .find(|(p, _)| *p == target)
                .map(|(_, y)| *y)
                .unwrap_or(0.0);
            scroll = scroll.vertical_scroll_offset(wanted.max(0.0));
        }
    } else {
        st.jump = None;
    }

    let mut sections: Vec<(Page, f32)> = Vec::new();
    let out = scroll.show(&mut content_ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width().min(CONTENT_MAX_W);
        ui.set_width(width);
        ui.add_space(6.0);
        let origin = ui.cursor().top();
        let mut heading = |ui: &mut Ui, page: Page| {
            sections.push((page, ui.cursor().top() - origin));
            section_header(ui, theme, page.label());
        };
        let shown = |index: usize| !searching || counts[index] > 0;

        if shown(0) {
            heading(ui, Page::EditorFonts);
            editor_fonts(ui, settings, defaults, theme, &mut rows, &mut action);
        }
        if shown(1) {
            heading(ui, Page::TextEditor);
            text_editor(ui, settings, defaults, theme, &mut rows, &mut action);
        }
        if shown(2) {
            heading(ui, Page::Workbench);
            workbench(ui, settings, defaults, theme, &mut rows, &mut action);
        }
        if shown(3) {
            heading(ui, Page::Window);
            window(ui, settings, defaults, theme, &mut rows, &mut action);
        }
        if shown(4) {
            heading(ui, Page::Features);
            features(ui, settings, defaults, theme, &mut rows, &mut action);
        }
        if shown(5) {
            heading(ui, Page::Application);
            application(
                ui,
                settings,
                defaults,
                status,
                model_label,
                usage,
                profile,
                update,
                theme,
                &mut rows,
                &mut action,
            );
        }
        if shown(6) {
            heading(ui, Page::SystemIntegration);
            system_integration(ui, theme, &mut rows, &mut action);
        }
        if shown(7) {
            heading(ui, Page::Workspace);
            workspace_files(ui, settings, defaults, theme, &mut rows, &mut action);
        }
        if shown(8) {
            heading(ui, Page::Keybindings);
            keybindings(
                ui,
                settings,
                defaults,
                theme,
                &mut rows,
                &mut action,
                &mut st.capture,
            );
        }
        if shown(9) {
            heading(ui, Page::Diagnostics);
            diagnostics(ui, theme, &mut rows);
        }
        ui.add_space(56.0);
    });

    if searching && st.total == 0 {
        // Nothing matched: say so where the list would be.
        ui.painter().text(
            pos2(content.center().x, content.center().y - 20.0),
            egui::Align2::CENTER_CENTER,
            "No settings found",
            theme::ui_font(13.0),
            theme.text_faint,
        );
    }

    // Track where we are: manual scrolling moves the rail's highlight, a rail
    // click moves the list.
    let offset = out.state.clamped_offset().y;
    let moved = if st.query.is_empty() && (offset - st.offset).abs() > 0.5 {
        st.sections
            .iter()
            .rev()
            .find(|(_, y)| *y <= offset + 40.0)
            .map(|(p, _)| *p)
    } else {
        None
    };
    if let Some(page_at) = moved {
        *page = page_at;
    }
    st.sections = sections;
    st.offset = offset;
    st.applied = Some(*page);
    if !searching {
        st.total = rows.total;
        st.counts = counts;
    }
    ctx.data_mut(|d| d.insert_temp(state_id(), st));
    action
}

/// Diagnostics & Logs: the log file, its last lines and the export button.
/// The section itself lives in `diagnostics_view`; this row only makes it
/// searchable.
fn diagnostics(ui: &mut Ui, theme: &Theme, rows: &mut Rows<'_>) {
    if rows.hit(
        "Diagnostics: Logs & Export",
        "Log file location, the last 40 log lines, open the logs folder and export a diagnostics bundle (API keys and tokens are never included).",
    ) {
        let top = ui.cursor().top();
        crate::ui::diagnostics_view::show(ui, theme);
        let bottom = ui.cursor().top();
        let full = ui.max_rect();
        let rect = egui::Rect::from_min_max(pos2(full.left(), top), pos2(full.right(), bottom));
        audit_block("Diagnostics: Logs & Export", rect, rect);
        ui.add_space(16.0);
    }
}

// ── Chrome ──────────────────────────────────────────────────────────────────

fn settings_tab(ui: &mut Ui, rect: egui::Rect, theme: &Theme, action: &mut SettingsAction) {
    ui.painter().rect_filled(rect, 0.0, theme.panel_soft);
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0, theme.border),
    );
    let width = 148.0;
    let tab = egui::Rect::from_min_max(rect.min, pos2(rect.left() + width, rect.bottom()));
    ui.painter().rect_filled(tab, 0.0, theme.bg);
    ui.painter().line_segment(
        [tab.left_top(), tab.right_top()],
        Stroke::new(1.0, theme.accent),
    );
    ui.painter().line_segment(
        [tab.right_top(), tab.right_bottom()],
        Stroke::new(1.0, theme.border_soft),
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(tab.left() + 18.0, tab.center().y), Vec2::splat(13.0)),
        Icon::Sliders,
        theme.text_dim,
        1.1,
    );
    ui.painter().text(
        pos2(tab.left() + 32.0, tab.center().y),
        egui::Align2::LEFT_CENTER,
        "Settings",
        theme::ui_font(13.0),
        theme.text,
    );
    let close =
        egui::Rect::from_center_size(pos2(tab.right() - 16.0, tab.center().y), Vec2::splat(18.0));
    let resp = ui.interact(
        close,
        ui.scope_id().with("settings-tab-close"),
        Sense::click(),
    );
    if resp.hovered() {
        ui.painter()
            .rect_filled(close, CornerRadius::same(4), theme.surface_hi);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(close.center(), Vec2::splat(11.0)),
        Icon::Close,
        if resp.hovered() {
            theme.text
        } else {
            theme.text_faint
        },
        1.1,
    );
    if resp.clicked() {
        action.close = true;
    }
}

/// The JSON settings-file buttons, right-aligned inside one header row.
/// Each entry is `(label, opens the workspace file)`.
fn json_buttons(
    ui: &mut Ui,
    rect: egui::Rect,
    theme: &Theme,
    buttons: &[(&str, bool)],
    action: &mut SettingsAction,
) {
    let inner = egui::Rect::from_min_max(
        pos2(rect.left() + PAD, rect.top()),
        pos2(rect.right() - PAD, rect.bottom()),
    );
    let mut bar = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(egui::Align::Center)),
    );
    bar.spacing_mut().item_spacing.x = 8.0;
    for (label, workspace) in buttons {
        if fitted_button(&mut bar, theme, label, false).clicked() {
            if *workspace {
                action.open_workspace_settings_json = true;
            } else {
                action.open_settings_json = true;
            }
        }
    }
}

fn search_row(
    ui: &mut Ui,
    rect: egui::Rect,
    theme: &Theme,
    st: &mut State,
    action: &mut SettingsAction,
) -> bool {
    let mut changed = false;
    let _ = action;
    let box_w = 600.0f32.min(rect.width() - 80.0);
    let field =
        egui::Rect::from_center_size(pos2(rect.center().x, rect.center().y), vec2(box_w, 28.0));
    let hot = ui.rect_contains_pointer(field);
    ui.painter().rect(
        field,
        CornerRadius::same(4),
        theme.surface_hi,
        Stroke::new(
            1.0,
            if hot || st.focus_search {
                theme.border_strong
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            pos2(field.left() + 14.0, field.center().y),
            Vec2::splat(14.0),
        ),
        Icon::Search,
        theme.text_faint,
        1.1,
    );
    let clear = egui::Rect::from_center_size(
        pos2(field.right() - 14.0, field.center().y),
        Vec2::splat(16.0),
    );
    let mut text_rect = field.shrink2(vec2(26.0, 0.0));
    if !st.query.is_empty() {
        text_rect.max.x = clear.left() - 6.0;
    }
    let edit = crate::ui::input(
        ui,
        text_rect,
        &mut st.query,
        crate::ui::Field::new("settings-search", 13.0, theme).hint("Search settings"),
    );
    st.focus_search = edit.has_focus();
    if edit.changed() {
        changed = true;
    }
    if !st.query.is_empty() {
        let resp = ui.interact(
            clear,
            ui.scope_id().with("settings-search-clear"),
            Sense::click(),
        );
        if resp.hovered() {
            ui.painter()
                .rect_filled(clear, CornerRadius::same(4), theme.surface);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(clear.center(), Vec2::splat(11.0)),
            Icon::Close,
            theme.text_faint,
            1.1,
        );
        if resp.clicked() {
            st.query.clear();
            changed = true;
        }
    }
    changed
}

fn scope_tabs(
    ui: &mut Ui,
    rect: egui::Rect,
    theme: &Theme,
    left: f32,
    scope: &mut Scope,
    has_workspace: bool,
) -> f32 {
    let mut x = left;
    for candidate in [Scope::User, Scope::Workspace] {
        let label = candidate.label();
        let enabled = candidate == Scope::User || has_workspace;
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_owned(), theme::ui_font(13.0), theme.text);
        let w = galley.size().x + 24.0;
        let tab = egui::Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height() - 2.0));
        let resp = ui.interact(
            tab,
            ui.scope_id().with(("settings-scope", label)),
            Sense::click(),
        );
        let active = candidate == *scope;
        if resp.clicked() && enabled && !active {
            *scope = candidate;
        }
        if active {
            ui.painter().line_segment(
                [
                    pos2(tab.left() + 4.0, tab.bottom() - 1.0),
                    pos2(tab.right() - 4.0, tab.bottom() - 1.0),
                ],
                Stroke::new(1.0, theme.accent),
            );
        }
        let color = if !enabled {
            theme.text_disabled
        } else if active {
            theme.text
        } else if resp.hovered() {
            theme.text_dim
        } else {
            theme.text_faint
        };
        ui.painter().text(
            tab.center(),
            egui::Align2::CENTER_CENTER,
            label,
            theme::ui_font(13.0),
            color,
        );
        if enabled && !active && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if !enabled {
            let _ = resp.on_hover_text(
                RichText::new("Open a folder to set workspace settings")
                    .size(11.0)
                    .color(theme.text_dim),
            );
        }
        x += w;
    }
    x
}

fn toc_item(
    ui: &mut Ui,
    theme: &Theme,
    page: Page,
    current: Page,
    count: Option<usize>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let active = page == current;
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), theme.surface_hi);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), theme.surface);
    }
    let color = if active {
        theme.text
    } else if resp.hovered() {
        theme.text_dim
    } else {
        theme.text_faint
    };
    if let Some(count) = count {
        ui.painter().text(
            pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            count.to_string(),
            theme::ui_font(11.0),
            theme.text_faint,
        );
    }
    let label_room = rect.width() - 18.0 - if count.is_some() { 22.0 } else { 0.0 };
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(page.label(), label_room, 6.2),
        theme::ui_font(12.5),
        color,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

// ── Sections ────────────────────────────────────────────────────────────────

fn section_header(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.add_space(20.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    audit_block(title, rect, rect);
    ui.painter().text(
        pos2(rect.left() + PAD, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        theme::ui_medium(15.0),
        theme.text,
    );
    ui.add_space(4.0);
    ui.painter().line_segment(
        [
            pos2(rect.left() + PAD, rect.bottom() + 2.0),
            pos2(rect.right() - EDGE, rect.bottom() + 2.0),
        ],
        Stroke::new(1.0, theme.border),
    );
}

fn editor_fonts(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    if rows.hit(
        "Editor: Font Family",
        "Monospace typeface for the editor, terminal and other code surfaces.",
    ) {
        let mut options: Vec<(String, String)> = theme::mono_font_options()
            .into_iter()
            .map(|(k, l)| (k.to_string(), l.to_string()))
            .collect();
        let current = s.font_family_key().to_string();
        if !options.iter().any(|(k, _)| *k == current) {
            let label = theme::MONO_FONTS
                .iter()
                .find(|f| f.key == current)
                .map(|f| f.label.to_string())
                .unwrap_or_else(|| current.clone());
            options.push((current.clone(), label));
        }
        let labels: Vec<&str> = options.iter().map(|(_, l)| l.as_str()).collect();
        let index = options.iter().position(|(k, _)| *k == current).unwrap_or(0);
        let out = setting(
            ui,
            theme,
            "Editor: Font Family",
            "Monospace typeface for the editor, terminal and other code surfaces.",
            s.font_family_key() != d.font_family_key(),
            196.0,
            26.0,
            |ui| match dropdown(ui, theme, "font-family", &labels, index) {
                Some(picked) if picked != index => {
                    s.set_font_family(&options[picked].0);
                    true
                }
                _ => false,
            },
        );
        if out.reset {
            s.font_family = d.font_family.clone();
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit("Editor: Font Size", "Controls the font size in pixels.") {
        let out = setting(
            ui,
            theme,
            "Editor: Font Size",
            "Controls the font size in pixels.",
            s.mono_size != d.mono_size,
            82.0,
            26.0,
            |ui| number_field(ui, theme, "font-size", &mut s.mono_size, 8.0, 32.0, 0.5),
        );
        if out.reset {
            s.mono_size = d.mono_size;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Tab Size",
        "The number of spaces an indentation level uses, or detect it from the file.",
    ) {
        let choices = ["Detect from file", "2", "3", "4", "8"];
        let index = match s.indent_width {
            None => 0,
            Some(2) => 1,
            Some(3) => 2,
            Some(4) => 3,
            _ => 4,
        };
        let out = setting(
            ui,
            theme,
            "Editor: Tab Size",
            "The number of spaces an indentation level uses, or detect it from the file.",
            s.indent_width != d.indent_width,
            186.0,
            26.0,
            |ui| match dropdown(ui, theme, "tab-size", &choices, index) {
                Some(0) => {
                    s.indent_width = None;
                    true
                }
                Some(n) => {
                    s.indent_width = Some(match n {
                        1 => 2,
                        2 => 3,
                        3 => 4,
                        _ => 8,
                    });
                    true
                }
                None => false,
            },
        );
        if out.reset {
            s.indent_width = d.indent_width;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Color Theme",
        "Specifies the colour theme OxiCode starts in.",
    ) {
        let mut mode = s.mode();
        let out = setting(
            ui,
            theme,
            "Editor: Color Theme",
            "Specifies the colour theme OxiCode starts in.",
            s.mode() != d.mode(),
            200.0,
            26.0,
            |ui| {
                let picked = mode_switch(ui, theme, mode);
                if picked != mode {
                    mode = picked;
                    true
                } else {
                    false
                }
            },
        );
        if out.changed {
            s.set_mode(mode);
        }
        if out.reset {
            s.set_mode(d.mode());
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    let imported = crate::theme_import::list();
    let current_key = s.custom_theme().map(str::to_string);
    if rows.hit(
        "Editor: Theme",
        "Dark, Light, or a VS Code colour theme imported into OxiCode.",
    ) {
        let mut labels: Vec<String> = vec!["Dark".into(), "Light".into()];
        labels.extend(imported.iter().map(|t| t.name.clone()));
        let index = current_key
            .as_deref()
            .and_then(|key| imported.iter().position(|t| t.key == key))
            .map(|i| i + 2)
            .unwrap_or_else(|| if s.mode() == theme::Mode::Light { 1 } else { 0 });
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let out = setting(
            ui,
            theme,
            "Editor: Theme",
            "Dark, Light, or a VS Code colour theme imported into OxiCode.",
            s.custom_theme() != d.custom_theme() || s.mode() != d.mode(),
            220.0,
            26.0,
            |ui| match dropdown(ui, theme, "color-theme", &label_refs, index) {
                Some(picked) if picked != index => {
                    if picked == 0 {
                        s.set_custom_theme(None);
                        s.set_mode(theme::Mode::Dark);
                    } else if picked == 1 {
                        s.set_custom_theme(None);
                        s.set_mode(theme::Mode::Light);
                    } else if let Some(imported_theme) = imported.get(picked - 2) {
                        s.set_custom_theme(Some(&imported_theme.key));
                    }
                    true
                }
                _ => false,
            },
        );
        if out.reset {
            s.set_custom_theme(d.custom_theme());
            s.set_mode(d.mode());
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Import Theme…",
        "Load a VS Code colour theme (*.json / *.jsonc) into OxiCode's themes folder and apply it.",
    ) {
        let _ = setting(
            ui,
            theme,
            "Editor: Import Theme…",
            "Load a VS Code colour theme (*.json / *.jsonc) into OxiCode's themes folder and apply it.",
            false,
            150.0,
            26.0,
            |ui| {
                if fitted_button(ui, theme, "Import Theme…", false).clicked() {
                    action.import_theme = true;
                }
                false
            },
        );
    }
    if let Some(key) = current_key.clone() {
        if rows.hit(
            "Editor: Remove Imported Theme",
            "Delete the selected imported theme from OxiCode and return to the built-in palette.",
        ) {
            let name = imported
                .iter()
                .find(|t| t.key == key)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| key.clone());
            let desc = format!(
                "Delete “{name}” from the themes folder and return to the built-in palette."
            );
            let out = setting(
                ui,
                theme,
                "Editor: Remove Imported Theme",
                &desc,
                false,
                150.0,
                26.0,
                |ui| {
                    if fitted_button(ui, theme, "Remove Theme", false).clicked() {
                        action.remove_theme = Some(key.clone());
                        s.set_custom_theme(None);
                        true
                    } else {
                        false
                    }
                },
            );
            action.edited |= out.changed;
        }
    }
    if rows.hit(
        "Editor: Accent Color",
        "Tints buttons, focus rings, links and the selection.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Accent Color",
            "Tints buttons, focus rings, links and the selection.",
            s.accent() != d.accent(),
            186.0,
            26.0,
            |ui| match accent_picker(ui, theme, s.accent()) {
                Some(picked) => {
                    s.set_accent(picked);
                    true
                }
                None => false,
            },
        );
        if out.reset {
            s.set_accent(d.accent());
            action.edited = true;
        }
        action.edited |= out.changed;
    }
}

/// Formatting read-outs: the tool OxiCode runs for each language on Format
/// Document, Format Selection and Format On Save, taken from the formatter
/// table itself so the rows cannot drift from what the editor really runs.
fn formatter_rows(ui: &mut Ui, theme: &Theme, rows: &mut Rows<'_>) {
    use crate::lang::Lang;
    let groups: [(&str, &str, Lang); 5] = [
        (
            "Formatting: Rust",
            "Rust files run rustfmt on Format Document, Format Selection and Format On Save.",
            Lang::Rust,
        ),
        (
            "Formatting: Web Files",
            "HTML, CSS, JavaScript, TypeScript, JSON and Markdown files run prettier.",
            Lang::Html,
        ),
        (
            "Formatting: Python",
            "Python files run black, falling back to ruff when black is not installed.",
            Lang::Python,
        ),
        ("Formatting: Go", "Go files run gofmt.", Lang::Go),
        (
            "Formatting: C and C++",
            "C and C++ files run clang-format.",
            Lang::C,
        ),
    ];
    for (title, desc, lang) in groups {
        if rows.hit(title, desc) {
            let tool = formatter_name(lang);
            setting(
                ui,
                theme,
                title,
                desc,
                false,
                118.0,
                crate::ui::FIELD_H,
                |ui| {
                    value_field(ui, theme, tool, 118.0);
                    false
                },
            );
        }
    }
}

/// The formatter program a language maps to, without the `.cmd` suffix
/// prettier ships as on Windows.
fn formatter_name(lang: crate::lang::Lang) -> &'static str {
    let Some(spec) = crate::app::format_spec(lang, "") else {
        return "none";
    };
    spec.program.strip_suffix(".cmd").unwrap_or(spec.program)
}

fn text_editor(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    if rows.hit(
        "Editor: Line Numbers",
        "Controls the display of line numbers in the editor gutter.",
    ) {
        let choices = ["On", "Off"];
        let out = setting(
            ui,
            theme,
            "Editor: Line Numbers",
            "Controls the display of line numbers in the editor gutter.",
            s.show_line_numbers != d.show_line_numbers,
            186.0,
            26.0,
            |ui| {
                let index = if s.show_line_numbers { 0 } else { 1 };
                match dropdown(ui, theme, "line-numbers", &choices, index) {
                    Some(0) => {
                        s.show_line_numbers = true;
                        true
                    }
                    Some(_) => {
                        s.show_line_numbers = false;
                        true
                    }
                    None => false,
                }
            },
        );
        if out.reset {
            s.show_line_numbers = d.show_line_numbers;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Word Wrap",
        "Controls how lines that run past the viewport are wrapped.",
    ) {
        let choices = ["On", "Off"];
        let out = setting(
            ui,
            theme,
            "Editor: Word Wrap",
            "Controls how lines that run past the viewport are wrapped.",
            s.word_wrap != d.word_wrap,
            186.0,
            26.0,
            |ui| {
                let index = if s.word_wrap { 0 } else { 1 };
                match dropdown(ui, theme, "word-wrap", &choices, index) {
                    Some(0) => {
                        s.word_wrap = true;
                        true
                    }
                    Some(_) => {
                        s.word_wrap = false;
                        true
                    }
                    None => false,
                }
            },
        );
        if out.reset {
            s.word_wrap = d.word_wrap;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Render Indentation Guides",
        "Render vertical lines at the leading indentation of a file.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Render Indentation Guides",
            "Render vertical lines at the leading indentation of a file.",
            s.indent_guides != d.indent_guides,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.indent_guides),
        );
        if out.reset {
            s.indent_guides = d.indent_guides;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Bracket Pair Colorization",
        "Colour matching bracket pairs by how deeply they nest.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Bracket Pair Colorization",
            "Colour matching bracket pairs by how deeply they nest.",
            s.rainbow_brackets != d.rainbow_brackets,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.rainbow_brackets),
        );
        if out.reset {
            s.rainbow_brackets = d.rainbow_brackets;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Auto Closing Brackets",
        "Insert matching brackets and quotes as you type.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Auto Closing Brackets",
            "Insert matching brackets and quotes as you type.",
            s.auto_close_brackets != d.auto_close_brackets,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.auto_close_brackets),
        );
        if out.reset {
            s.auto_close_brackets = d.auto_close_brackets;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Format On Save",
        "Run the language formatter on a file when it is saved.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Format On Save",
            "Run the language formatter on a file when it is saved.",
            s.format_on_save != d.format_on_save,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.format_on_save),
        );
        if out.reset {
            s.format_on_save = d.format_on_save;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Trim Trailing Whitespace On Save",
        "Drop spaces and tabs at the end of every line as a file is saved.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Trim Trailing Whitespace On Save",
            "Drop spaces and tabs at the end of every line as a file is saved.",
            s.trim_trailing_whitespace_on_save != d.trim_trailing_whitespace_on_save,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.trim_trailing_whitespace_on_save),
        );
        if out.reset {
            s.trim_trailing_whitespace_on_save = d.trim_trailing_whitespace_on_save;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    formatter_rows(ui, theme, rows);
    if rows.hit(
        "Editor: Sticky Scroll",
        "Pins the enclosing scopes to the top of the editor while scrolling.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Sticky Scroll",
            "Pins the enclosing scopes to the top of the editor while scrolling.",
            s.sticky_scroll != d.sticky_scroll,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.sticky_scroll),
        );
        if out.reset {
            s.sticky_scroll = d.sticky_scroll;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Sticky Scroll Max Lines",
        "How many pinned scopes sticky scroll may stack at once.",
    ) {
        let mut lines = s.sticky_lines as f32;
        let out = setting(
            ui,
            theme,
            "Editor: Sticky Scroll Max Lines",
            "How many pinned scopes sticky scroll may stack at once.",
            s.sticky_lines != d.sticky_lines,
            82.0,
            26.0,
            |ui| {
                let changed = number_field(ui, theme, "sticky-lines", &mut lines, 0.0, 2.0, 1.0);
                s.sticky_lines = lines.round() as usize;
                changed
            },
        );
        if out.reset {
            s.sticky_lines = d.sticky_lines;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Render Whitespace",
        "Show middle dots for spaces and arrows for tabs.",
    ) {
        let choices = ["Off", "Selection", "All"];
        let out = setting(
            ui,
            theme,
            "Editor: Render Whitespace",
            "Show middle dots for spaces and arrows for tabs.",
            s.render_whitespace != d.render_whitespace,
            186.0,
            26.0,
            |ui| {
                let index = match s.render_whitespace {
                    crate::config::WhitespaceMode::Off => 0,
                    crate::config::WhitespaceMode::Selection => 1,
                    crate::config::WhitespaceMode::All => 2,
                };
                match dropdown(ui, theme, "render-whitespace", &choices, index) {
                    Some(0) => {
                        s.render_whitespace = crate::config::WhitespaceMode::Off;
                        true
                    }
                    Some(1) => {
                        s.render_whitespace = crate::config::WhitespaceMode::Selection;
                        true
                    }
                    Some(_) => {
                        s.render_whitespace = crate::config::WhitespaceMode::All;
                        true
                    }
                    None => false,
                }
            },
        );
        if out.reset {
            s.render_whitespace = d.render_whitespace;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Ruler Column",
        "Draw a subtle vertical ruler at this column; 0 turns it off.",
    ) {
        let mut column = s.editor_ruler_column as f32;
        let out = setting(
            ui,
            theme,
            "Editor: Ruler Column",
            "Draw a subtle vertical ruler at this column; 0 turns it off.",
            s.editor_ruler_column != d.editor_ruler_column,
            82.0,
            26.0,
            |ui| {
                let changed = number_field(ui, theme, "ruler-column", &mut column, 0.0, 200.0, 1.0);
                s.editor_ruler_column = column.round() as usize;
                changed
            },
        );
        if out.reset {
            s.editor_ruler_column = d.editor_ruler_column;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Editor: Minimap",
        "Show a right-side minimap for files under 200 KB.",
    ) {
        let out = setting(
            ui,
            theme,
            "Editor: Minimap",
            "Show a right-side minimap for files under 200 KB.",
            s.minimap != d.minimap,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.minimap),
        );
        if out.reset {
            s.minimap = d.minimap;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
}

fn workbench(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    if rows.hit(
        "Workbench: Breadcrumbs: Enabled",
        "Show the file path and symbol trail above the editor.",
    ) {
        let out = setting(
            ui,
            theme,
            "Workbench: Breadcrumbs: Enabled",
            "Show the file path and symbol trail above the editor.",
            s.breadcrumbs != d.breadcrumbs,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.breadcrumbs),
        );
        if out.reset {
            s.breadcrumbs = d.breadcrumbs;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Workbench › Editor: Enable Preview",
        "Open a file in a reusable preview tab until it is edited or pinned.",
    ) {
        let out = setting(
            ui,
            theme,
            "Workbench › Editor: Enable Preview",
            "Open a file in a reusable preview tab until it is edited or pinned.",
            s.preview_tabs != d.preview_tabs,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.preview_tabs),
        );
        if out.reset {
            s.preview_tabs = d.preview_tabs;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Workbench › Editor: Open Side By Side Direction",
        "Where Ctrl+\\ puts the second editor group.",
    ) {
        let choices = ["Right", "Below"];
        let index = if s.split_below { 1 } else { 0 };
        let out = setting(
            ui,
            theme,
            "Workbench › Editor: Open Side By Side Direction",
            "Where Ctrl+\\ puts the second editor group.",
            s.split_below != d.split_below,
            186.0,
            26.0,
            |ui| match dropdown(ui, theme, "split-direction", &choices, index) {
                Some(0) => {
                    s.split_below = false;
                    true
                }
                Some(_) => {
                    s.split_below = true;
                    true
                }
                None => false,
            },
        );
        if out.reset {
            s.split_below = d.split_below;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Workbench › Explorer: Open Editors Visible",
        "Show the OPEN EDITORS block above the folder tree.",
    ) {
        let out = setting(
            ui,
            theme,
            "Workbench › Explorer: Open Editors Visible",
            "Show the OPEN EDITORS block above the folder tree.",
            s.open_editors != d.open_editors,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.open_editors),
        );
        if out.reset {
            s.open_editors = d.open_editors;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Workbench: Restore Session on Startup",
        "Reopen the last workspace folder, its tabs, the active file and its cursor position when OxiCode starts.",
    ) {
        let out = setting(
            ui,
            theme,
            "Workbench: Restore Session on Startup",
            "Reopen the last workspace folder, its tabs, the active file and its cursor position when OxiCode starts.",
            s.restore_session != d.restore_session,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.restore_session),
        );
        if out.reset {
            s.restore_session = d.restore_session;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
}

fn window(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    if rows.hit(
        "Window: Zoom Level",
        "Scales the whole interface. 100% is the design size.",
    ) {
        let mut percent = s.ui_scale * 100.0;
        let out = setting(
            ui,
            theme,
            "Window: Zoom Level",
            "Scales the whole interface. 100% is the design size.",
            (s.ui_scale - d.ui_scale).abs() > f32::EPSILON,
            96.0,
            26.0,
            |ui| {
                let changed = percent_field(ui, theme, "zoom", &mut percent, 85.0, 135.0);
                s.ui_scale = percent / 100.0;
                changed
            },
        );
        if out.reset {
            s.ui_scale = d.ui_scale;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Window: Open Maximized",
        "Start OxiCode filling the screen.",
    ) {
        let out = setting(
            ui,
            theme,
            "Window: Open Maximized",
            "Start OxiCode filling the screen.",
            s.maximized != d.maximized,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.maximized),
        );
        if out.reset {
            s.maximized = d.maximized;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
}

fn features(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    if rows.hit(
        "Files: Auto Save",
        "Write dirty buffers automatically once typing pauses.",
    ) {
        let choices = ["After Delay", "Off"];
        let index = if s.autosave { 0 } else { 1 };
        let out = setting(
            ui,
            theme,
            "Files: Auto Save",
            "Write dirty buffers automatically once typing pauses.",
            s.autosave != d.autosave,
            186.0,
            26.0,
            |ui| match dropdown(ui, theme, "auto-save", &choices, index) {
                Some(0) => {
                    s.autosave = true;
                    true
                }
                Some(_) => {
                    s.autosave = false;
                    true
                }
                None => false,
            },
        );
        if out.reset {
            s.autosave = d.autosave;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Agent: Full Auto Approvals",
        "Let the agent run tools without asking first. Use with care.",
    ) {
        let out = setting(
            ui,
            theme,
            "Agent: Full Auto Approvals",
            "Let the agent run tools without asking first. Use with care.",
            s.full_auto != d.full_auto,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.full_auto),
        );
        if out.reset {
            s.full_auto = d.full_auto;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Agent: Show Only Free Agents",
        "Hide paid models in the model picker.",
    ) {
        let out = setting(
            ui,
            theme,
            "Agent: Show Only Free Agents",
            "Hide paid models in the model picker.",
            s.free_agents_only != d.free_agents_only,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.free_agents_only),
        );
        if out.reset {
            s.free_agents_only = d.free_agents_only;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Agent: Show Token Usage",
        "Show the session token count and cost in the status bar.",
    ) {
        let out = setting(
            ui,
            theme,
            "Agent: Show Token Usage",
            "Show the session token count and cost in the status bar.",
            s.show_usage != d.show_usage,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.show_usage),
        );
        if out.reset {
            s.show_usage = d.show_usage;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Agent: Model Catalog",
        "Providers and models are written to Kilo's own configuration, so the CLI sees them too.",
    ) {
        let two_rows = control_column_w(ui.available_width()) < 224.0;
        let out = setting(
            ui,
            theme,
            "Agent: Model Catalog",
            "Providers and models are written to Kilo's own configuration, so the CLI sees them too.",
            false,
            248.0,
            if two_rows { 58.0 } else { 26.0 },
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if two_rows {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if fitted_button(ui, theme, "Add Model…", false).clicked() {
                                action.add_model = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if fitted_button(ui, theme, "Add Provider…", false).clicked() {
                                action.add_provider = true;
                            }
                        });
                    });
                } else {
                    if fitted_button(ui, theme, "Add Model…", false).clicked() {
                        action.add_model = true;
                    }
                    if fitted_button(ui, theme, "Add Provider…", false).clicked() {
                        action.add_provider = true;
                    }
                }
                false
            },
        );
        action.edited |= out.changed;
    }
    if rows.hit(
        "Notifications: Enabled",
        "Show a toast when an agent run finishes or needs approval.",
    ) {
        let out = setting(
            ui,
            theme,
            "Notifications: Enabled",
            "Show a toast when an agent run finishes or needs approval.",
            s.notifications != d.notifications,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.notifications),
        );
        if out.reset {
            s.notifications = d.notifications;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Notifications: Sound",
        "Play a sound with each notification.",
    ) {
        let out = setting(
            ui,
            theme,
            "Notifications: Sound",
            "Play a sound with each notification.",
            s.notification_sound != d.notification_sound,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.notification_sound),
        );
        if out.reset {
            s.notification_sound = d.notification_sound;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Notifications: Only When Unfocused",
        "Skip toasts and sound while OxiCode is the active window.",
    ) {
        let out = setting(
            ui,
            theme,
            "Notifications: Only When Unfocused",
            "Skip toasts and sound while OxiCode is the active window.",
            s.notify_only_unfocused != d.notify_only_unfocused,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.notify_only_unfocused),
        );
        if out.reset {
            s.notify_only_unfocused = d.notify_only_unfocused;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Notifications: Preview Sound",
        "Play the run-finished sound once, at the current volume.",
    ) {
        let out = setting(
            ui,
            theme,
            "Notifications: Preview Sound",
            "Play the run-finished sound once, at the current volume.",
            false,
            110.0,
            26.0,
            |ui| {
                if crate::ui::secondary_button(ui, "Play", theme).clicked() {
                    action.test_sound = true;
                }
                false
            },
        );
        action.edited |= out.changed;
    }
    let volume = s.sound_volume.unwrap_or(0.8);
    let sound_rows = [
        (
            "notifications-sound-complete",
            "Notifications › Sound: Agent Finished",
            "Plays when an agent run finishes.",
            notify::Kind::Complete,
            &mut s.sound_complete,
            d.sound_complete.clone(),
        ),
        (
            "notifications-sound-approval",
            "Notifications › Sound: Approval Needed",
            "Plays when the agent is waiting for your approval.",
            notify::Kind::Approval,
            &mut s.sound_approval,
            d.sound_approval.clone(),
        ),
        (
            "notifications-sound-error",
            "Notifications › Sound: Run Failed",
            "Plays when a run fails or the agent reports an error.",
            notify::Kind::Error,
            &mut s.sound_error,
            d.sound_error.clone(),
        ),
        (
            "notifications-sound-alert",
            "Notifications › Sound: Needs Attention",
            "Plays when the Kilo Code kernel drops out from under a session.",
            notify::Kind::Alert,
            &mut s.sound_alert,
            d.sound_alert.clone(),
        ),
    ];
    for (id, title, desc, kind, value, baseline) in sound_rows {
        if !rows.hit(title, desc) {
            continue;
        }
        let out = setting(
            ui,
            theme,
            title,
            desc,
            *value != baseline,
            224.0,
            26.0,
            |ui| sound_picker(ui, theme, id, kind, value, volume),
        );
        if out.reset {
            *value = baseline;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Notifications: Volume",
        "How loud notification sounds play, from silent to full.",
    ) {
        let mut percent = volume * 100.0;
        let out = setting(
            ui,
            theme,
            "Notifications: Volume",
            "How loud notification sounds play, from silent to full.",
            s.sound_volume != d.sound_volume,
            72.0,
            26.0,
            |ui| {
                let changed = percent_field(ui, theme, "sound-volume", &mut percent, 0.0, 100.0);
                s.sound_volume = Some((percent / 100.0).clamp(0.0, 1.0));
                changed
            },
        );
        if out.reset {
            s.sound_volume = d.sound_volume;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Terminal: Panel Position",
        "Dock the integrated terminal below the editor or to the right of it.",
    ) {
        let labels = ["Bottom", "Right"];
        let current = usize::from(s.terminal_position.eq_ignore_ascii_case("right"));
        let out = setting(
            ui,
            theme,
            "Terminal: Panel Position",
            "Dock the integrated terminal below the editor or to the right of it.",
            s.terminal_position != d.terminal_position,
            150.0,
            26.0,
            |ui| match dropdown(ui, theme, "terminal-position", &labels, current) {
                Some(0) => {
                    s.terminal_position = "bottom".to_string();
                    true
                }
                Some(1) => {
                    s.terminal_position = "right".to_string();
                    true
                }
                _ => false,
            },
        );
        if out.reset {
            s.terminal_position = d.terminal_position.clone();
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Terminal: Shell Integration",
        "Track commands, exit codes and the working directory with a prompt hook and prompt parsing.",
    ) {
        let out = setting(
            ui,
            theme,
            "Terminal: Shell Integration",
            "Track commands, exit codes and the working directory with a prompt hook and prompt parsing.",
            s.terminal_integration != d.terminal_integration,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.terminal_integration),
        );
        if out.reset {
            s.terminal_integration = d.terminal_integration;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Terminal: Default Shell",
        "Shell used for new terminal tabs. Auto picks the platform default.",
    ) {
        let shells = crate::terminal::detect_shells();
        let default_name = crate::terminal::resolve_shell(None).name;
        let mut labels: Vec<String> = vec![format!("Auto ({default_name})")];
        labels.extend(shells.iter().map(|p| p.name.clone()));
        let current = s
            .terminal_shell
            .as_deref()
            .and_then(|id| shells.iter().position(|p| p.id.eq_ignore_ascii_case(id)))
            .map(|i| i + 1)
            .unwrap_or(0);
        let refs: Vec<&str> = labels.iter().map(|l| l.as_str()).collect();
        let out = setting(
            ui,
            theme,
            "Terminal: Default Shell",
            "Shell used for new terminal tabs. Auto picks the platform default.",
            s.terminal_shell != d.terminal_shell,
            186.0,
            26.0,
            |ui| match dropdown(ui, theme, "terminal-shell", &refs, current) {
                Some(0) => {
                    s.terminal_shell = None;
                    true
                }
                Some(i) => {
                    s.terminal_shell = shells.get(i - 1).map(|p| p.id.clone());
                    true
                }
                None => false,
            },
        );
        if out.reset {
            s.terminal_shell = d.terminal_shell.clone();
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit(
        "Terminal: Extra Tasks (tasks.json)",
        "Declare shell tasks in .oxicode/tasks.json (or tasks.json); they join the Run Task picker.",
    ) {
        let _ = setting(
            ui,
            theme,
            "Terminal: Extra Tasks (tasks.json)",
            "Declare shell tasks in .oxicode/tasks.json (or tasks.json); they join the Run Task picker.",
            false,
            150.0,
            26.0,
            |ui| {
                if fitted_button(ui, theme, "Open tasks.json", false).clicked() {
                    action.open_tasks_json = true;
                }
                false
            },
        );
    }
}

/// Round initial badge for the signed-in Kilo account, painted into `rect`.
fn paint_account_avatar(painter: &egui::Painter, rect: egui::Rect, theme: &Theme, name: &str) {
    let size = rect.width().min(rect.height());
    painter.circle_filled(rect.center(), size * 0.5, theme.accent_soft);
    painter.circle_stroke(
        rect.center(),
        size * 0.5,
        Stroke::new(1.0, theme.accent_line),
    );
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "K".to_string());
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        theme::ui_medium(10.5),
        theme.accent_text,
    );
}

/// One compact 28px-high button for the account row, so both buttons share
/// the same height and spacing whether primary or secondary.
fn account_button(ui: &mut Ui, label: &str, primary: bool, theme: &Theme) -> egui::Response {
    let font = theme::ui_medium(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE);
    let pad = if primary { 13.0 } else { 11.0 };
    let size = vec2(galley.size().x + pad * 2.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if primary {
        let fill = if resp.is_pointer_button_down_on() {
            theme.accent_pressed
        } else if resp.hovered() {
            theme.accent_hover
        } else {
            theme.accent
        };
        painter.rect_filled(rect, CornerRadius::same(6), fill);
    } else {
        painter.rect_filled(
            rect,
            CornerRadius::same(6),
            if resp.hovered() {
                theme.surface_hi
            } else {
                theme.surface
            },
        );
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, theme.border_strong),
            egui::StrokeKind::Inside,
        );
    }
    let color = if primary {
        Color32::WHITE
    } else if resp.hovered() {
        theme.text
    } else {
        theme.text_dim
    };
    let galley = painter.layout_no_wrap(label.to_owned(), font, color);
    painter.galley(rect.center() - galley.size() * 0.5, galley, color);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[allow(clippy::too_many_arguments)]
fn application(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    status: &AgentStatus,
    model_label: &str,
    usage: Usage,
    profile: Option<&Profile>,
    update: &Updater,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    let account_desc = "Sign in to Kilo Code so the agent can run without a terminal.";
    if rows.hit("Kilo Code: Account", account_desc) {
        // Signed in: a 24px avatar/name line plus a 28px button row with a
        // 4px gap, so the row reserves exactly the height the block paints.
        let control_h = if profile.is_some() { 56.0 } else { 28.0 };
        let out = setting(
            ui,
            theme,
            "Kilo Code: Account",
            account_desc,
            false,
            300.0,
            control_h,
            |ui| {
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| match profile {
                    Some(profile) => {
                        let name = profile.display().to_string();
                        let width = ui.available_width();
                        let (rect, _) = ui.allocate_exact_size(vec2(width, 56.0), Sense::hover());
                        let avatar = egui::Rect::from_min_size(
                            pos2(rect.left(), rect.top()),
                            Vec2::splat(24.0),
                        );
                        paint_account_avatar(ui.painter(), avatar, theme, &name);
                        let name_room = (rect.width() - 34.0).max(20.0);
                        ui.painter().text(
                            pos2(rect.left() + 34.0, rect.top() + 12.0),
                            egui::Align2::LEFT_CENTER,
                            crate::design::ellipsize(&name, name_room, 6.4),
                            theme::ui_medium(12.5),
                            theme.text,
                        );
                        let mut buttons = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(egui::Rect::from_min_size(
                                    pos2(rect.left(), rect.top() + 28.0),
                                    vec2(rect.width(), 28.0),
                                ))
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        buttons.spacing_mut().item_spacing.x = 8.0;
                        if account_button(&mut buttons, "Sign in again", true, theme).clicked() {
                            action.sign_in_again = true;
                        }
                        if account_button(&mut buttons, "Sign out", false, theme).clicked() {
                            action.sign_out = true;
                        }
                    }
                    None => {
                        if account_button(ui, "Sign in", true, theme).clicked() {
                            action.sign_in = true;
                        }
                    }
                });
                false
            },
        );
        action.edited |= out.changed;
    }
    // State that changes by itself lives in the description, where it has room
    // to be read; the control column stays a tidy pair of buttons.
    let kernel_desc = match status {
        AgentStatus::Ready { version, .. } => {
            format!("The local Kilo Code process the agent panel talks to. Connected · {version}")
        }
        AgentStatus::Starting => {
            "The local Kilo Code process the agent panel talks to. Starting…".to_string()
        }
        AgentStatus::Offline(msg) => {
            format!("The local Kilo Code process the agent panel talks to. {msg}")
        }
    };
    if rows.hit("Kilo Code: Kernel", &kernel_desc) {
        let out = setting(
            ui,
            theme,
            "Kilo Code: Kernel",
            &kernel_desc,
            false,
            210.0,
            26.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if crate::ui::secondary_button(ui, "Restart", theme).clicked() {
                    action.restart = true;
                }
                if crate::ui::secondary_button(ui, "Refresh", theme).clicked() {
                    action.refresh = true;
                }
                false
            },
        );
        action.edited |= out.changed;
    }
    if rows.hit(
        "Kilo Code: Binary Path",
        "Leave empty to use the bundled CLI, then PATH, npm and bun installs.",
    ) {
        let out = setting(
            ui,
            theme,
            "Kilo Code: Binary Path",
            "Leave empty to use the bundled CLI, then PATH, npm and bun installs.",
            s.kilo_bin != d.kilo_bin,
            248.0,
            26.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut path = s.kilo_bin.clone().unwrap_or_default();
                let browse_w = button_label_w(ui, theme, "Browse…");
                let field_w = (ui.available_width() - 8.0 - browse_w).clamp(60.0, 168.0);
                let changed = text_field(ui, theme, "kilo-bin", &mut path, field_w, "Auto-detect");
                if changed {
                    s.kilo_bin = if path.trim().is_empty() {
                        None
                    } else {
                        Some(path.trim().to_string())
                    };
                }
                if fitted_button(ui, theme, "Browse…", false).clicked() {
                    if let Some(file) = rfd::FileDialog::new()
                        .set_title("Select the Kilo Code executable")
                        .pick_file()
                    {
                        s.kilo_bin = Some(file.to_string_lossy().to_string());
                        action.restart = true;
                        return true;
                    }
                }
                changed
            },
        );
        if out.reset {
            s.kilo_bin = d.kilo_bin.clone();
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    if rows.hit("Agent: Model", "The model the composer sends prompts to.") {
        let out = setting(
            ui,
            theme,
            "Agent: Model",
            "The model the composer sends prompts to.",
            false,
            230.0,
            26.0,
            |ui| {
                value_field(ui, theme, &title_case(model_label), 230.0);
                false
            },
        );
        action.edited |= out.changed;
    }
    let ollama_probe = crate::agent::ollama::cached_probe();
    if ollama_probe.running {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    let ollama_base_desc =
        "Ollama server URL for the local model provider. Default: http://127.0.0.1:11434.";
    if rows.hit("Ollama: Server", ollama_base_desc) {
        let base = crate::agent::ollama::normalize_base(&s.ollama_base_url);
        let status = if ollama_probe.running && ollama_probe.base == base {
            "Checking…".to_string()
        } else if ollama_probe.checked && ollama_probe.base == base {
            if ollama_probe.reachable {
                format!(
                    "Reachable at {} · {} model{}",
                    base,
                    ollama_probe.models.len(),
                    if ollama_probe.models.len() == 1 {
                        ""
                    } else {
                        "s"
                    }
                )
            } else {
                format!(
                    "Not reachable at {} — {}",
                    base,
                    ollama_probe.error.clone().unwrap_or_default()
                )
            }
        } else {
            "Click Detect to check whether Ollama is running and list its models.".to_string()
        };
        let desc = format!("{ollama_base_desc} {status}");
        let out = setting(
            ui,
            theme,
            "Ollama: Server",
            &desc,
            s.ollama_base_url != d.ollama_base_url,
            248.0,
            26.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let detect_w = button_label_w(ui, theme, "Detect");
                let field_w = (ui.available_width() - 8.0 - detect_w).clamp(60.0, 164.0);
                let changed = text_field(
                    ui,
                    theme,
                    "ollama-base-url",
                    &mut s.ollama_base_url,
                    field_w,
                    "http://127.0.0.1:11434",
                );
                if fitted_button(ui, theme, "Detect", false).clicked() {
                    crate::agent::ollama::probe_async(&s.ollama_base_url);
                }
                changed
            },
        );
        if out.reset {
            s.ollama_base_url = d.ollama_base_url.clone();
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    let ollama_buf = crate::agent::ollama::OllamaClient::new(&s.ollama_base_url);
    let ollama_models: Vec<String> =
        if ollama_probe.checked && ollama_probe.base == ollama_buf.base() && ollama_probe.reachable
        {
            ollama_probe.models.clone()
        } else {
            Vec::new()
        };
    let ollama_model_desc = "The local Ollama model the agent and completions use. Type a name or pick one the server reports.";
    if rows.hit("Ollama: Model", ollama_model_desc) {
        let col = control_column_w(ui.available_width());
        let per_row = if col >= 250.0 { 2 } else { 1 };
        let chips = ollama_models.len().min(4);
        let chip_rows = (chips + per_row - 1) / per_row;
        let height = if chips == 0 {
            26.0
        } else {
            32.0 + 26.0 * chip_rows as f32
        };
        let models = ollama_models.clone();
        let out = setting(
            ui,
            theme,
            "Ollama: Model",
            ollama_model_desc,
            s.ollama_model != d.ollama_model,
            300.0,
            height,
            |ui| {
                let mut changed = false;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let field_w = ui.available_width().clamp(80.0, 220.0);
                    changed |= text_field(
                        ui,
                        theme,
                        "ollama-model",
                        &mut s.ollama_model,
                        field_w,
                        "qwen2.5-coder:7b",
                    );
                    if !models.is_empty() {
                        let chip_w = if per_row == 2 {
                            (ui.available_width() - 6.0) * 0.5
                        } else {
                            ui.available_width()
                        };
                        for chunk in models.chunks(per_row) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for name in chunk {
                                    let selected = s.ollama_model.trim() == name;
                                    let label = RichText::new(crate::design::ellipsize(
                                        name,
                                        chip_w - 18.0,
                                        5.8,
                                    ))
                                    .size(10.5)
                                    .color(if selected {
                                        theme.accent_text
                                    } else {
                                        theme.text_dim
                                    });
                                    let button = egui::Button::new(label)
                                        .fill(if selected {
                                            theme.accent_soft
                                        } else {
                                            theme.surface_hi
                                        })
                                        .stroke(Stroke::new(1.0, theme.border))
                                        .corner_radius(CornerRadius::same(10));
                                    if ui.add(button).clicked() {
                                        s.ollama_model = name.clone();
                                        changed = true;
                                    }
                                }
                            });
                        }
                    }
                });
                if changed {
                    let trimmed = s.ollama_model.trim();
                    if !trimmed.is_empty() {
                        s.model = Some(crate::agent::ollama::choice_for(trimmed));
                    } else if s.model.as_ref().is_some_and(|m| m.is_ollama()) {
                        s.model = None;
                    }
                }
                changed
            },
        );
        if out.reset {
            s.ollama_model = d.ollama_model.clone();
            action.edited = true;
        }
        action.edited |= out.changed;
    }

    let usage_desc = format!(
        "{} in · {} out · {} total · {} — counted from every message in the active session.",
        format_tokens(usage.input),
        format_tokens(usage.output),
        format_tokens(usage.total()),
        format_cost(usage.cost)
    );
    if rows.hit("Agent: Session Usage", &usage_desc) {
        let out = setting(
            ui,
            theme,
            "Agent: Session Usage",
            &usage_desc,
            false,
            210.0,
            4.0,
            |ui| {
                usage_bar(ui, theme, usage);
                false
            },
        );
        action.edited |= out.changed;
    }
    if rows.hit(
        "Update: Check At Startup",
        "Ask GitHub for a newer release once when OxiCode opens.",
    ) {
        let out = setting(
            ui,
            theme,
            "Update: Check At Startup",
            "Ask GitHub for a newer release once when OxiCode opens.",
            s.auto_check_updates != d.auto_check_updates,
            34.0,
            18.0,
            |ui| toggle(ui, theme, &mut s.auto_check_updates),
        );
        if out.reset {
            s.auto_check_updates = d.auto_check_updates;
            action.edited = true;
        }
        action.edited |= out.changed;
    }
    let (_dot, state) = update_status(update, theme);
    let update_desc = format!("The installed build is v{}. {state}", crate::VERSION);
    if rows.hit("Update: Version", &update_desc) {
        let out = setting(
            ui,
            theme,
            "Update: Version",
            &update_desc,
            false,
            210.0,
            26.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match update.phase {
                    Phase::Available | Phase::Ready | Phase::Failed if update.release.is_some() => {
                        let label = if update.phase == Phase::Failed {
                            "Retry"
                        } else {
                            "Update now"
                        };
                        if crate::ui::primary_button(ui, label, None, theme).clicked() {
                            action.install_update = true;
                        }
                    }
                    Phase::Downloading | Phase::Installing => {
                        // The bar the status chip shows, in the row that
                        // explains what is happening.
                        let w = ui.available_width().clamp(40.0, 120.0);
                        let (rect, _) = ui.allocate_exact_size(vec2(w, 10.0), Sense::hover());
                        let fraction = if update.phase == Phase::Installing {
                            1.0
                        } else {
                            update.progress
                        };
                        crate::ui::progress_track(
                            ui.painter(),
                            rect,
                            theme,
                            fraction,
                            theme.accent,
                        );
                    }
                    Phase::Checking => {}
                    _ => {
                        if crate::ui::secondary_button(ui, "Check now", theme).clicked() {
                            action.check_updates = true;
                        }
                    }
                }
                if update.release.is_some()
                    && crate::ui::secondary_button(ui, "Notes", theme).clicked()
                {
                    action.open_releases = true;
                }
                false
            },
        );
        action.edited |= out.changed;
    }
    if rows.hit(
        "Application: About",
        "Pure Rust · egui · Kilo Code agents. The kernel ships with OxiCode.",
    ) {
        let block_top = ui.cursor().top();
        ui.add_space(10.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        icons::logo(
            ui.painter(),
            egui::Rect::from_min_size(
                pos2(rect.left() + PAD, rect.center().y - 12.0),
                Vec2::splat(24.0),
            ),
            theme.text,
        );
        ui.painter().text(
            pos2(rect.left() + PAD + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            format!("OxiCode {} · pure Rust · egui", crate::VERSION),
            theme::ui_font(12.0),
            theme.text_faint,
        );
        ui.add_space(6.0);
        let block_bottom = ui.cursor().top();
        let full = ui.max_rect();
        audit_block(
            "Application: About",
            egui::Rect::from_min_max(
                pos2(full.left(), block_top),
                pos2(full.right(), block_bottom),
            ),
            rect,
        );
    }
}

/// Windows shell integration: registers OxiCode under HKCU so Explorer's
/// "Open with" list and folder context menu offer it. Registry writes only
/// happen when the user clicks Install or Uninstall.
fn system_integration(
    ui: &mut Ui,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    let installed = crate::shell_integration::cached_status();
    let desc = format!(
        "Adds \"Open with OxiCode\" to the Explorer context menu for folders and files, and lists OxiCode under Open with for common text and code files. Stored per user, no administrator rights needed. {}",
        if installed {
            "Installed for this Windows account."
        } else {
            "Not installed."
        }
    );
    if rows.hit("System Integration: Open with OxiCode", &desc) {
        let _ = setting(
            ui,
            theme,
            "System Integration: Open with OxiCode",
            &desc,
            false,
            200.0,
            26.0,
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if installed {
                    if crate::ui::secondary_button(ui, "Uninstall", theme).clicked() {
                        action.uninstall_shell = true;
                    }
                } else if crate::ui::primary_button(ui, "Install", None, theme).clicked() {
                    action.install_shell = true;
                }
                false
            },
        );
    }
}

fn update_status(update: &Updater, theme: &Theme) -> (Color32, String) {
    match update.phase {
        Phase::Idle => (theme.text_disabled, "Not checked yet".to_string()),
        Phase::Checking => (theme.yellow, "Checking GitHub…".to_string()),
        Phase::UpToDate => (
            theme.green,
            if update.note.is_empty() {
                "You are up to date.".to_string()
            } else {
                update.note.clone()
            },
        ),
        Phase::Available => (
            theme.accent,
            format!(
                "v{} is available",
                update
                    .release
                    .as_ref()
                    .map(|r| r.version.clone())
                    .unwrap_or_default()
            ),
        ),
        Phase::Downloading => (
            theme.accent,
            format!("Downloading… {:.0}%", update.progress * 100.0),
        ),
        Phase::Installing => (
            theme.accent,
            "Installing — the editor will restart".to_string(),
        ),
        Phase::Ready => (theme.green, "Ready — restart to install".to_string()),
        Phase::Failed => {
            let color = if update.note.starts_with("No releases") {
                theme.yellow
            } else {
                theme.red
            };
            (color, update.note.clone())
        }
    }
}

fn usage_bar(ui: &mut Ui, theme: &Theme, usage: Usage) {
    let w = ui.available_width().clamp(40.0, 240.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 4.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), theme.border);
    let total = usage.total();
    if total == 0 {
        return;
    }
    let input_w = rect.width() * usage.input as f32 / total as f32;
    ui.painter().rect_filled(
        egui::Rect::from_min_max(rect.min, pos2(rect.left() + input_w, rect.bottom())),
        CornerRadius::same(2),
        theme.accent,
    );
    if usage.output > 0 {
        ui.painter().rect_filled(
            egui::Rect::from_min_max(pos2(rect.left() + input_w + 1.0, rect.top()), rect.max),
            CornerRadius::same(2),
            theme.accent.gamma_multiply(0.45),
        );
    }
}

// ── Rows ────────────────────────────────────────────────────────────────────

/// Matches setting rows against the search box and counts what survived.
fn category_heading(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.add_space(12.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    audit_block(title, rect, rect);
    ui.painter().text(
        pos2(rect.left() + PAD, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        theme::ui_medium(11.5),
        theme.text_faint,
    );
}

fn keybindings(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
    capture: &mut Option<String>,
) {
    let mut category = "";
    for item in crate::keymap::ACTIONS {
        if !rows.hit(item.title, item.desc) {
            continue;
        }
        if category != item.category {
            category = item.category;
            category_heading(ui, theme, item.category);
        }
        let text = crate::keymap::chord_text(s, item);
        let clashes = crate::keymap::conflicts(s, item.id);
        let capturing = capture.as_deref() == Some(item.id);
        let modified =
            crate::keymap::effective_chord(s, item) != crate::keymap::effective_chord(d, item);
        let out = setting(
            ui,
            theme,
            item.title,
            item.desc,
            modified,
            CONTROL_W,
            26.0,
            |ui| {
                let mut changed = false;
                // Fixed-width slots left to right: chord field, Rebind, Reset
                // and the conflict note, so the chords form one aligned column
                // and a Reset or a warning never nudges its neighbours. The
                // whole strip scales down together when the column is narrow.
                let full = CHORD_W + REBIND_W + RESET_W + CONFLICT_W + 18.0;
                let scale = (ui.available_width() / full).clamp(0.45, 1.0);
                let (chord_w, rebind_w, reset_w, conflict_w) = (
                    CHORD_W * scale,
                    REBIND_W * scale,
                    RESET_W * scale,
                    CONFLICT_W * scale,
                );
                ui.with_layout(Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0 * scale;
                    if chord_field(ui, theme, chord_w, &text, capturing).clicked() {
                        *capture = if capturing {
                            None
                        } else {
                            Some(item.id.to_string())
                        };
                        changed = true;
                    }
                    if fixed_button(ui, theme, "Rebind", rebind_w, capturing).clicked() {
                        *capture = if capturing {
                            None
                        } else {
                            Some(item.id.to_string())
                        };
                        changed = true;
                    }
                    if modified {
                        if fixed_button(ui, theme, "Reset", reset_w, false).clicked() {
                            s.keybindings.remove(item.id);
                            changed = true;
                        }
                    } else {
                        ui.allocate_space(vec2(reset_w, 26.0));
                    }
                    if !capturing && !clashes.is_empty() {
                        conflict_note(ui, theme, conflict_w, &clashes);
                    } else {
                        ui.allocate_space(vec2(conflict_w, 26.0));
                    }
                });
                changed
            },
        );
        action.edited |= out.changed;
    }
}

/// A keybinding's shortcut: a click-to-rebind field of fixed width so every
/// chord starts at the same x.
fn chord_field(ui: &mut Ui, theme: &Theme, width: f32, text: &str, capturing: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    let stroke = if capturing {
        theme.accent
    } else if resp.hovered() {
        theme.border_strong
    } else {
        theme.border
    };
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(3),
            if capturing {
                theme.accent_soft
            } else {
                theme.surface_hi
            },
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let label = if capturing { "Press keys…" } else { text };
        let color = if capturing {
            theme.accent_text
        } else {
            theme.text
        };
        ui.painter().text(
            pos2(rect.left() + 8.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::design::ellipsize(label, width - 14.0, 5.6),
            theme::ui_font(11.5),
            color,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(
        RichText::new(if capturing {
            "Press the new shortcut, or Esc to cancel"
        } else {
            "Click, then press the shortcut"
        })
        .size(11.0)
        .color(theme.text_dim),
    )
}

/// A fixed-width button so the keybinding actions keep their columns.
fn fixed_button(ui: &mut Ui, theme: &Theme, label: &str, width: f32, active: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    let stroke = if active {
        theme.accent
    } else if resp.hovered() {
        theme.border_strong
    } else {
        theme.border
    };
    let fill = if active {
        theme.accent_soft
    } else if resp.hovered() {
        theme.surface_hi
    } else {
        Color32::TRANSPARENT
    };
    if ui.is_rect_visible(rect) {
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
        }
        if active || resp.hovered() {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.0, stroke),
                StrokeKind::Inside,
            );
        }
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            crate::design::ellipsize(label, width - 6.0, 6.2),
            theme::ui_medium(12.0),
            if active {
                theme.accent_text
            } else {
                theme.text_dim
            },
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// The warning that a chord is bound twice, in its reserved column slot.
fn conflict_note(ui: &mut Ui, theme: &Theme, width: f32, clashes: &[&str]) {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().text(
            pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::design::ellipsize("Conflict", width - 2.0, 5.6),
            theme::ui_font(11.0),
            theme.yellow,
        );
    }
    let _ = resp.on_hover_text(
        RichText::new(format!("Also bound to: {}", clashes.join(", ")))
            .size(11.0)
            .color(theme.text_dim),
    );
}

/// File associations and exclude patterns: both are editable lists stored in
/// the settings file and applied to language detection and workspace scans.
fn workspace_files(
    ui: &mut Ui,
    s: &mut Settings,
    d: &Settings,
    theme: &Theme,
    rows: &mut Rows<'_>,
    action: &mut SettingsAction,
) {
    if rows.hit(
        "Files: File Associations",
        "Map a file extension to a language label, e.g. .foo -> Rust. Custom extensions highlight as that language.",
    ) && !rows.counting
    {
        let mut changed = false;
        let current: Vec<(String, String)> = s
            .file_associations
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut next = std::collections::BTreeMap::new();
        for (key, value) in &current {
            list_row(ui, 36.0, |row_ui| {
                let (ext_w, lang_w) = association_field_widths(row_ui);
                let mut edited_key = key.clone();
                text_field(
                    row_ui,
                    theme,
                    &format!("assoc-ext-{key}"),
                    &mut edited_key,
                    ext_w,
                    ".ext",
                );
                let mut edited_lang = value.clone();
                text_field(
                    row_ui,
                    theme,
                    &format!("assoc-lang-{key}"),
                    &mut edited_lang,
                    lang_w,
                    "Rust",
                );
                let known = crate::lang::Lang::from_label(&edited_lang).is_some();
                let after_fields = row_ui.available_width();
                if !known
                    && !edited_lang.trim().is_empty()
                    && after_fields > 165.0
                {
                    row_ui.label(
                        RichText::new("unknown language")
                            .size(10.5)
                            .color(theme.yellow),
                    );
                }
                let before_remove = row_ui.available_width();
                let remove = right_aligned(row_ui, |ui| {
                    crate::ui::ghost_button(ui, "Remove", theme).clicked()
                });
                if !remove {
                    let store_key = normalize_association_key(&edited_key);
                    if store_key.is_empty() {
                        if before_remove > 175.0 {
                            row_ui.label(
                                RichText::new("missing extension")
                                    .size(10.5)
                                    .color(theme.red),
                            );
                        }
                    } else {
                        next.insert(store_key, edited_lang.trim().to_string());
                    }
                }
            });
        }
        if next != s.file_associations {
            changed = true;
        }
        let (ext_id, lang_id) = (
            egui::Id::unique("settings-new-assoc-ext"),
            egui::Id::unique("settings-new-assoc-lang"),
        );
        let mut new_ext = ui
            .ctx()
            .data(|d| d.get_temp::<String>(ext_id))
            .unwrap_or_default();
        let mut new_lang = ui
            .ctx()
            .data(|d| d.get_temp::<String>(lang_id))
            .unwrap_or_default();
        list_row(ui, 36.0, |row_ui| {
            let (ext_w, lang_w) = association_field_widths(row_ui);
            text_field(
                row_ui,
                theme,
                "settings-new-assoc-ext",
                &mut new_ext,
                ext_w,
                ".foo",
            );
            text_field(
                row_ui,
                theme,
                "settings-new-assoc-lang",
                &mut new_lang,
                lang_w,
                "Rust",
            );
            let key = normalize_association_key(&new_ext);
            let can_add = !key.is_empty() && crate::lang::Lang::from_label(&new_lang).is_some();
            let add = right_aligned(row_ui, |ui| {
                crate::ui::secondary_button(ui, "Add", theme).clicked()
            });
            if add && can_add {
                next.insert(key, new_lang.trim().to_string());
                new_ext.clear();
                new_lang.clear();
                changed = true;
            }
        });
        ui.ctx()
            .data_mut(|d| d.insert_temp(ext_id, new_ext));
        ui.ctx()
            .data_mut(|d| d.insert_temp(lang_id, new_lang));
        if changed {
            s.file_associations = next;
        }
        action.edited |= changed;
        ui.add_space(4.0);
    }
    if rows.hit(
        "Files: Exclude Patterns",
        "Glob patterns hidden from search, quick open and the symbol index, e.g. node_modules, *.min.js, dist/*.",
    ) && !rows.counting
    {
        let mut changed = false;
        let mut next: Vec<String> = Vec::new();
        for (i, pattern) in s.exclude_patterns.clone().iter().enumerate() {
            list_row(ui, 36.0, |row_ui| {
                let mut edited = pattern.clone();
                text_field(
                    row_ui,
                    theme,
                    &format!("exclude-pattern-{i}"),
                    &mut edited,
                    exclude_field_w(row_ui),
                    "node_modules",
                );
                let remove = right_aligned(row_ui, |ui| {
                    crate::ui::ghost_button(ui, "Remove", theme).clicked()
                });
                if !remove && !edited.trim().is_empty() {
                    next.push(edited.trim().to_string());
                }
            });
        }
        let new_id = egui::Id::unique("settings-new-exclude");
        let mut new_pattern = ui
            .ctx()
            .data(|d| d.get_temp::<String>(new_id))
            .unwrap_or_default();
        list_row(ui, 36.0, |row_ui| {
            text_field(
                row_ui,
                theme,
                "settings-new-exclude",
                &mut new_pattern,
                exclude_field_w(row_ui),
                "dist/*",
            );
            let add = right_aligned(row_ui, |ui| {
                crate::ui::secondary_button(ui, "Add", theme).clicked()
            });
            if add && !new_pattern.trim().is_empty() {
                next.push(new_pattern.trim().to_string());
                new_pattern.clear();
                changed = true;
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(new_id, new_pattern));
        let cleaned: Vec<String> = next
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        if cleaned != s.exclude_patterns {
            s.exclude_patterns = cleaned;
            changed = true;
        }
        let _ = d;
        action.edited |= changed;
        ui.add_space(4.0);
    }
}

/// One row of an editable list under a setting: indented to the text gutter
/// and spanning to the control column's right edge, so the list's fields line
/// up with the rows above it and its buttons sit at the same right edge.
fn list_row(ui: &mut Ui, height: f32, build: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let inner_h = crate::ui::FIELD_H.min(height - 10.0);
    let off = (height - inner_h) * 0.5;
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(
                pos2(rect.left() + PAD, rect.top() + off),
                pos2(rect.right() - EDGE, rect.top() + off + inner_h),
            ))
            .layout(Layout::left_to_right(egui::Align::Center)),
    );
    row_ui.spacing_mut().item_spacing.x = 8.0;
    build(&mut row_ui);
    audit_block("list-row", rect, row_ui.min_rect());
}

/// Runs `build` in the remaining space, aligned to the row's right edge.
fn right_aligned<R>(ui: &mut Ui, build: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::right_to_left(egui::Align::Center), build)
        .inner
}

/// How wide an exclude-pattern field may grow: room for the label column's
/// list row minus its right-aligned button.
fn exclude_field_w(ui: &Ui) -> f32 {
    (ui.available_width() - 84.0).clamp(60.0, 320.0)
}

/// Widths of the extension and language fields in a file-association row,
/// leaving room for the right-aligned Remove button and any warning label.
fn association_field_widths(ui: &Ui) -> (f32, f32) {
    let room = (ui.available_width() - 84.0).max(80.0);
    let ext_w = (room * 0.45).clamp(52.0, 124.0);
    let lang_w = (room - ext_w - 8.0).clamp(52.0, 150.0);
    (ext_w, lang_w)
}

fn normalize_association_key(ext: &str) -> String {
    let clean = crate::config::normalize_ext(ext);
    if clean.is_empty() {
        String::new()
    } else {
        format!(".{clean}")
    }
}

struct Rows<'a> {
    query: &'a str,
    total: usize,
    /// Count matches without letting any row draw: the pre-pass that numbers
    /// the rail and keeps empty sections out of the list.
    counting: bool,
}

impl<'a> Rows<'a> {
    fn new(query: &'a str) -> Self {
        Self {
            query,
            total: 0,
            counting: false,
        }
    }

    fn counting(query: &'a str) -> Self {
        Self {
            query,
            total: 0,
            counting: true,
        }
    }

    fn hit(&mut self, title: &str, desc: &str) -> bool {
        if self.query.is_empty() {
            return !self.counting;
        }
        let q = self.query.to_lowercase();
        let matched = title.to_lowercase().contains(&q) || desc.to_lowercase().contains(&q);
        if matched {
            self.total += 1;
        }
        matched && !self.counting
    }
}

struct RowOut {
    changed: bool,
    reset: bool,
}

/// One row's allocated geometry, recorded when an audit is running so tests
/// can prove that text and controls stay inside their row and that
/// consecutive rows never overlap.
#[derive(Clone, Debug)]
pub struct RowAudit {
    pub title: String,
    pub row: egui::Rect,
    /// Title and description galley rects.
    pub text: Vec<egui::Rect>,
    /// The control zone the row declared, when it has a control.
    pub control: Option<egui::Rect>,
    /// The union of everything the control (or block) actually allocated.
    pub child: egui::Rect,
    pub stacked: bool,
}

thread_local! {
    static ROW_AUDIT: std::cell::RefCell<Option<Vec<RowAudit>>> =
        const { std::cell::RefCell::new(None) };
}

/// Start recording row geometry for the next frame.
pub fn audit_begin() {
    ROW_AUDIT.with(|cell| *cell.borrow_mut() = Some(Vec::new()));
}

/// Stop recording and return the rows recorded since [`audit_begin`].
pub fn audit_take() -> Vec<RowAudit> {
    ROW_AUDIT.with(|cell| cell.borrow_mut().take().unwrap_or_default())
}

fn audit_push(entry: RowAudit) {
    ROW_AUDIT.with(|cell| {
        if let Some(rows) = cell.borrow_mut().as_mut() {
            rows.push(entry);
        }
    });
}

fn audit_block(title: &str, rect: egui::Rect, child: egui::Rect) {
    audit_push(RowAudit {
        title: title.to_string(),
        row: rect,
        text: Vec::new(),
        control: None,
        child,
        stacked: false,
    });
}

/// One setting row: name, description under it, control on the right, and a
/// hairline under the whole thing.
///
/// Wide rows lay the control out in the shared right-hand column, right
/// aligned to the row edge and at the width the row asks for (`control_w`, so
/// number boxes stay small and pickers stay readable). Narrow rows stack: the
/// title and description span the text gutter and the control sits under them
/// across the full row width, so a narrow pane has no leftover empty column.
#[allow(clippy::too_many_arguments)]
fn setting(
    ui: &mut Ui,
    theme: &Theme,
    title: &str,
    desc: &str,
    modified: bool,
    control_w: f32,
    control_h: f32,
    control: impl FnOnce(&mut Ui) -> bool,
) -> RowOut {
    let width = ui.available_width();
    let stacked = width < STACK_ROW_W;
    let column_w = control_column_w(width);
    let gutter_w = (width - PAD - EDGE).max(120.0);
    let text_w = if stacked {
        gutter_w
    } else {
        (width - PAD - EDGE - column_w - 30.0).max(120.0)
    };
    let title_galley =
        ui.painter()
            .layout(title.to_owned(), theme::ui_font(13.0), theme.text, text_w);
    let desc_galley = ui.painter().layout(
        desc.to_owned(),
        theme::ui_font(12.0),
        theme.text_faint,
        text_w,
    );
    let title_size = title_galley.size();
    let desc_size = desc_galley.size();
    let text_h = title_size.y + 3.0 + desc_size.y;
    let row_top = ui.cursor().top();
    let left = ui.cursor().left();
    let top = row_top + 12.0;

    // Lay the control out first so the row can reserve exactly the height the
    // control really takes: rounded buttons are a couple of pixels taller than
    // fields, and multi-chip controls grow with their chips, so a fixed guess
    // would paint past the row's bottom edge and over the next row.
    let (zone_left, zone_w, control_top, layout) = if stacked {
        (
            left + PAD,
            gutter_w,
            top + text_h + 10.0,
            Layout::left_to_right(egui::Align::Min),
        )
    } else {
        let zone_w = control_w.clamp(34.0, column_w.max(34.0));
        (
            left + width - EDGE - zone_w,
            zone_w,
            top,
            Layout::right_to_left(egui::Align::Min),
        )
    };
    let zone_rect = egui::Rect::from_min_size(
        pos2(zone_left, control_top),
        vec2(zone_w, control_h.max(1.0)),
    );
    let mut zone_ui = ui.new_child(egui::UiBuilder::new().max_rect(zone_rect).layout(layout));
    zone_ui.set_clip_rect(ui.clip_rect());
    zone_ui.spacing_mut().item_spacing.x = 6.0;
    let mut out = RowOut {
        changed: false,
        reset: false,
    };
    out.changed = control(&mut zone_ui);
    let child = zone_ui.min_rect();
    // Reserve the union of what the control painted, so a widget taller than
    // its declared height pushes the row's bottom edge down instead of spilling
    // into the next row.
    let child_bottom = if child.is_positive() {
        (child.bottom() - row_top).max(0.0)
    } else {
        0.0
    };
    let row_h = if stacked {
        child_bottom.max(12.0 + text_h + 10.0) + 12.0
    } else {
        (12.0 + text_h + 12.0).max(child_bottom + 12.0).max(52.0)
    };
    let (_, rect) = ui.allocate_space(vec2(width, row_h));
    let hovered = ui.rect_contains_pointer(rect);
    let top = rect.top() + 12.0;
    let title_rect = egui::Rect::from_min_size(pos2(rect.left() + PAD, top), title_size);
    let desc_rect =
        egui::Rect::from_min_size(pos2(rect.left() + PAD, top + title_size.y + 3.0), desc_size);
    ui.painter()
        .galley(pos2(rect.left() + PAD, top), title_galley, theme.text);
    ui.painter().galley(
        pos2(rect.left() + PAD, top + title_size.y + 3.0),
        desc_galley,
        theme.text_faint,
    );
    if modified {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(pos2(rect.left() + PAD - 8.0, top), vec2(2.0, row_h - 24.0)),
            CornerRadius::same(1),
            theme.accent,
        );
    }

    // The arrow owns the pointer once it is under it, so the row's own hover
    // flag cannot decide whether it exists: check the arrow's rect too.
    let hit = egui::Rect::from_center_size(
        pos2(
            rect.right() - EDGE - if stacked { 0.0 } else { column_w } - 18.0,
            top + 6.0,
        ),
        Vec2::splat(18.0),
    );
    if modified && (hovered || ui.rect_contains_pointer(hit)) {
        let reset = ui.interact(
            hit,
            ui.scope_id().with(("settings-reset", title)),
            Sense::click(),
        );
        if reset.hovered() {
            ui.painter()
                .rect_filled(hit, CornerRadius::same(4), theme.surface_hi);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(hit.center(), Vec2::splat(12.0)),
            Icon::Undo,
            theme.text_faint,
            1.1,
        );
        if reset.clicked() {
            out.reset = true;
        }
        let _ = reset.on_hover_text(
            RichText::new("Reset this setting")
                .size(11.0)
                .color(theme.text_dim),
        );
    }

    audit_push(RowAudit {
        title: title.to_string(),
        row: rect,
        text: vec![title_rect, desc_rect],
        control: Some(zone_rect),
        child,
        stacked,
    });

    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.bottom() - 0.5),
            pos2(rect.right(), rect.bottom() - 0.5),
        ],
        Stroke::new(1.0, theme.border_soft),
    );
    out
}

// ── Controls ────────────────────────────────────────────────────────────────

/// A read-only value drawn like one of the row's fields: used where a setting
/// reports state instead of editing it (the active model), so the value reads
/// as a control sitting in the row instead of floating text.
fn value_field(ui: &mut Ui, theme: &Theme, text: &str, max_width: f32) {
    let w = ui.available_width().min(max_width).max(60.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, crate::ui::FIELD_H), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        theme.surface_hi,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(text, rect.width() - 20.0, 6.4),
        theme::ui_font(12.5),
        theme.text_dim,
    );
}

/// A button whose label shrinks to an ellipsis rather than painting past the
/// control column when the column gets narrow.
fn fitted_button(ui: &mut Ui, theme: &Theme, label: &str, primary: bool) -> Response {
    let room = ui.available_width();
    let pad = if primary { 30.0 } else { 22.0 };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::ui_medium(12.0), theme.text);
    let text = if galley.size().x + pad > room && room > pad + 14.0 {
        crate::design::ellipsize(label, room - pad - 2.0, 6.4)
    } else {
        label.to_string()
    };
    if primary {
        crate::ui::primary_button(ui, &text, None, theme)
    } else {
        crate::ui::secondary_button(ui, &text, theme)
    }
}

/// DARK / LIGHT / System segmented switch for the colour theme. Laid out on
/// explicit rects so it fits the control column without spilling out, with
/// the label size stepping down if the segments get tight.
fn mode_switch(ui: &mut Ui, theme: &Theme, current: theme::Mode) -> theme::Mode {
    let modes = [theme::Mode::Dark, theme::Mode::Light, theme::Mode::System];
    let labels = ["DARK", "LIGHT", "System"];
    let total = ui.available_width().max(60.0);
    let gap = 4.0;
    let w = ((total - gap * 2.0) / 3.0).max(18.0);
    let mut size = 10.5f32;
    loop {
        let widest = labels
            .iter()
            .map(|l| {
                ui.painter()
                    .layout_no_wrap((*l).to_owned(), theme::ui_medium(size), theme.text)
                    .size()
                    .x
            })
            .fold(0.0f32, f32::max);
        if widest <= w - 6.0 || size <= 7.5 {
            break;
        }
        size -= 0.5;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(total, 26.0), Sense::hover());
    let mut picked = current;
    for (i, (mode, label)) in modes.iter().zip(labels).enumerate() {
        let seg = egui::Rect::from_min_size(
            pos2(rect.left() + i as f32 * (w + gap), rect.top()),
            vec2(w, 26.0),
        );
        let resp = ui.interact(seg, ui.scope_id().with(("mode-switch", i)), Sense::click());
        let on = *mode == current;
        let fill = if on { theme.accent } else { theme.surface_hi };
        let stroke = if on {
            theme.accent
        } else if resp.hovered() {
            theme.border_strong
        } else {
            theme.border
        };
        ui.painter().rect(
            seg,
            CornerRadius::same(4),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        ui.painter().text(
            seg.center(),
            egui::Align2::CENTER_CENTER,
            label,
            theme::ui_medium(size),
            if on {
                theme::on_accent(fill)
            } else {
                theme.text_dim
            },
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            picked = *mode;
        }
    }
    picked
}

/// Accent presets as colour dots; the active one carries a ring.
fn accent_picker(ui: &mut Ui, theme: &Theme, current: theme::Accent) -> Option<theme::Accent> {
    let mut picked = None;
    let total = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(total, 18.0), Sense::hover());
    for (i, accent) in theme::Accent::ALL.iter().enumerate() {
        let dot = egui::Rect::from_min_size(
            pos2(rect.left() + i as f32 * 24.0, rect.top()),
            vec2(18.0, 18.0),
        );
        let resp = ui.interact(dot, ui.scope_id().with(("accent", i)), Sense::click());
        let center = dot.center();
        ui.painter().circle_filled(center, 7.0, accent.swatch());
        if *accent == current {
            ui.painter()
                .circle_stroke(center, 9.0, Stroke::new(1.5, theme.text));
        } else if resp.hovered() {
            ui.painter()
                .circle_stroke(center, 9.0, Stroke::new(1.0, theme.border_strong));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            picked = Some(*accent);
        }
        let _ = resp.on_hover_text(accent.label());
    }
    picked
}

/// On/off settings use the app's switch rather than a VS Code checkbox: the
/// rest of OxiCode reads this way, so settings should too.
fn toggle(ui: &mut Ui, theme: &Theme, value: &mut bool) -> bool {
    crate::ui::switch(ui, value, theme).changed()
}

/// The bundled library plus a file pick, in the order the menu shows them.
const SOUND_OPTIONS: [(&str, &str); 10] = [
    ("none", "None"),
    ("chime", "Chime"),
    ("ding", "Ding"),
    ("pop", "Pop"),
    ("alert", "Alert"),
    ("success", "Success"),
    ("complete", "Complete"),
    ("approval", "Approval"),
    ("error", "Error"),
    ("question", "Question"),
];

/// A sound row's control: the pick as a dropdown, with a play button that
/// previews whatever is set — the same pairing Barang uses.
fn sound_picker(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    kind: notify::Kind,
    value: &mut Option<String>,
    volume: f32,
) -> bool {
    let current = value
        .clone()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| kind.default_sound().to_string());
    ui.spacing_mut().item_spacing.x = 8.0;
    if play_button(ui, theme) {
        notify::play(&current, volume);
    }
    let mut labels: Vec<String> = SOUND_OPTIONS.iter().map(|(_, l)| l.to_string()).collect();
    let custom_index = SOUND_OPTIONS.len();
    let index = if notify::is_custom(&current) {
        labels.push(notify::label(&current));
        custom_index
    } else {
        labels.push("Choose File…".to_string());
        SOUND_OPTIONS
            .iter()
            .position(|(key, _)| *key == current)
            .unwrap_or(0)
    };
    let refs: Vec<&str> = labels.iter().map(|l| l.as_str()).collect();
    match dropdown(ui, theme, id, &refs, index) {
        Some(pick) if pick == custom_index => {
            let Some(file) = rfd::FileDialog::new()
                .set_title("Choose a notification sound")
                .add_filter("WAV audio", &["wav"])
                .pick_file()
            else {
                return false;
            };
            let path = format!("file:{}", file.display());
            notify::play(&path, volume);
            *value = Some(path);
            true
        }
        Some(pick) => {
            let (key, _) = SOUND_OPTIONS[pick];
            *value = Some(key.to_string());
            if key != "none" {
                notify::play(key, volume);
            }
            true
        }
        None => false,
    }
}

fn play_button(ui: &mut Ui, theme: &Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let hot = resp.hovered();
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        if hot { theme.surface_hi } else { theme.surface },
        Stroke::new(
            1.0,
            if hot {
                theme.border_strong
            } else {
                theme.border
            },
        ),
        StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(12.0)),
        Icon::Play,
        if hot { theme.text } else { theme.text_dim },
        1.2,
    );
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(
        RichText::new("Preview this sound")
            .size(11.0)
            .color(theme.text_dim),
    )
    .clicked()
}

fn dropdown(ui: &mut Ui, theme: &Theme, id: &str, labels: &[&str], index: usize) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    dropdown_in(ui, theme, id, labels, index, rect, rect.width())
}

/// The same picker, placed on a rect the caller already owns (the API client
/// puts the method and body pickers inline, not in a full-width row).
pub(crate) fn dropdown_in(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    labels: &[&str],
    index: usize,
    rect: egui::Rect,
    menu_w: f32,
) -> Option<usize> {
    dropdown_tinted(ui, theme, id, labels, index, rect, menu_w, theme.text)
}

/// Same picker with a coloured label, which is how the API client tints the
/// HTTP verb it is about to send.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dropdown_tinted(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    labels: &[&str],
    index: usize,
    rect: egui::Rect,
    menu_w: f32,
    label_color: Color32,
) -> Option<usize> {
    let resp = ui.interact(rect, ui.scope_id().with(("dropdown", id)), Sense::click());
    let _ = &resp;
    let open_id = egui::Id::unique(("settings-dropdown", id));
    let mut open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let mut just_opened = false;
    if resp.clicked() {
        just_opened = !open;
        open = just_opened;
    }
    let stroke = if open || resp.hovered() {
        theme.border_strong
    } else {
        theme.border
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        theme.surface_hi,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    let label = labels.get(index).copied().unwrap_or("");
    ui.painter().text(
        pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::design::ellipsize(label, rect.width() - 34.0, 6.4),
        theme::ui_font(13.0),
        label_color,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(12.0),
        ),
        Icon::ChevronDown,
        theme.text_faint,
        1.1,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let mut picked = None;
    if open {
        let mut list = egui::Rect::NOTHING;
        egui::Area::new(open_id.with("list"))
            .order(crate::ui::MODAL_ORDER)
            .fixed_pos(pos2(rect.left(), rect.bottom() + 2.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(theme.surface_hi)
                    .stroke(Stroke::new(1.0, theme.border_strong))
                    .corner_radius(CornerRadius::same(3))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_black_alpha(80),
                    })
                    .inner_margin(egui::Margin::symmetric(0, 4))
                    .show(ui, |ui| {
                        ui.set_min_width(menu_w);
                        for (i, label) in labels.iter().enumerate() {
                            let (item, item_resp) =
                                ui.allocate_exact_size(vec2(rect.width(), 24.0), Sense::click());
                            if item_resp.hovered() {
                                ui.painter()
                                    .rect_filled(item, CornerRadius::ZERO, theme.accent);
                            }
                            ui.painter().text(
                                pos2(item.left() + 8.0, item.center().y),
                                egui::Align2::LEFT_CENTER,
                                *label,
                                theme::ui_font(13.0),
                                if item_resp.hovered() {
                                    theme::on_accent(theme.accent)
                                } else if i == index {
                                    theme.text
                                } else {
                                    theme.text_dim
                                },
                            );
                            if i == index {
                                icons::paint(
                                    ui.painter(),
                                    egui::Rect::from_center_size(
                                        pos2(item.right() - 12.0, item.center().y),
                                        Vec2::splat(11.0),
                                    ),
                                    Icon::Check,
                                    if item_resp.hovered() {
                                        theme::on_accent(theme.accent)
                                    } else {
                                        theme.text_faint
                                    },
                                    1.2,
                                );
                            }
                            if item_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if item_resp.clicked() {
                                picked = Some(i);
                            }
                        }
                    });
                list = ui.min_rect();
            });
        let clicked_out = !just_opened
            && ui.ctx().input(|i| {
                i.pointer.any_click()
                    && i.pointer
                        .interact_pos()
                        .map(|p| !list.expand(6.0).contains(p))
                        .unwrap_or(false)
            });
        if picked.is_some() || clicked_out || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
    picked
}

/// A number box that edits a float in place; returns `true` when it changed.
fn number_field(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    value: &mut f32,
    min: f32,
    max: f32,
    step: f32,
) -> bool {
    let buf_id = egui::Id::unique(("settings-number", id));
    let mut buf = ui
        .ctx()
        .data(|d| d.get_temp::<String>(buf_id))
        .unwrap_or_else(|| format_number(*value, step));
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), crate::ui::FIELD_H),
        Sense::hover(),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        theme.surface_hi,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );
    let resp = crate::ui::input(
        ui,
        rect.shrink2(vec2(8.0, 0.0)),
        &mut buf,
        crate::ui::Field::new(id, 13.0, theme),
    );
    let mut changed = false;
    if resp.changed() {
        if let Ok(parsed) = buf.trim().parse::<f32>() {
            let clamped = (parsed / step).round() * step;
            *value = clamped.clamp(min, max);
            changed = true;
        }
    }
    if resp.lost_focus() {
        buf = format_number(*value, step);
        ui.ctx().data_mut(|d| d.insert_temp(buf_id, buf));
    } else {
        ui.ctx().data_mut(|d| d.insert_temp(buf_id, buf));
    }
    changed
}

/// Zoom-style field: shows a percentage, edits a percentage.
fn percent_field(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    value: &mut f32,
    min: f32,
    max: f32,
) -> bool {
    let buf_id = egui::Id::unique(("settings-percent", id));
    let mut buf = ui
        .ctx()
        .data(|d| d.get_temp::<String>(buf_id))
        .unwrap_or_else(|| format!("{:.0}%", *value));
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), crate::ui::FIELD_H),
        Sense::hover(),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        theme.surface_hi,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );
    let resp = crate::ui::input(
        ui,
        rect.shrink2(vec2(8.0, 0.0)),
        &mut buf,
        crate::ui::Field::new(id, 13.0, theme),
    );
    let mut changed = false;
    if resp.changed() {
        let digits: String = buf.chars().filter(|c| c.is_ascii_digit()).collect();
        if let Ok(parsed) = digits.parse::<f32>() {
            *value = parsed.clamp(min, max);
            changed = true;
        }
    }
    if resp.lost_focus() {
        buf = format!("{:.0}%", *value);
    }
    ui.ctx().data_mut(|d| d.insert_temp(buf_id, buf));
    changed
}

fn text_field(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    buf: &mut String,
    width: f32,
    hint: &str,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(width, crate::ui::FIELD_H), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        theme.surface_hi,
        Stroke::new(1.0, theme.border),
        StrokeKind::Inside,
    );
    crate::ui::input(
        ui,
        rect.shrink2(vec2(8.0, 0.0)),
        buf,
        crate::ui::Field::new(id, 12.5, theme)
            .hint(hint)
            .hint_color(theme.text_disabled),
    )
    .changed()
}

// ── Small helpers ───────────────────────────────────────────────────────────

fn format_number(value: f32, step: f32) -> String {
    if step >= 1.0 {
        format!("{:.0}", value)
    } else {
        format!("{value:.1}")
    }
}

fn title_case(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_cost(cost: f64) -> String {
    if cost > 0.0 {
        format!("${cost:.4}")
    } else {
        "—".to_string()
    }
}
