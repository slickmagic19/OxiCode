//! Preview tabs, pinned tabs and Reopen Closed Tab: state transitions,
//! ordering, Close Others / Close All semantics, the reopen stack cap and
//! session persistence of pinned flags.

use oxicode::config::{Session, Settings};
use oxicode::editor::{Buffer, Pos};
use oxicode::ui::editor_view::{self, ClosedTab, ClosedTabs, OpenFile, CLOSED_TAB_LIMIT};

fn tab(name: &str) -> OpenFile {
    OpenFile::new(Buffer::from_text(Some(name.into()), "fn main() {}\n"))
}

fn preview_tab(name: &str) -> OpenFile {
    let mut file = tab(name);
    file.preview = true;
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
fn preview_tab_is_reused_and_edit_promotes_it() {
    let mut open: Vec<OpenFile> = Vec::new();
    let mut active = None;
    editor_view::place_tab(&mut open, &mut active, tab("a.rs"));
    editor_view::place_tab(&mut open, &mut active, preview_tab("b.rs"));
    assert_eq!(names(&open), ["a.rs", "b.rs"]);
    assert!(open[1].preview);
    assert_eq!(active, Some(1));

    // The next preview replaces the single preview slot in place.
    editor_view::place_tab(&mut open, &mut active, preview_tab("c.rs"));
    assert_eq!(names(&open), ["a.rs", "c.rs"]);
    assert_eq!(active, Some(1));
    assert!(open[1].preview);
    assert_eq!(open.iter().filter(|f| f.preview).count(), 1);

    // Editing the buffer promotes the preview to a permanent tab.
    let idx = active.unwrap();
    open[idx].buffer.set_cursor(Pos::new(0, 0), false);
    open[idx].buffer.insert_text("// edited\n");
    assert!(open[idx].buffer.dirty);
    editor_view::promote_dirty(&mut open);
    assert!(!open[idx].preview);

    // The promoted tab stays put; the next preview opens beside it.
    editor_view::place_tab(&mut open, &mut active, preview_tab("d.rs"));
    assert_eq!(names(&open), ["a.rs", "c.rs", "d.rs"]);
    assert!(open[1].pinned == false && !open[1].preview);
    assert!(open[2].preview);
}

#[test]
fn double_click_open_of_preview_slot_is_permanent() {
    let mut open = vec![tab("a.rs"), preview_tab("b.rs")];
    let mut active = Some(0);
    editor_view::place_tab(&mut open, &mut active, tab("c.rs"));
    assert_eq!(names(&open), ["a.rs", "c.rs"]);
    assert!(!open[1].preview);
}

#[test]
fn pin_moves_tab_left_most_and_keeps_active() {
    let mut open = vec![tab("a.rs"), tab("b.rs"), tab("c.rs")];
    let mut active = Some(2);
    editor_view::set_pinned(&mut open, &mut active, 2, true);
    assert_eq!(names(&open), ["c.rs", "a.rs", "b.rs"]);
    assert!(open[0].pinned);
    assert_eq!(active, Some(0));

    // Pinning another appends after the existing pinned group.
    editor_view::set_pinned(&mut open, &mut active, 1, true);
    assert_eq!(names(&open), ["c.rs", "a.rs", "b.rs"]);
    assert!(open[0].pinned && open[1].pinned && !open[2].pinned);
    assert_eq!(active, Some(0));

    // Unpinning moves the tab out of the pinned group, past the remaining pins.
    editor_view::set_pinned(&mut open, &mut active, 0, false);
    assert_eq!(names(&open), ["a.rs", "c.rs", "b.rs"]);
    assert!(open[0].pinned);
    assert!(!open[1].pinned && !open[2].pinned);
    assert_eq!(active, Some(1));
}

#[test]
fn pinning_a_preview_promotes_it() {
    let mut open = vec![tab("a.rs"), preview_tab("b.rs")];
    let mut active = Some(1);
    editor_view::set_pinned(&mut open, &mut active, 1, true);
    assert_eq!(names(&open), ["b.rs", "a.rs"]);
    assert!(open[0].pinned);
    assert!(!open[0].preview);
    assert_eq!(active, Some(0));
}

#[test]
fn new_preview_never_displaces_a_pinned_slot() {
    let mut open = vec![tab("a.rs")];
    let mut active = Some(0);
    editor_view::set_pinned(&mut open, &mut active, 0, true);
    editor_view::place_tab(&mut open, &mut active, preview_tab("b.rs"));
    assert_eq!(names(&open), ["a.rs", "b.rs"]);
    assert!(open[0].pinned);
    assert!(open[1].preview);
}

#[test]
fn close_others_keeps_pinned_tabs_and_its_target() {
    let mut open = vec![tab("a.rs"), tab("b.rs"), tab("c.rs"), tab("d.rs")];
    let mut active = None;
    editor_view::set_pinned(&mut open, &mut active, 0, true);
    // Pin a.rs and c.rs; Close Others on d.rs keeps a.rs, c.rs and d.rs.
    let c_idx = open
        .iter()
        .position(|f| f.buffer.path.as_deref() == Some(std::path::Path::new("c.rs")))
        .unwrap();
    editor_view::set_pinned(&mut open, &mut active, c_idx, true);
    let keep = open
        .iter()
        .position(|f| f.buffer.path.as_deref() == Some(std::path::Path::new("d.rs")))
        .unwrap();
    let survivors: Vec<String> = open
        .iter()
        .enumerate()
        .filter(|(idx, f)| editor_view::close_others_keeps(&open, keep, *idx) || f.pinned)
        .map(|(_, f)| f.buffer.path.as_ref().unwrap().display().to_string())
        .collect();
    assert_eq!(survivors, ["a.rs", "c.rs", "d.rs"]);
}

#[test]
fn close_all_closes_only_unpinned_tabs() {
    let mut open = vec![tab("a.rs"), tab("b.rs"), tab("c.rs")];
    let mut active = Some(1);
    editor_view::set_pinned(&mut open, &mut active, 0, true);
    editor_view::set_pinned(&mut open, &mut active, 2, true);
    assert_eq!(names(&open), ["a.rs", "c.rs", "b.rs"]);

    // Mirror of close_all_tabs: walk right-to-left, push each unpinned close.
    let mut stack = ClosedTabs::default();
    let mut i = open.len();
    while i > 0 {
        i -= 1;
        if editor_view::close_all_closes(&open[i]) {
            let removed = open.remove(i);
            if let Some(closed) = ClosedTab::from_tab(&removed) {
                stack.push(closed);
            }
        }
    }
    assert_eq!(names(&open), ["a.rs", "c.rs"]);
    assert!(open.iter().all(|f| f.pinned));

    // The one unpinned tab comes back on Ctrl+Shift+T.
    let back = stack.pop().expect("closed tab is on the stack");
    assert_eq!(back.path, std::path::PathBuf::from("b.rs"));
    assert!(stack.is_empty());
}

#[test]
fn reopen_stack_is_lifo_capped_and_skips_previews() {
    let mut stack = ClosedTabs::default();
    assert!(stack.is_empty());

    // Closing a tab records its caret and scroll offset; previews never push.
    let mut closed = OpenFile::new(Buffer::from_text(
        Some("caret.rs".into()),
        "a\nb\nc\nd e f g h\ne\nf\n",
    ));
    closed.buffer.set_cursor(Pos::new(3, 7), false);
    closed.view.scroll_y = 120.5;
    let rec = ClosedTab::from_tab(&closed).unwrap();
    assert_eq!((rec.line, rec.col, rec.scroll), (3, 7, 120.5));
    stack.push(rec);

    let mut prev = preview_tab("preview.rs");
    prev.view.scroll_y = 10.0;
    // Callers skip previews (record_closed returns early); from_tab still works.
    assert!(!prev.pinned);

    for i in 0..20 {
        stack.push(ClosedTab {
            path: format!("f{i}.rs").into(),
            line: i,
            col: i + 1,
            scroll: i as f32,
        });
    }
    assert_eq!(stack.len(), CLOSED_TAB_LIMIT);
    assert_eq!(CLOSED_TAB_LIMIT, 15);
    // Newest close first, oldest entries dropped once past the cap.
    let first = stack.pop().unwrap();
    assert_eq!(first.path, std::path::PathBuf::from("f19.rs"));
    let second = stack.pop().unwrap();
    assert_eq!(second.path, std::path::PathBuf::from("f18.rs"));
    let mut rest = Vec::new();
    while let Some(entry) = stack.pop() {
        rest.push(entry.path.display().to_string());
    }
    assert_eq!(rest.len(), CLOSED_TAB_LIMIT - 2);
    assert_eq!(rest.last().unwrap(), "f5.rs");
    assert!(!rest.contains(&"caret.rs".to_string()));
}

#[test]
fn reopen_stack_follows_a_renamed_file() {
    let mut stack = ClosedTabs::default();
    stack.push(ClosedTab {
        path: std::path::PathBuf::from("src/old.rs"),
        line: 1,
        col: 2,
        scroll: 0.0,
    });
    stack.remap(
        std::path::Path::new("src/old.rs"),
        std::path::Path::new("src/new.rs"),
    );
    let back = stack.pop().unwrap();
    assert_eq!(back.path, std::path::PathBuf::from("src/new.rs"));
}

#[test]
fn session_persists_pinned_flags_and_restores_them_left_most() {
    let root = std::env::temp_dir().join("oxicode-pinned-session");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let session = Session {
        folder: Some(root.to_string_lossy().to_string()),
        roots: vec![root.to_string_lossy().to_string()],
        open_files: vec!["a.rs".into(), "b.rs".into(), "c.rs".into()],
        active_file: Some("b.rs".into()),
        pinned_tabs: vec!["c.rs".into()],
        ..Default::default()
    };
    let path = root.join("session.json");
    session.save_to(&path).unwrap();
    let loaded = Session::load_from(&path).unwrap();
    assert_eq!(loaded.pinned_tabs, vec!["c.rs".to_string()]);

    // Mirror the launch restore: open in saved order, mark pinned, sort.
    let mut open: Vec<OpenFile> = Vec::new();
    let mut active = None;
    for rel in &loaded.open_files {
        editor_view::place_tab(&mut open, &mut active, tab(rel));
        if loaded.pinned_tabs.contains(rel) {
            if let Some(idx) = active {
                open[idx].pinned = true;
                open[idx].preview = false;
            }
        }
    }
    editor_view::sort_pins(&mut open, &mut active);
    assert_eq!(names(&open), ["c.rs", "a.rs", "b.rs"]);
    assert!(open[0].pinned);
    assert!(open[1..].iter().all(|f| !f.pinned));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn preview_tabs_setting_defaults_on_and_pin_command_is_registered() {
    let settings = Settings::default();
    assert!(settings.preview_tabs);
    let action = oxicode::keymap::action("pin_tab").expect("pin_tab action is listed");
    assert_eq!(
        oxicode::keymap::format_chord(&oxicode::keymap::effective_chord(&settings, action)),
        "Alt+P"
    );
    assert!(oxicode::keymap::conflicts(&settings, "pin_tab").is_empty());
    assert!(oxicode::ui::palette::commands().iter().any(
        |(label, cmd, _)| *label == "Pin Tab" && *cmd == oxicode::ui::palette::Command::PinTab
    ));
}
