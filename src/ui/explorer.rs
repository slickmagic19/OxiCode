//! Explorer and search, laid out the way Visual Studio Code does it: an
//! open-editors list above the folder tree, 22 px rows with chevrons and type
//! icons, indent guides, and a search view that groups hits under their file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Color32, CornerRadius, RichText, Sense, Stroke, Ui};

use crate::design;
use crate::file_icons;
use crate::fs_ops::{self, Entry, ReplacePreview, SearchHit};
use crate::icons::{self, Icon};
use crate::theme::{self, space, Theme};
use crate::ui::sidebar;

/// Height of one tree row.
const ROW_H: f32 = 22.0;
/// Indent added per level of nesting.
const INDENT: f32 = 10.0;
/// Rough advance of one character at the sidebar's label size.
const CHAR_W: f32 = 6.0;

pub struct TreeState {
    pub open: HashSet<PathBuf>,
    children: HashMap<PathBuf, Vec<Entry>>,
    pub refresh_token: u64,
    pub open_editors_open: bool,
    pub root_open: bool,
    /// Whether each extra workspace root is expanded in the tree.
    pub roots_open: HashMap<PathBuf, bool>,
    /// Last row the person clicked; new entries are created beside it.
    pub selected: Option<PathBuf>,
    /// Position, path and time of the last row click, for click-pair detection
    /// that survives the tree moving under the pointer.
    last_click: Option<(egui::Pos2, PathBuf, std::time::Instant)>,
    /// Row currently being dragged to a new folder.
    pub dragging: Option<PathBuf>,
}

impl Default for TreeState {
    fn default() -> Self {
        Self {
            open: HashSet::new(),
            children: HashMap::new(),
            refresh_token: 0,
            open_editors_open: true,
            root_open: true,
            roots_open: HashMap::new(),
            selected: None,
            last_click: None,
            dragging: None,
        }
    }
}

impl TreeState {
    pub fn invalidate(&mut self) {
        self.children.clear();
        self.refresh_token += 1;
    }

    pub fn collapse_all(&mut self) {
        self.open.clear();
    }

    fn children_of(&mut self, path: &Path) -> &Vec<Entry> {
        if !self.children.contains_key(path) {
            let entries = fs_ops::list_dir(path);
            self.children.insert(path.to_path_buf(), entries);
        }
        self.children.get(path).expect("children inserted above")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum FsAction {
    /// Single click: show the file in the preview tab.
    OpenFile(PathBuf),
    /// Double click: open the file as a normal, pinned tab.
    OpenFilePermanent(PathBuf),
    NewEntry {
        parent: PathBuf,
        is_dir: bool,
    },
    Rename(PathBuf),
    Delete(PathBuf),
    FileHistory(PathBuf),
    OpenTrash,
    Duplicate(PathBuf),
    CompareWith(PathBuf),
    Move {
        from: PathBuf,
        to_dir: PathBuf,
    },
    Reveal(PathBuf),
    /// Add another root folder to the workspace.
    AddFolder,
    /// Close one root folder of a multi-root workspace.
    RemoveRoot(PathBuf),
    Refresh,
    CollapseAll,
    CloseEditor(PathBuf),
    CloseOthers(PathBuf),
    CopyPath(PathBuf),
}

/// One open editor, as the tree needs to see it.
pub struct EditorRef<'a> {
    pub path: &'a Path,
    pub name: &'a str,
    pub dirty: bool,
}

/// An entry being named inline in the tree.
pub struct NewEntry {
    pub parent: PathBuf,
    pub is_dir: bool,
    pub name: String,
    pub focus: bool,
    pub error: Option<String>,
    /// Whether the field ever held the keyboard, so losing it later means the
    /// person clicked away rather than the field still waiting to focus.
    pub had_focus: bool,
}

impl NewEntry {
    pub fn new(parent: PathBuf, is_dir: bool) -> Self {
        Self {
            parent,
            is_dir,
            name: String::new(),
            focus: true,
            error: None,
            had_focus: false,
        }
    }
}

/// What the naming row asked for this frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CreateAction {
    Submit,
    Cancel,
}

/// Look and feel shared by every tree row.
#[derive(Clone, Copy)]
struct Look<'a> {
    theme: &'a Theme,
    active: Option<&'a Path>,
    /// Paths of open buffers that differ from disk, for the tree's unsaved dots.
    dirty: &'a HashSet<&'a Path>,
}

/// Everything the tree needs beyond its own state: how to draw, which file is
/// active, and whether the OPEN EDITORS block is enabled.
#[derive(Clone, Copy)]
pub struct TreeStyle<'a> {
    pub theme: &'a Theme,
    pub active: Option<&'a Path>,
    pub show_editors: bool,
}

#[derive(Default)]
pub struct TreeOutcome {
    pub action: Option<FsAction>,
    pub create: Option<CreateAction>,
}

pub fn show_tree(
    ui: &mut Ui,
    root: &Path,
    tree: &mut TreeState,
    style: TreeStyle<'_>,
    editors: &[EditorRef<'_>],
    new: &mut Option<NewEntry>,
) -> TreeOutcome {
    show_roots(
        ui,
        std::slice::from_ref(&root.to_path_buf()),
        tree,
        style,
        editors,
        new,
    )
}

/// The explorer tree for one or more workspace root folders. Each root is its
/// own collapsible section followed by an "Add Folder" control, and each root
/// header offers a context menu to add or remove roots.
pub fn show_roots(
    ui: &mut Ui,
    roots: &[PathBuf],
    tree: &mut TreeState,
    style: TreeStyle<'_>,
    editors: &[EditorRef<'_>],
    new: &mut Option<NewEntry>,
) -> TreeOutcome {
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let out = show_roots_rows(ui, roots, tree, style, editors, new);
    ui.spacing_mut().item_spacing.y = gap;
    out
}

fn root_title(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| root.display().to_string())
}

fn show_roots_rows(
    ui: &mut Ui,
    roots: &[PathBuf],
    tree: &mut TreeState,
    style: TreeStyle<'_>,
    editors: &[EditorRef<'_>],
    new: &mut Option<NewEntry>,
) -> TreeOutcome {
    let theme = style.theme;
    let active = style.active;
    let mut out = TreeOutcome::default();

    // Open editors, like VS Code's "OPEN EDITORS" block. The header is always
    // there so the tree below never jumps when the first tab opens.
    if style.show_editors {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if sidebar::section_title(ui, "Open Editors", tree.open_editors_open, false, theme) {
                tree.open_editors_open = !tree.open_editors_open;
            }
            if tree.open_editors_open {
                for editor in editors {
                    let mut row = EditorRow {
                        name: editor.name,
                        dirty: editor.dirty,
                        selected: active == Some(editor.path),
                        theme,
                    };
                    if let Some(a) = row.show(ui, editor.path) {
                        out.action = Some(a);
                    }
                }
            }
        });
    }

    if roots.is_empty() {
        return out;
    }
    let single = roots.len() == 1;
    let pointer_released = ui.input(|i| i.pointer.any_released());
    let pointer_down = ui.input(|i| i.pointer.any_down());
    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
    if tree.dragging.is_some() && !pointer_down && !pointer_released {
        tree.dragging = None;
    }

    let dirty: HashSet<&Path> = editors.iter().filter(|e| e.dirty).map(|e| e.path).collect();
    let look = Look {
        theme,
        active,
        dirty: &dirty,
    };

    crate::ui::vscroll(ui, "explorer-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for root in roots {
                let header_top = ui.cursor().min.y;
                let open = if single {
                    tree.root_open
                } else {
                    *tree.roots_open.get(root).unwrap_or(&true)
                };
                let clicked_section =
                    sidebar::section_title(ui, &root_title(root), open, true, theme);
                let header_bottom = ui.cursor().min.y;
                let header_rect = egui::Rect::from_min_max(
                    pos2(ui.max_rect().left(), header_top),
                    pos2(ui.max_rect().right(), header_bottom.max(header_top + ROW_H)),
                );
                if let (Some(from), Some(pos)) = (tree.dragging.clone(), pointer_pos) {
                    if header_rect.contains(pos) && from != *root {
                        ui.painter().rect_filled(
                            header_rect,
                            CornerRadius::ZERO,
                            theme.accent_soft,
                        );
                        ui.painter().rect_stroke(
                            header_rect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0, theme.accent),
                            egui::StrokeKind::Inside,
                        );
                        if pointer_released {
                            tree.dragging = None;
                            out.action = Some(FsAction::Move {
                                from,
                                to_dir: root.clone(),
                            });
                        }
                    }
                }
                if out.action.is_some() {
                    return;
                }
                let header_resp = ui.interact(
                    header_rect,
                    ui.scope_id().with(("root-header", root)),
                    Sense::click(),
                );
                if clicked_section || header_resp.clicked() {
                    if single {
                        tree.root_open = !tree.root_open;
                    } else {
                        tree.roots_open.insert(root.clone(), !open);
                    }
                }
                header_resp.context_menu(|ui| {
                    ui.set_min_width(196.0);
                    sidebar::style_menu(ui, theme);
                    if ui.button("New File").clicked() {
                        out.action = Some(FsAction::NewEntry {
                            parent: root.clone(),
                            is_dir: false,
                        });
                        ui.close();
                    }
                    if ui.button("New Folder").clicked() {
                        out.action = Some(FsAction::NewEntry {
                            parent: root.clone(),
                            is_dir: true,
                        });
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Add Folder…").clicked() {
                        out.action = Some(FsAction::AddFolder);
                        ui.close();
                    }
                    if !single && ui.button("Remove Root").clicked() {
                        out.action = Some(FsAction::RemoveRoot(root.clone()));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Collapse Folders in Explorer").clicked() {
                        out.action = Some(FsAction::CollapseAll);
                        ui.close();
                    }
                    if ui.button("Refresh").clicked() {
                        out.action = Some(FsAction::Refresh);
                        ui.close();
                    }
                });
                if out.action.is_some() {
                    return;
                }
                let open_now = if single {
                    tree.root_open
                } else {
                    *tree.roots_open.get(root).unwrap_or(&true)
                };
                if !open_now {
                    continue;
                }
                if let Some(entry) = new.as_mut() {
                    if entry.parent == *root {
                        if let Some(a) = create_row(ui, entry, 0, theme) {
                            out.create = Some(a);
                        }
                    }
                }
                let entries = tree.children_of(root).clone();
                for entry in entries {
                    if let Some(a) = show_entry(ui, &entry, 0, tree, look) {
                        out.action = Some(a);
                    }
                    if out.action.is_some() {
                        return;
                    }
                    if entry.is_dir && tree.open.contains(&entry.path) {
                        walk(ui, &entry.path, 1, tree, look, new, &mut out);
                    }
                    if out.action.is_some() {
                        return;
                    }
                }
            }
            if out.action.is_none() && out.create.is_none() {
                let (rect, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::ZERO, theme.wash(10));
                }
                icons::paint(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        pos2(rect.left() + sidebar::PAD + 10.0, rect.center().y),
                        vec2(12.0, 12.0),
                    ),
                    Icon::FolderPlus,
                    theme.text_faint,
                    1.1,
                );
                ui.painter().text(
                    pos2(rect.left() + sidebar::PAD + 24.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Add Folder",
                    theme::ui_font(12.0),
                    theme.text_dim,
                );
                if resp.clicked() {
                    out.action = Some(FsAction::AddFolder);
                }
            }
            // Context menu for the empty area below the tree.
            let rest = ui.available_rect_before_wrap();
            let first_root = &roots[0];
            if rest.height() > 8.0 {
                if let (Some(from), Some(pos)) = (tree.dragging.clone(), pointer_pos) {
                    if rest.contains(pos) && from != *first_root {
                        crate::icons::paint(
                            ui.painter(),
                            egui::Rect::from_center_size(rest.center(), vec2(16.0, 16.0)),
                            Icon::File,
                            theme.accent,
                            1.1,
                        );
                        if pointer_released {
                            tree.dragging = None;
                            out.action = Some(FsAction::Move {
                                from,
                                to_dir: first_root.clone(),
                            });
                        }
                    }
                }
                let resp = ui.interact(rest, ui.scope_id().with("explorer-bg"), Sense::click());
                resp.context_menu(|ui| {
                    sidebar::style_menu(ui, theme);
                    if ui.button("New File").clicked() {
                        out.action = Some(FsAction::NewEntry {
                            parent: first_root.clone(),
                            is_dir: false,
                        });
                        ui.close();
                    }
                    if ui.button("New Folder").clicked() {
                        out.action = Some(FsAction::NewEntry {
                            parent: first_root.clone(),
                            is_dir: true,
                        });
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Add Folder…").clicked() {
                        out.action = Some(FsAction::AddFolder);
                        ui.close();
                    }
                    if ui.button("Collapse Folders in Explorer").clicked() {
                        out.action = Some(FsAction::CollapseAll);
                        ui.close();
                    }
                    if ui.button("Refresh").clicked() {
                        out.action = Some(FsAction::Refresh);
                        ui.close();
                    }
                });
            }
        });
    out
}

fn walk(
    ui: &mut Ui,
    dir: &Path,
    depth: usize,
    tree: &mut TreeState,
    look: Look<'_>,
    new: &mut Option<NewEntry>,
    out: &mut TreeOutcome,
) {
    let theme = look.theme;
    if depth > 24 || out.action.is_some() {
        return;
    }
    let entries = tree.children_of(dir).clone();
    let naming_here = new.as_ref().is_some_and(|e| e.parent == dir);
    if entries.is_empty() && !naming_here {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        ui.painter().text(
            pos2(
                rect.left() + sidebar::PAD + depth as f32 * INDENT + 18.0,
                rect.center().y,
            ),
            egui::Align2::LEFT_CENTER,
            "Empty",
            theme::ui_font(11.5),
            theme.text_disabled,
        );
        return;
    }
    if naming_here {
        if let Some(entry) = new.as_mut() {
            if let Some(a) = create_row(ui, entry, depth, theme) {
                out.create = Some(a);
            }
        }
    }
    for entry in entries {
        if out.action.is_some() {
            return;
        }
        let is_open = entry.is_dir && tree.open.contains(&entry.path);
        if let Some(a) = show_entry(ui, &entry, depth, tree, look) {
            out.action = Some(a);
            return;
        }
        if is_open {
            walk(ui, &entry.path, depth + 1, tree, look, new, out);
        }
    }
}

/// The inline naming row VS Code shows inside the target folder.
fn create_row(
    ui: &mut Ui,
    entry: &mut NewEntry,
    depth: usize,
    theme: &Theme,
) -> Option<CreateAction> {
    let mut action = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    draw_guides(ui, rect, depth, theme);
    let left = rect.left() + sidebar::PAD + depth as f32 * INDENT;
    let icon = if entry.is_dir {
        file_icons::for_folder(false, theme)
    } else {
        file_icons::for_name(&entry.name)
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(left + 18.0, rect.center().y), vec2(14.0, 14.0)),
        icon.icon,
        icon.color,
        1.1,
    );

    // Our own box at the shared field height, with the input centred inside it
    // so the text never rides high over a gap.
    let field_rect = egui::Rect::from_min_max(
        pos2(left + 28.0, rect.center().y - crate::ui::FIELD_H / 2.0),
        pos2(
            rect.right() - 8.0,
            rect.center().y + crate::ui::FIELD_H / 2.0,
        ),
    );
    ui.painter().rect(
        field_rect,
        CornerRadius::same(3),
        theme.surface,
        Stroke::new(1.0, theme.border),
        egui::StrokeKind::Inside,
    );
    let typing_from = entry.name.clone();
    let edit = crate::ui::input(
        ui,
        field_rect.shrink2(vec2(6.0, 0.0)),
        &mut entry.name,
        crate::ui::Field::new("explorer-new-entry", 12.0, theme).hint(if entry.is_dir {
            "Folder name"
        } else {
            "File name"
        }),
    );
    if entry.focus {
        edit.request_focus();
        ui.scroll_to_rect(rect.expand2(vec2(0.0, 6.0)), Some(egui::Align::Center));
        entry.focus = false;
    } else if entry.name != typing_from {
        entry.error = None;
    }
    let focused = edit.has_focus() || edit.lost_focus();
    if focused {
        ui.painter().rect_stroke(
            field_rect,
            CornerRadius::same(3),
            Stroke::new(1.0, theme.accent),
            egui::StrokeKind::Inside,
        );
    }

    if edit.has_focus() {
        entry.had_focus = true;
    }
    let (escaped, entered) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::Enter),
        )
    });
    if escaped {
        action = Some(CreateAction::Cancel);
    } else if entered && focused && !entry.name.trim().is_empty() {
        action = Some(CreateAction::Submit);
    } else if entry.had_focus && !edit.has_focus() && !entered {
        // Clicking anywhere else folds the naming row away, as in VS Code.
        action = Some(CreateAction::Cancel);
    }

    if let Some(err) = entry.error.clone() {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover());
        ui.painter().text(
            pos2(left + 28.0, row.center().y),
            egui::Align2::LEFT_CENTER,
            design::ellipsize(&err, (row.width() - 40.0).max(40.0), 5.6),
            theme::ui_font(10.5),
            theme.red,
        );
    }
    action
}

fn show_entry(
    ui: &mut Ui,
    entry: &Entry,
    depth: usize,
    tree: &mut TreeState,
    look: Look<'_>,
) -> Option<FsAction> {
    let theme = look.theme;
    let active = look.active;
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click_and_drag());
    let is_active = active.map(|p| p == entry.path).unwrap_or(false);
    let is_open = entry.is_dir && tree.open.contains(&entry.path);
    let pointer_released = ui.input(|i| i.pointer.any_released());
    let pointer_pos = ui.input(|i| i.pointer.interact_pos());
    let drop_hover = tree.dragging.is_some()
        && entry.is_dir
        && pointer_pos.is_some_and(|p| rect.contains(p))
        && tree.dragging.as_deref() != Some(entry.path.as_path());
    sidebar::row_background(ui, rect, is_active, resp.hovered(), theme);
    if drop_hover {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.accent_soft);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme.accent),
            egui::StrokeKind::Inside,
        );
    }
    draw_guides(ui, rect, depth, theme);

    let left = rect.left() + sidebar::PAD + depth as f32 * INDENT;
    if entry.is_dir {
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(pos2(left + 6.0, rect.center().y), vec2(12.0, 12.0)),
            if is_open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            if resp.hovered() {
                theme.text_dim
            } else {
                theme.text_faint
            },
            1.0,
        );
    }
    let icon_x = left + 18.0;
    let icon = if entry.is_dir {
        file_icons::for_folder(is_open, theme)
    } else {
        file_icons::for_path(&entry.path)
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(icon_x, rect.center().y), vec2(14.0, 14.0)),
        icon.icon,
        icon.color,
        1.1,
    );
    let text_x = icon_x + 12.0;
    let dirty = !entry.is_dir && look.dirty.contains(entry.path.as_path());
    let dot_x = rect.right() - sidebar::PAD - 4.0;
    let available = (rect.right() - text_x - 8.0 - if dirty { 12.0 } else { 0.0 }).max(24.0);
    ui.painter().text(
        pos2(text_x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        design::ellipsize(&entry.name, available, 6.2),
        theme::ui_font(12.5),
        if is_active {
            theme.text
        } else {
            theme.text_dim
        },
    );
    if dirty {
        ui.painter()
            .circle_filled(pos2(dot_x, rect.center().y), 3.0, theme.accent);
    }

    let resp = resp.on_hover_text(&entry.name);
    let mut out = None;
    if resp.drag_started() {
        tree.dragging = Some(entry.path.clone());
    }
    if drop_hover && pointer_released {
        if let Some(from) = tree.dragging.take() {
            out = Some(FsAction::Move {
                from,
                to_dir: entry.path.clone(),
            });
            return out;
        }
    }
    if resp.clicked() {
        tree.selected = Some(entry.path.clone());
        if entry.is_dir {
            if is_open {
                tree.open.remove(&entry.path);
            } else {
                tree.open.insert(entry.path.clone());
            }
        } else {
            // A second click in the same spot promotes the file that was first
            // clicked, even if the tree has since shifted under the pointer.
            let at = ui
                .input(|i| i.pointer.interact_pos())
                .unwrap_or_else(|| rect.center());
            let paired = tree
                .last_click
                .as_ref()
                .filter(|(pos, _, when)| {
                    when.elapsed() < std::time::Duration::from_millis(450) && pos.distance(at) < 6.0
                })
                .map(|(_, path, _)| path.clone());
            tree.last_click = Some((at, entry.path.clone(), std::time::Instant::now()));
            out = Some(match paired {
                Some(path) => {
                    tree.last_click = None;
                    FsAction::OpenFilePermanent(path)
                }
                None => FsAction::OpenFile(entry.path.clone()),
            });
        }
    }

    let parent = if entry.is_dir {
        entry.path.clone()
    } else {
        entry
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| entry.path.clone())
    };
    resp.context_menu(|ui| {
        ui.set_min_width(196.0);
        sidebar::style_menu(ui, theme);
        if ui.button("New File…").clicked() {
            out = Some(FsAction::NewEntry {
                parent: parent.clone(),
                is_dir: false,
            });
            ui.close();
        }
        if ui.button("New Folder…").clicked() {
            out = Some(FsAction::NewEntry {
                parent,
                is_dir: true,
            });
            ui.close();
        }
        ui.separator();
        if ui.button("Rename…").clicked() {
            out = Some(FsAction::Rename(entry.path.clone()));
            ui.close();
        }
        if ui.button("Duplicate").clicked() {
            out = Some(FsAction::Duplicate(entry.path.clone()));
            ui.close();
        }
        if !entry.is_dir && ui.button("Compare with…").clicked() {
            out = Some(FsAction::CompareWith(entry.path.clone()));
            ui.close();
        }
        if !entry.is_dir && ui.button("File History…").clicked() {
            out = Some(FsAction::FileHistory(entry.path.clone()));
            ui.close();
        }
        if ui.button("Move to Trash").clicked() {
            out = Some(FsAction::Delete(entry.path.clone()));
            ui.close();
        }
        ui.separator();
        if ui.button("Copy Path").clicked() {
            out = Some(FsAction::CopyPath(entry.path.clone()));
            ui.close();
        }
        if ui.button("Reveal in File Explorer").clicked() {
            out = Some(FsAction::Reveal(entry.path.clone()));
            ui.close();
        }
        ui.separator();
        if ui.button("Collapse Folders in Explorer").clicked() {
            out = Some(FsAction::CollapseAll);
            ui.close();
        }
        if ui.button("Refresh").clicked() {
            out = Some(FsAction::Refresh);
            ui.close();
        }
        if ui.button("Open Trash…").clicked() {
            out = Some(FsAction::OpenTrash);
            ui.close();
        }
    });
    out
}

/// Faint verticals marking each level of nesting, as the editor does.
fn draw_guides(ui: &Ui, rect: egui::Rect, depth: usize, theme: &Theme) {
    let stroke = Stroke::new(1.0, theme.border_soft.gamma_multiply(0.7));
    for level in 0..depth {
        let x = rect.left() + sidebar::PAD + level as f32 * INDENT + 6.0;
        ui.painter()
            .line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], stroke);
    }
}

/// A row in the open-editors list.
struct EditorRow<'a> {
    name: &'a str,
    dirty: bool,
    selected: bool,
    theme: &'a Theme,
}

impl EditorRow<'_> {
    fn show(&mut self, ui: &mut Ui, path: &Path) -> Option<FsAction> {
        let theme = self.theme;
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        sidebar::row_background(ui, rect, self.selected, resp.hovered(), theme);
        let x = rect.left() + sidebar::PAD + 18.0;
        let icon = file_icons::for_path(path);
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(pos2(x, rect.center().y), vec2(14.0, 14.0)),
            icon.icon,
            icon.color,
            1.1,
        );
        let text_x = x + 12.0;
        let close_w = if resp.hovered() || self.dirty {
            20.0
        } else {
            0.0
        };
        let available = (rect.right() - text_x - 8.0 - close_w).max(24.0);
        ui.painter().text(
            pos2(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            design::ellipsize(self.name, available, 6.2),
            theme::ui_font(12.5),
            if self.selected {
                theme.text
            } else {
                theme.text_dim
            },
        );
        let close_zone =
            egui::Rect::from_min_max(pos2(rect.right() - 24.0, rect.top()), rect.right_bottom());
        let mut out = None;
        if resp.hovered() || self.dirty {
            let hovering = ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| close_zone.contains(p));
            if self.dirty {
                ui.painter()
                    .circle_filled(close_zone.center(), 3.0, theme.text_dim);
                if hovering {
                    ui.painter().rect_filled(
                        close_zone.shrink2(vec2(4.0, 3.0)),
                        CornerRadius::same(4),
                        theme.wash(14),
                    );
                    icons::paint(
                        ui.painter(),
                        close_zone.shrink(7.0),
                        Icon::Close,
                        theme.text,
                        1.0,
                    );
                }
            } else {
                if hovering {
                    ui.painter().rect_filled(
                        close_zone.shrink2(vec2(4.0, 3.0)),
                        CornerRadius::same(4),
                        theme.wash(14),
                    );
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                icons::paint(
                    ui.painter(),
                    close_zone.shrink(7.0),
                    Icon::Close,
                    if hovering {
                        theme.text
                    } else {
                        theme.text_faint
                    },
                    1.0,
                );
            }
        }
        let on_close = resp
            .interact_pointer_pos()
            .is_some_and(|p| p.x > rect.right() - 24.0);
        if resp.clicked() && on_close {
            return Some(FsAction::CloseEditor(path.to_path_buf()));
        }
        if resp.clicked() {
            out = Some(FsAction::OpenFile(path.to_path_buf()));
        }
        resp.context_menu(|ui| {
            sidebar::style_menu(ui, theme);
            if ui.button("Close").clicked() {
                out = Some(FsAction::CloseEditor(path.to_path_buf()));
                ui.close();
            }
            if ui.button("Close Others").clicked() {
                out = Some(FsAction::CloseOthers(path.to_path_buf()));
                ui.close();
            }
            ui.separator();
            if ui.button("Copy Path").clicked() {
                out = Some(FsAction::CopyPath(path.to_path_buf()));
                ui.close();
            }
            if ui.button("Reveal in File Explorer").clicked() {
                out = Some(FsAction::Reveal(path.to_path_buf()));
                ui.close();
            }
        });
        out
    }
}

/// Color for a file path. Kept as a thin delegate so any caller that only
/// needs the color shares the file-type icon table.
pub fn file_color(path: &Path, _theme: &Theme) -> Color32 {
    file_icons::for_path(path).color
}

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub case: bool,
    pub whole_word: bool,
    pub regex: bool,
    pub regex_error: Option<String>,
    pub results: Vec<SearchHit>,
    pub running: bool,
    pub focus: bool,
    pub searched: bool,
    /// Files whose hit list is collapsed in the results.
    pub collapsed: HashSet<String>,
    /// Whether the replacement input is revealed under the search field.
    pub replace_open: bool,
    pub replacement: String,
    /// A pending replace description shown for confirmation before writing.
    pub preview: Option<ReplacePreview>,
}

pub struct SearchOutcome {
    pub run: bool,
    pub open: Option<OpenHit>,
    /// "Replace All" was pressed: the caller should compute a preview.
    pub preview: bool,
    /// "Confirm Replace" was pressed on a shown preview.
    pub apply: bool,
}

/// A result the person clicked: file, 1-based line and column, and match width.
pub struct OpenHit {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub len: usize,
}

pub fn show_search(
    ui: &mut Ui,
    state: &mut SearchState,
    root: Option<&Path>,
    theme: &Theme,
) -> SearchOutcome {
    let roots: Vec<PathBuf> = root.map(|r| vec![r.to_path_buf()]).unwrap_or_default();
    show_search_roots(ui, state, &roots, theme)
}

/// Workspace search view for one or more root folders.
pub fn show_search_roots(
    ui: &mut Ui,
    state: &mut SearchState,
    roots: &[PathBuf],
    theme: &Theme,
) -> SearchOutcome {
    let mut out = SearchOutcome {
        run: false,
        open: None,
        preview: false,
        apply: false,
    };

    let edit = search_field(ui, state, !roots.is_empty(), theme);
    if edit.run {
        out.run = true;
    }

    if let Some(err) = &state.regex_error {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(sidebar::PAD);
            ui.label(RichText::new(err).size(10.5).color(theme.red));
        });
    }

    let replace = replace_controls(ui, state, theme);
    if replace.preview {
        out.preview = true;
    }
    if replace.apply {
        out.apply = true;
    }

    if state.running {
        ui.horizontal(|ui| {
            ui.add_space(sidebar::PAD);
            ui.add(egui::Spinner::new().size(12.0));
            ui.label(
                RichText::new("Searching…")
                    .size(11.5)
                    .color(theme.text_faint),
            );
        });
        return out;
    }
    if !state.searched {
        sidebar::empty_near(
            ui,
            if !roots.is_empty() {
                "Search across the workspace"
            } else {
                "Open a folder to search"
            },
            theme,
        );
        return out;
    }
    if state.results.is_empty() {
        sidebar::empty_near(ui, &format!("No results for “{}”", state.query), theme);
        return out;
    }

    let file_count = state
        .results
        .iter()
        .map(|h| h.rel.as_str())
        .collect::<HashSet<_>>()
        .len();
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        ui.label(
            RichText::new(format!(
                "{} {} in {file_count} {}",
                state.results.len(),
                if state.results.len() == 1 {
                    "result"
                } else {
                    "results"
                },
                if file_count == 1 { "file" } else { "files" }
            ))
            .size(10.5)
            .color(theme.text_faint),
        );
    });
    ui.add_space(2.0);

    crate::ui::vscroll(ui, "search-results")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut i = 0usize;
            while i < state.results.len() {
                let start = i;
                while i < state.results.len() && state.results[i].rel == state.results[start].rel {
                    i += 1;
                }
                let group = &state.results[start..i];
                let rel = group[0].rel.clone();
                let collapsed = state.collapsed.contains(&rel);
                if file_group(ui, &rel, group, collapsed, theme) {
                    if collapsed {
                        state.collapsed.remove(&rel);
                    } else {
                        state.collapsed.insert(rel.clone());
                    }
                }
                if !collapsed {
                    for hit in group {
                        if hit_row(ui, hit, theme) {
                            out.open = Some(OpenHit {
                                path: hit.path.clone(),
                                line: hit.line,
                                col: hit.col + 1,
                                len: hit.len.max(1),
                            });
                        }
                    }
                }
            }
        });
    out
}

struct FieldOutcome {
    run: bool,
}

/// Search input with its match toggles inside the field, the way VS Code
/// stacks them on the right edge.
fn search_field(
    ui: &mut Ui,
    state: &mut SearchState,
    has_root: bool,
    theme: &Theme,
) -> FieldOutcome {
    let mut out = FieldOutcome { run: false };
    const TOGGLE_W: f32 = 20.0;

    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, crate::ui::FIELD_H), Sense::hover());
        ui.painter().rect(
            rect,
            CornerRadius::same(space::RADIUS_S),
            theme.surface,
            Stroke::new(1.0, theme.border),
            egui::StrokeKind::Inside,
        );
        icons::paint(
            ui.painter(),
            egui::Rect::from_center_size(
                pos2(rect.left() + 10.0, rect.center().y),
                vec2(12.0, 12.0),
            ),
            Icon::Search,
            theme.text_faint,
            1.0,
        );

        let toggles_w = TOGGLE_W * 3.0 + 4.0;
        let text_rect = egui::Rect::from_min_max(
            pos2(rect.left() + 20.0, rect.top()),
            pos2(rect.right() - toggles_w, rect.bottom()),
        );
        let edit = crate::ui::input(
            ui,
            text_rect,
            &mut state.query,
            crate::ui::Field::new("workspace-search", 12.0, theme).hint(if has_root {
                "Search"
            } else {
                "Open a folder"
            }),
        );
        if state.focus {
            edit.request_focus();
            state.focus = false;
        }
        if edit.changed() {
            state.preview = None;
        }
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if entered && (edit.has_focus() || edit.lost_focus()) {
            out.run = true;
            edit.request_focus();
        }

        // Aa / ab / .* live inside the field's right edge.
        let mut x = rect.right() - toggles_w + 2.0;
        for (label, tip, active) in [
            ("Aa", "Match case", state.case),
            ("ab", "Match whole word", state.whole_word),
            (".*", "Use regular expression", state.regex),
        ] {
            let cell = egui::Rect::from_min_max(
                pos2(x, rect.top() + 3.0),
                pos2(x + TOGGLE_W - 1.0, rect.bottom() - 3.0),
            );
            let resp = ui.interact(
                cell,
                ui.scope_id().with(("search-toggle", label)),
                Sense::click(),
            );
            let hovered = resp.hovered();
            if active || hovered {
                ui.painter().rect_filled(
                    cell,
                    CornerRadius::same(3),
                    if active {
                        theme::tint_alpha(theme.accent, 0.18, theme.surface)
                    } else {
                        theme.wash(10)
                    },
                );
            }
            ui.painter().text(
                cell.center(),
                egui::Align2::CENTER_CENTER,
                label,
                theme::mono_font(10.0),
                if active {
                    theme.accent_text
                } else {
                    theme.text_faint
                },
            );
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                resp.clone().on_hover_text(tip);
            }
            if resp.clicked() {
                match label {
                    "Aa" => state.case = !state.case,
                    "ab" => state.whole_word = !state.whole_word,
                    _ => {
                        state.regex = !state.regex;
                        state.regex_error = None;
                    }
                }
                state.preview = None;
                out.run = true;
            }
            x += TOGGLE_W;
        }
    });
    ui.add_space(6.0);
    out
}

struct ReplaceOutcome {
    preview: bool,
    apply: bool,
}

enum PreviewAction {
    None,
    Confirm,
    Cancel,
}

/// Replace toggle, optional replacement input, and the confirmation preview
/// panel. The panel never writes anything itself: it only asks the caller to
/// preview or apply, so the engine's counts can be shown before committing.
fn replace_controls(ui: &mut Ui, state: &mut SearchState, theme: &Theme) -> ReplaceOutcome {
    let mut out = ReplaceOutcome {
        preview: false,
        apply: false,
    };
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let label = if state.replace_open {
            "Hide replace"
        } else {
            "Replace"
        };
        if crate::ui::ghost_button(ui, label, theme).clicked() {
            state.replace_open = !state.replace_open;
            if !state.replace_open {
                state.preview = None;
            }
        }
    });
    if !state.replace_open {
        return out;
    }
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        let resp = crate::ui::field(
            ui,
            width,
            &mut state.replacement,
            crate::ui::Field::new("workspace-replace", 12.0, theme).hint("Replace with"),
            theme,
        );
        if resp.changed() {
            state.preview = None;
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out.preview = true;
        }
    });
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        if crate::ui::secondary_button(ui, "Replace All", theme).clicked() {
            out.preview = true;
        }
    });
    if let Some(preview) = state.preview.as_ref() {
        ui.add_space(space::S);
        match preview_panel(ui, preview, theme) {
            PreviewAction::Confirm => out.apply = true,
            PreviewAction::Cancel => state.preview = None,
            PreviewAction::None => {}
        }
    }
    out
}

fn preview_clip(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn preview_panel(ui: &mut Ui, preview: &ReplacePreview, theme: &Theme) -> PreviewAction {
    let mut action = PreviewAction::None;
    ui.horizontal(|ui| {
        ui.add_space(sidebar::PAD);
        let width = (ui.available_width() - sidebar::PAD).max(80.0);
        ui.allocate_ui_with_layout(
            vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::Frame::new()
                    .fill(theme.panel_soft)
                    .stroke(Stroke::new(1.0, theme.border))
                    .corner_radius(CornerRadius::same(space::RADIUS_S))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let files = preview.files.len();
                        let summary = format!(
                            "{} {} in {} {}",
                            preview.replacements,
                            if preview.replacements == 1 {
                                "replacement"
                            } else {
                                "replacements"
                            },
                            files,
                            if files == 1 { "file" } else { "files" }
                        );
                        ui.label(RichText::new(summary).size(11.5).color(if files == 0 {
                            theme.text_faint
                        } else {
                            theme.text
                        }));
                        for err in &preview.errors {
                            ui.label(
                                RichText::new(preview_clip(err, 60))
                                    .size(10.5)
                                    .color(theme.red),
                            );
                        }
                        if files == 0 && preview.errors.is_empty() {
                            ui.label(
                                RichText::new("Nothing to replace")
                                    .size(11.0)
                                    .color(theme.text_faint),
                            );
                        }
                        const MAX_FILES: usize = 5;
                        for file in preview.files.iter().take(MAX_FILES) {
                            ui.label(
                                RichText::new(format!(
                                    "{}  ·  {}",
                                    preview_clip(&file.rel, 28),
                                    file.replacements
                                ))
                                .size(11.0)
                                .color(theme.text_dim),
                            );
                            for sample in file.samples.iter().take(2) {
                                ui.label(
                                    RichText::new(format!(
                                        "- {}",
                                        preview_clip(&sample.before, 36)
                                    ))
                                    .size(10.5)
                                    .color(theme.red),
                                );
                                ui.label(
                                    RichText::new(format!("+ {}", preview_clip(&sample.after, 36)))
                                        .size(10.5)
                                        .color(theme.green),
                                );
                            }
                        }
                        if files > MAX_FILES {
                            ui.label(
                                RichText::new(format!("+{} more files", files - MAX_FILES))
                                    .size(10.5)
                                    .color(theme.text_faint),
                            );
                        }
                        if files > 0 {
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                if crate::ui::primary_button(ui, "Confirm Replace", None, theme)
                                    .clicked()
                                {
                                    action = PreviewAction::Confirm;
                                }
                                if crate::ui::ghost_button(ui, "Cancel", theme).clicked() {
                                    action = PreviewAction::Cancel;
                                }
                            });
                        }
                    });
            },
        );
    });
    action
}

fn file_group(ui: &mut Ui, rel: &str, hits: &[SearchHit], collapsed: bool, theme: &Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    let x = rect.left() + sidebar::PAD;
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(x + 5.0, rect.center().y), vec2(11.0, 11.0)),
        if collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        },
        theme.text_faint,
        1.0,
    );
    let path = Path::new(rel);
    let icon = file_icons::for_path(path);
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(pos2(x + 20.0, rect.center().y), vec2(13.0, 13.0)),
        icon.icon,
        icon.color,
        1.1,
    );
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| rel.to_string());
    let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let text_x = x + 32.0;
    let name_w = 6.4 * name.chars().count() as f32;
    ui.painter().text(
        pos2(text_x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &name,
        theme::ui_font(12.0),
        theme.text,
    );
    if !dir.is_empty() {
        let dir_x = text_x + name_w + 6.0;
        let avail = (rect.right() - dir_x - 26.0).max(0.0);
        if avail > 12.0 {
            ui.painter().text(
                pos2(dir_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                design::ellipsize(dir, avail, 6.0),
                theme::ui_font(11.0),
                theme.text_disabled,
            );
        }
    }
    // Count badge, VS Code style.
    let badge =
        egui::Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(20.0, 14.0));
    ui.painter().rect_filled(
        badge,
        CornerRadius::same(7),
        theme::tint_alpha(theme.accent, 0.14, theme.surface),
    );
    ui.painter().text(
        badge.center(),
        egui::Align2::CENTER_CENTER,
        hits.len().to_string(),
        theme::ui_font(10.0),
        theme.text_dim,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn hit_row(ui: &mut Ui, hit: &SearchHit, theme: &Theme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.wash(6));
    }
    ui.painter().text(
        pos2(rect.left() + sidebar::PAD + 12.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        hit.line.to_string(),
        theme::mono_font(10.0),
        theme.text_disabled,
    );

    let text_x = rect.left() + sidebar::PAD + 20.0;
    let avail = (rect.right() - text_x - 8.0).max(24.0);
    let font = theme::ui_font(11.5);
    let painter = ui.painter().clone();
    let width_of = |text: &str| {
        painter
            .layout_no_wrap(text.to_string(), font.clone(), theme.text_dim)
            .size()
            .x
    };
    let snippet: Vec<char> = hit.text.trim_end().chars().collect();
    if !snippet.is_empty() {
        let col = hit.col.min(snippet.len() - 1);
        let match_len = hit.len.max(1).min(snippet.len() - col);
        // Walk back from the match until the visible window fills the row.
        let mut from = col;
        while from > 0 {
            let candidate: String = snippet[from - 1..]
                .iter()
                .take(col - from + 1 + match_len + 40)
                .collect();
            if width_of(&candidate) > avail - CHAR_W * 2.0 {
                break;
            }
            from -= 1;
        }
        let taken: Vec<char> = snippet.iter().skip(from).copied().collect();
        let mut display: Vec<char> = Vec::with_capacity(taken.len() + 2);
        if from > 0 {
            display.push('…');
        }
        display.extend(taken.iter());
        let mut trimmed = false;
        while display.len() > 4 && width_of(&display.iter().collect::<String>()) > avail {
            display.pop();
            trimmed = true;
        }
        if (trimmed || from + taken.len() < snippet.len())
            && display.last().is_some_and(|c| *c != '…')
        {
            display.pop();
            display.push('…');
        }
        let full: String = display.iter().collect();
        ui.painter().text(
            pos2(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &full,
            font.clone(),
            theme.text_dim,
        );

        let mstart = (col - from) + usize::from(from > 0);
        let mend = (mstart + match_len).min(display.len());
        if mstart < mend && mstart < display.len() {
            let prefix: String = display[..mstart].iter().collect();
            let matched: String = display[mstart..mend].iter().collect();
            let paint = ui.painter();
            let prefix_w = paint
                .layout_no_wrap(prefix, font.clone(), theme.text_dim)
                .size()
                .x;
            let match_w = paint
                .layout_no_wrap(matched.clone(), font.clone(), theme.text)
                .size()
                .x;
            let x = text_x + prefix_w;
            paint.rect_filled(
                egui::Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(match_w, ROW_H - 8.0)),
                CornerRadius::same(2),
                theme::tint_alpha(theme.accent, 0.24, theme.surface),
            );
            paint.text(
                pos2(x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                matched,
                font,
                theme.text,
            );
        }
    }

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::{show_search, show_tree, EditorRef, SearchHit, SearchState, TreeState, TreeStyle};
    use std::path::Path;

    fn headless() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, 12.5, 1.0);
        ctx
    }

    fn fixture(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oxicode-explorer-dirty-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "hello").unwrap();
        dir
    }

    fn accent_dots(out: &egui::FullOutput, dir: &Path) -> usize {
        let accent = crate::theme::active().accent;
        let row_center = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Circle(c) if c.fill == accent && (c.radius - 3.0).abs() < 0.01 => {
                    Some(c.center)
                }
                _ => None,
            })
            .inspect(|center| {
                assert!(
                    center.x > 60.0,
                    "dot should sit at the right of the tree row, not in the icon gutter: {center:?} in {dir:?}"
                );
            })
            .count();
        row_center
    }

    fn render(dirty: bool, tag: &str) -> (egui::FullOutput, std::path::PathBuf) {
        let dir = fixture(tag);
        let path = dir.join("notes.txt");
        let mut tree = TreeState::default();
        tree.open_editors_open = false;
        let ctx = headless();
        let size = egui::vec2(260.0, 160.0);
        let mut out = None;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let editors = [EditorRef {
                path: &path,
                name: "notes.txt",
                dirty,
            }];
            let mut produced = ctx.run_ui(input, |ui| {
                let _ = show_tree(
                    ui,
                    &dir,
                    &mut tree,
                    TreeStyle {
                        theme: &crate::theme::DARK,
                        active: None,
                        show_editors: false,
                    },
                    &editors,
                    &mut None,
                );
            });
            produced.textures_delta.clear();
            out = Some(produced);
        }
        (out.unwrap(), dir)
    }

    #[test]
    fn explorer_marks_dirty_open_file_with_a_dot() {
        let (out, dir) = render(true, "dirty");
        assert!(
            accent_dots(&out, &dir) >= 1,
            "tree row for a dirty buffer shows an unsaved dot"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn explorer_has_no_dot_for_clean_file() {
        let (out, dir) = render(false, "clean");
        assert_eq!(accent_dots(&out, &dir), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn label_centers(out: &egui::FullOutput) -> Vec<(String, f32)> {
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.pos.y + t.galley.size().y * 0.5,
                )),
                _ => None,
            })
            .collect()
    }

    fn center_of(labels: &[(String, f32)], text: &str, nth: usize) -> f32 {
        labels
            .iter()
            .filter(|(t, _)| t == text)
            .nth(nth)
            .unwrap_or_else(|| panic!("label {text:?} #{nth} was not painted"))
            .1
    }

    fn assert_pitch(labels: &[(String, f32)], names: &[(&str, usize)], what: &str) {
        let ys: Vec<f32> = names
            .iter()
            .map(|&(name, nth)| center_of(labels, name, nth))
            .collect();
        for pair in ys.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(
                (gap - 22.0).abs() < 0.5,
                "{what}: rows should sit on a 22 px rhythm, got {gap:.2} px between {pair:?}"
            );
        }
    }

    #[test]
    fn file_and_folder_rows_share_a_uniform_22px_rhythm() {
        let dir = std::env::temp_dir().join("oxicode-explorer-rhythm");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for rel in [
            "assets/logo.png",
            "src/main.rs",
            "NeckflixLive.zip",
            "notes.txt",
            "readme.md",
        ] {
            std::fs::write(dir.join(rel), "x").unwrap();
        }
        let main = dir.join("src/main.rs");
        let zip = dir.join("NeckflixLive.zip");
        let notes = dir.join("notes.txt");
        let mut tree = TreeState::default();
        tree.open.insert(dir.join("src"));
        let ctx = headless();
        let size = egui::vec2(320.0, 620.0);
        let mut out = None;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let editors = [
                super::EditorRef {
                    path: &main,
                    name: "main.rs",
                    dirty: true,
                },
                super::EditorRef {
                    path: &zip,
                    name: "NeckflixLive.zip",
                    dirty: true,
                },
                super::EditorRef {
                    path: &notes,
                    name: "notes.txt",
                    dirty: false,
                },
            ];
            let mut produced = ctx.run_ui(input, |ui| {
                let _ = show_tree(
                    ui,
                    &dir,
                    &mut tree,
                    TreeStyle {
                        theme: &crate::theme::DARK,
                        active: Some(&main),
                        show_editors: true,
                    },
                    &editors,
                    &mut None,
                );
            });
            produced.textures_delta.clear();
            out = Some(produced);
        }
        let labels = label_centers(&out.unwrap());

        // Open Editors: title and its file rows run on one 22 px rhythm.
        assert_pitch(
            &labels,
            &[
                ("OPEN EDITORS", 0),
                ("main.rs", 0),
                ("NeckflixLive.zip", 0),
                ("notes.txt", 0),
            ],
            "Open Editors",
        );

        // Explorer tree: folder rows, nested file rows and top-level file rows
        // (including the archive) all share that same rhythm.
        let root_name = dir.file_name().unwrap().to_string_lossy().to_uppercase();
        assert_pitch(
            &labels,
            &[
                (&root_name, 0),
                ("assets", 0),
                ("src", 0),
                ("main.rs", 1),
                ("NeckflixLive.zip", 1),
                ("notes.txt", 1),
                ("readme.md", 0),
            ],
            "explorer tree",
        );
        // Every explorer row sits at the same height and same pitch as the
        // folder rows, measured from the painted centrelines.
        let folder_y = center_of(&labels, "assets", 0);
        let file_y = center_of(&labels, "NeckflixLive.zip", 1);
        assert!(
            (file_y - folder_y - 66.0).abs() < 0.5,
            "archive row should sit exactly three 22 px rows below the first folder row"
        );

        // The Open Editors file rows keep the same pitch as the tree rows.
        let editor_gap =
            center_of(&labels, "NeckflixLive.zip", 0) - center_of(&labels, "main.rs", 0);
        let tree_gap = center_of(&labels, "src", 0) - center_of(&labels, "assets", 0);
        assert!(
            (editor_gap - tree_gap).abs() < 0.5,
            "Open Editors pitch {editor_gap:.2} differs from tree pitch {tree_gap:.2}"
        );

        // Search results: file group headers and hit rows share the rhythm.
        let hit = |rel: &str, line: usize, text: &str| SearchHit {
            path: dir.join(rel),
            rel: rel.to_string(),
            line,
            col: 0,
            len: 5,
            text: text.to_string(),
        };
        let mut search = SearchState {
            query: "alpha".into(),
            searched: true,
            results: vec![
                hit("src/main.rs", 1, "alpha one"),
                hit("src/main.rs", 2, "alpha two"),
                hit("notes.txt", 3, "beta alpha three"),
            ],
            ..Default::default()
        };
        let mut out = None;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let mut produced = ctx.run_ui(input, |ui| {
                let _ = show_search(ui, &mut search, Some(&dir), &crate::theme::DARK);
            });
            produced.textures_delta.clear();
            out = Some(produced);
        }
        let labels = label_centers(&out.unwrap());
        assert_pitch(
            &labels,
            &[
                ("main.rs", 0),
                ("alpha one", 0),
                ("alpha two", 0),
                ("notes.txt", 0),
                ("beta alpha three", 0),
            ],
            "search results",
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
