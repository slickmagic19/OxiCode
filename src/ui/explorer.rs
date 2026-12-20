use crate::fs_ops::{self, Entry, SearchHit};
use crate::icons::{self, Icon};
use crate::theme::{space, Theme};
use crate::util::middle_ellipsis;
use egui::{Color32, CornerRadius, Response, RichText, Sense, Stroke, Ui, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct TreeState {
    pub open: HashSet<PathBuf>,
    children: HashMap<PathBuf, Vec<Entry>>,
    pub refresh_token: u64,
}

impl TreeState {
    pub fn invalidate(&mut self) {
        self.children.clear();
        self.refresh_token += 1;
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
    OpenFile(PathBuf),
    NewEntry { parent: PathBuf, is_dir: bool },
    Rename(PathBuf),
    Delete(PathBuf),
    Reveal(PathBuf),
    Refresh,
}

pub fn show_tree(
    ui: &mut Ui,
    root: &Path,
    tree: &mut TreeState,
    theme: &Theme,
    active: Option<&Path>,
) -> Option<FsAction> {
    let mut action = None;
    crate::ui::vscroll(ui, "explorer-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let entries = tree.children_of(root).clone();
            let has_both = entries.iter().any(|e| e.is_dir) && entries.iter().any(|e| !e.is_dir);
            let depth = 0usize;
            let mut prev_dir = true;
            for entry in entries {
                if !entry.is_dir && prev_dir && has_both {
                    ui.add_space(space::S);
                }
                prev_dir = entry.is_dir;
                if let Some(a) = show_entry(ui, &entry, depth, tree, theme, active) {
                    action = Some(a);
                }
                if action.is_some() {
                    break;
                }
                if entry.is_dir && tree.open.contains(&entry.path) {
                    walk(ui, &entry.path, depth + 1, tree, theme, active, &mut action);
                }
                if action.is_some() {
                    break;
                }
            }
            if action.is_none() {
                let rest = ui.available_rect_before_wrap();
                if rest.height() > 8.0 {
                    let resp = ui.interact(rest, ui.scope_id().with("explorer-bg"), Sense::click());
                    resp.context_menu(|ui| {
                        if ui.button("New File").clicked() {
                            action = Some(FsAction::NewEntry {
                                parent: root.to_path_buf(),
                                is_dir: false,
                            });
                            ui.close();
                        }
                        if ui.button("New Folder").clicked() {
                            action = Some(FsAction::NewEntry {
                                parent: root.to_path_buf(),
                                is_dir: true,
                            });
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Refresh").clicked() {
                            action = Some(FsAction::Refresh);
                            ui.close();
                        }
                    });
                }
            }
        });
    action
}

fn walk(
    ui: &mut Ui,
    dir: &Path,
    depth: usize,
    tree: &mut TreeState,
    theme: &Theme,
    active: Option<&Path>,
    action: &mut Option<FsAction>,
) {
    if depth > 24 || action.is_some() {
        return;
    }
    let entries = tree.children_of(dir).clone();
    for entry in entries {
        if action.is_some() {
            return;
        }
        let is_open = entry.is_dir && tree.open.contains(&entry.path);
        if let Some(a) = show_entry(ui, &entry, depth, tree, theme, active) {
            *action = Some(a);
            return;
        }
        if is_open {
            walk(ui, &entry.path, depth + 1, tree, theme, active, action);
        }
    }
}

fn show_entry(
    ui: &mut Ui,
    entry: &Entry,
    depth: usize,
    tree: &mut TreeState,
    theme: &Theme,
    active: Option<&Path>,
) -> Option<FsAction> {
    let height = 26.0;
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let is_active = active.map(|p| p == entry.path).unwrap_or(false);
    let is_open = entry.is_dir && tree.open.contains(&entry.path);

    if is_active {
        let row = rect.shrink2(Vec2::new(6.0, 1.0));
        ui.painter().rect_filled(
            row,
            CornerRadius::same(crate::theme::space::RADIUS_S),
            theme.surface_hi,
        );
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(row.left(), row.top() + 5.0),
                egui::pos2(row.left() + 2.0, row.bottom() - 5.0),
            ),
            CornerRadius::same(1),
            theme.accent,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(6.0, 1.0)),
            CornerRadius::same(crate::theme::space::RADIUS_S),
            Color32::from_white_alpha(6),
        );
    }

    let indent = 12.0 + depth as f32 * 15.0;
    let mut x = rect.left() + indent;
    if entry.is_dir {
        icons::paint(
            ui.painter(),
            egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 7.0), Vec2::splat(14.0)),
            if is_open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            theme.text_faint,
            1.0,
        );
    }
    x += 17.0;
    let icon = if entry.is_dir {
        if is_open {
            Icon::FolderOpen
        } else {
            Icon::Folder
        }
    } else {
        Icon::File
    };
    let icon_color = if entry.is_dir {
        theme.text_dim
    } else {
        file_color(&entry.path, theme)
    };
    icons::paint(
        ui.painter(),
        egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 7.0), Vec2::splat(14.0)),
        icon,
        icon_color,
        1.2,
    );
    x += 20.0;
    let text_color = if is_active {
        theme.text
    } else {
        theme.text_dim
    };
    let available = rect.right() - x - 10.0;
    let name = middle_ellipsis(&entry.name, ((available / 6.5) as usize).max(6));
    ui.painter().text(
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        crate::theme::ui_font(12.5),
        text_color,
    );

    let resp = resp.on_hover_text(&entry.name);
    let mut out = None;
    if resp.clicked() {
        if entry.is_dir {
            if is_open {
                tree.open.remove(&entry.path);
            } else {
                tree.open.insert(entry.path.clone());
            }
        } else {
            out = Some(FsAction::OpenFile(entry.path.clone()));
        }
    }

    resp.context_menu(|ui| {
        ui.set_min_width(184.0);
        let parent = if entry.is_dir {
            entry.path.clone()
        } else {
            entry
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| entry.path.clone())
        };
        if ui.button("New File").clicked() {
            out = Some(FsAction::NewEntry {
                parent: parent.clone(),
                is_dir: false,
            });
            ui.close();
        }
        if ui.button("New Folder").clicked() {
            out = Some(FsAction::NewEntry {
                parent,
                is_dir: true,
            });
            ui.close();
        }
        ui.separator();
        if ui.button("Rename").clicked() {
            out = Some(FsAction::Rename(entry.path.clone()));
            ui.close();
        }
        if ui.button("Delete").clicked() {
            out = Some(FsAction::Delete(entry.path.clone()));
            ui.close();
        }
        ui.separator();
        if ui.button("Copy Path").clicked() {
            ui.ctx().copy_text(entry.path.display().to_string());
            ui.close();
        }
        if ui.button("Reveal in File Explorer").clicked() {
            out = Some(FsAction::Reveal(entry.path.clone()));
            ui.close();
        }
        ui.separator();
        if ui.button("Refresh").clicked() {
            out = Some(FsAction::Refresh);
            ui.close();
        }
    });
    out
}

pub fn file_color(path: &Path, theme: &Theme) -> Color32 {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" => theme.syn_func,
        "js" | "mjs" | "cjs" | "jsx" => theme.syn_num,
        "ts" | "tsx" => theme.syn_prop,
        "json" => theme.syn_type,
        "md" => theme.syn_str,
        "toml" | "yaml" | "yml" => theme.syn_kw,
        "py" => theme.syn_attr,
        "go" => theme.syn_attr,
        "html" | "htm" => theme.syn_func,
        "css" | "scss" => theme.syn_kw,
        _ => theme.text_faint,
    }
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
}

pub struct SearchOutcome {
    pub run: bool,
    pub open: Option<(PathBuf, usize, usize)>,
}

pub fn show_search(
    ui: &mut Ui,
    state: &mut SearchState,
    root: Option<&Path>,
    theme: &Theme,
) -> SearchOutcome {
    let mut out = SearchOutcome {
        run: false,
        open: None,
    };
    let pad = space::L;
    let rect = ui.available_rect_before_wrap();
    let inner = egui::Rect::from_min_max(
        egui::pos2(rect.left() + pad, rect.top()),
        egui::pos2(rect.right() - pad, rect.bottom()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let ui = &mut child;
    ui.set_width(inner.width());
    ui.add_space(space::XS);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let gap = space::S;
        let toggle_w = 30.0;
        let edit_w = (ui.available_width() - toggle_w * 3.0 - gap * 3.0 - 6.0).max(70.0);
        let edit = ui.add(
            egui::TextEdit::singleline(&mut state.query)
                .id_salt("workspace-search")
                .desired_width(edit_w)
                .hint_text(
                    RichText::new("Search files")
                        .size(12.0)
                        .color(theme.text_faint),
                )
                .text_color(theme.text)
                .margin(Vec2::new(space::S, 6.0)),
        );
        if state.focus {
            edit.request_focus();
            state.focus = false;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out.run = true;
            edit.request_focus();
        }
        ui.add_space(gap);
        let case = ui.add(
            egui::Button::new(RichText::new("Aa").size(11.0).color(if state.case {
                theme.accent
            } else {
                theme.text_faint
            }))
            .fill(if state.case {
                theme.accent_soft
            } else {
                theme.surface
            })
            .stroke(Stroke::new(
                1.0,
                if state.case {
                    theme.accent_line
                } else {
                    theme.border
                },
            ))
            .corner_radius(CornerRadius::same(space::RADIUS_S))
            .min_size(Vec2::new(toggle_w, 28.0)),
        );
        if case.on_hover_text("Match case").clicked() {
            state.case = !state.case;
            out.run = true;
            edit.request_focus();
        }
        ui.add_space(gap);
        let whole = ui.add(
            egui::Button::new(RichText::new("W").size(11.0).color(if state.whole_word {
                theme.accent
            } else {
                theme.text_faint
            }))
            .fill(if state.whole_word {
                theme.accent_soft
            } else {
                theme.surface
            })
            .stroke(Stroke::new(
                1.0,
                if state.whole_word {
                    theme.accent_line
                } else {
                    theme.border
                },
            ))
            .corner_radius(CornerRadius::same(space::RADIUS_S))
            .min_size(Vec2::new(toggle_w, 28.0)),
        );
        if whole.on_hover_text("Whole word").clicked() {
            state.whole_word = !state.whole_word;
            out.run = true;
            edit.request_focus();
        }
        ui.add_space(gap);
        let regex = ui.add(
            egui::Button::new(RichText::new(".*").size(11.0).color(if state.regex {
                theme.accent
            } else {
                theme.text_faint
            }))
            .fill(if state.regex {
                theme.accent_soft
            } else {
                theme.surface
            })
            .stroke(Stroke::new(
                1.0,
                if state.regex {
                    theme.accent_line
                } else {
                    theme.border
                },
            ))
            .corner_radius(CornerRadius::same(space::RADIUS_S))
            .min_size(Vec2::new(toggle_w, 28.0)),
        );
        if regex.on_hover_text("Regular expression").clicked() {
            state.regex = !state.regex;
            state.regex_error = None;
            out.run = true;
            edit.request_focus();
        }
    });
    ui.add_space(space::S);

    if let Some(err) = &state.regex_error {
        ui.add(
            egui::Label::new(RichText::new(err).size(10.5).color(theme.red))
                .wrap_mode(egui::TextWrapMode::Wrap),
        );
        ui.add_space(space::XS);
    }
    if state.running {
        ui.horizontal(|ui| {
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
        ui.label(
            RichText::new(if root.is_some() {
                "Type a query and press Enter"
            } else {
                "Open a folder to search"
            })
            .size(11.5)
            .color(theme.text_faint),
        );
        return out;
    }
    if state.results.is_empty() {
        ui.label(
            RichText::new(format!("No results for “{}”", state.query))
                .size(11.5)
                .color(theme.text_faint),
        );
        return out;
    }

    let file_count = state
        .results
        .iter()
        .map(|h| h.rel.as_str())
        .collect::<HashSet<_>>()
        .len();
    ui.label(
        RichText::new(format!(
            "{} results · {file_count} files",
            state.results.len()
        ))
        .size(10.5)
        .color(theme.text_faint),
    );
    ui.add_space(space::XS);

    crate::ui::vscroll(ui, "search-results")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let row_w = ui.available_width();
            let mut i = 0usize;
            while i < state.results.len() {
                let group_start = i;
                while i < state.results.len()
                    && state.results[i].rel == state.results[group_start].rel
                {
                    i += 1;
                }
                let group = &state.results[group_start..i];
                ui.add_space(space::M);

                let rel = group[0].rel.as_str();
                let (name, dir) = match rel.rsplit_once('/') {
                    Some((dir, name)) => (name, dir),
                    None => (rel, ""),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                    icons::paint(
                        ui.painter(),
                        icon_rect,
                        Icon::File,
                        file_color(&group[0].path, theme),
                        1.1,
                    );
                    ui.label(
                        RichText::new(name)
                            .font(crate::theme::ui_medium(11.5))
                            .color(theme.text),
                    );
                    if !dir.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(dir).size(10.5).color(theme.text_faint))
                                .truncate(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(group.len().to_string())
                                .size(10.0)
                                .color(theme.text_faint),
                        );
                    });
                });
                ui.add_space(2.0);

                for hit in group {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, 22.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(space::RADIUS_S),
                            Color32::from_white_alpha(7),
                        );
                    }
                    ui.painter().text(
                        egui::pos2(rect.left() + 30.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        hit.line.to_string(),
                        crate::theme::mono_font(10.5),
                        theme.text_disabled,
                    );
                    let snippet = hit.text.trim();
                    let avail = (row_w - 44.0).max(40.0);
                    let snippet = crate::design::ellipsize(snippet, avail, 6.1);
                    ui.painter().text(
                        egui::pos2(rect.left() + 40.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        snippet,
                        crate::theme::ui_font(11.5),
                        theme.text_dim,
                    );
                    if resp.clicked() {
                        out.open = Some((hit.path.clone(), hit.line, hit.col + 1));
                    }
                }
            }
        });
    out
}

/// A left icon for the activity rail.
pub fn rail_button(ui: &mut Ui, icon: Icon, active: bool, tip: &str, theme: &Theme) -> Response {
    let size = 36.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), Color32::from_white_alpha(10));
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(rect.left() - 1.0, rect.center().y - 9.0),
                Vec2::new(2.0, 18.0),
            ),
            CornerRadius::same(1),
            theme.accent,
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), Color32::from_white_alpha(6));
    }
    let color = if active { theme.text } else { theme.text_faint };
    icons::paint(ui.painter(), rect.shrink(10.0), icon, color, 1.3);
    resp.on_hover_text(RichText::new(tip).size(11.5).color(theme.text_dim))
}
