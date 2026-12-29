//! Wave 4 git depth: commit-graph and stash panel renders plus the editor's
//! inline working-tree change markers, at both standard window sizes.

use std::path::PathBuf;

use egui::{pos2, Context, Rect};

use oxicode::editor::Buffer;
use oxicode::git::{GitCommit, GitEntry, GitInfo, GitStatus, LineMark, MarkKind, StashEntry};
use oxicode::theme::{self, DARK};
use oxicode::ui::editor_view::{self, EditorStyle, OpenFile};
use oxicode::ui::git_view::{self, GitUi};
use oxicode::ui::palette;

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn assert_inside(output: &egui::FullOutput, size: egui::Vec2) {
    assert!(!output.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &output.shapes {
        let paint = shape.shape.visual_bounding_rect();
        let visible = paint.intersect(shape.clip_rect);
        if !visible.is_positive() {
            continue;
        }
        assert!(
            bounds.expand(8.0).contains_rect(visible),
            "shape painted outside the window: {visible:?} not in {bounds:?}"
        );
    }
}

fn sample_graph_state() -> GitUi {
    let commits = vec![
        GitCommit {
            hash: "c0ffee1".into(),
            subject: "Merge branch 'feature/graph' into main".into(),
            author: "Ada Lovelace".into(),
            when: "5 minutes ago".into(),
            parents: vec!["c0ffee0".into(), "beef002".into()],
            refs: vec!["HEAD -> main".into(), "origin/main".into()],
        },
        GitCommit {
            hash: "c0ffee0".into(),
            subject: "Add stash management to the Git panel".into(),
            author: "Ada Lovelace".into(),
            when: "20 minutes ago".into(),
            parents: vec!["c0ffee9".into()],
            refs: vec![],
        },
        GitCommit {
            hash: "beef002".into(),
            subject: "Draw commit graph lanes and ref badges".into(),
            author: "Grace Hopper".into(),
            when: "1 hour ago".into(),
            parents: vec!["c0ffee9".into()],
            refs: vec!["feature/graph".into()],
        },
        GitCommit {
            hash: "c0ffee9".into(),
            subject: "Inline change markers in the editor".into(),
            author: "Grace Hopper".into(),
            when: "2 hours ago".into(),
            parents: vec!["c0ffee8".into()],
            refs: vec![],
        },
        GitCommit {
            hash: "c0ffee8".into(),
            subject: "Release 0.1.26".into(),
            author: "Ada Lovelace".into(),
            when: "1 day ago".into(),
            parents: vec![],
            refs: vec!["tag: v0.1.26".into()],
        },
    ];
    GitUi {
        status: GitStatus {
            branch: "main".into(),
            entries: vec![
                GitEntry {
                    path: "src/git.rs".into(),
                    index: ' ',
                    work: 'M',
                },
                GitEntry {
                    path: "src/ui/git_view.rs".into(),
                    index: 'M',
                    work: ' ',
                },
            ],
            repo: true,
            error: None,
        },
        info: GitInfo {
            branches: vec!["main".into(), "feature/graph".into()],
            commits,
            stashes: vec![
                StashEntry {
                    index: 0,
                    selector: "stash@{0}".into(),
                    message: "WIP on main: stash panel polish".into(),
                    when: "2 minutes ago".into(),
                },
                StashEntry {
                    index: 1,
                    selector: "stash@{1}".into(),
                    message: "On feature/graph: experiment with lane colors".into(),
                    when: "3 days ago".into(),
                },
            ],
            upstream: Some("origin/main".into()),
            ahead: 1,
            behind: 0,
            error: None,
        },
        stashes_open: true,
        ..Default::default()
    }
}

fn editor_style() -> EditorStyle {
    EditorStyle {
        font_size: 12.5,
        line_numbers: true,
        show_indents: false,
        wrap: false,
        rainbow: false,
        sticky: 0,
        whitespace: oxicode::config::WhitespaceMode::Off,
        ruler: 0,
        minimap: false,
        indent: None,
        problems: Vec::new(),
        breakpoints: Vec::new(),
        execution_line: None,
    }
}

#[test]
fn palette_exposes_inline_and_stash_commands() {
    let names: Vec<&str> = palette::commands().iter().map(|c| c.0).collect();
    assert!(names.contains(&"Toggle Inline Changes"));
    assert!(names.contains(&"Stash Changes…"));
    assert!(names.contains(&"Pop Latest Stash"));
}

mod raster {
    use std::collections::HashMap;
    use std::fs;
    use std::io::BufWriter;
    use std::path::{Path, PathBuf};

    use egui::epaint::{ClippedPrimitive, Mesh, Primitive};
    use egui::{pos2, Context, RawInput, Rect, TextureId, Vec2};

    #[derive(Clone)]
    struct Tex {
        w: usize,
        h: usize,
        px: Vec<[u8; 4]>,
    }

    type TexMap = HashMap<TextureId, Tex>;

    fn apply_deltas(textures: &mut TexMap, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for d in deltas.iter() {
                let egui::ImageData::Color(img) = &d.image;
                let (w, h) = (img.width(), img.height());
                let raw = img.as_raw();
                if d.pos.is_none() {
                    let px = raw
                        .chunks_exact(4)
                        .map(|c| [c[0], c[1], c[2], c[3]])
                        .collect();
                    textures.insert(*id, Tex { w, h, px });
                } else if let Some(t) = textures.get_mut(id) {
                    let [ox, oy] = d.pos.unwrap();
                    for y in 0..h {
                        for x in 0..w {
                            if ox + x < t.w && oy + y < t.h {
                                let i = (y * w + x) * 4;
                                t.px[(oy + y) * t.w + (ox + x)] =
                                    [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]];
                            }
                        }
                    }
                }
            }
        }
    }

    fn paint_mesh(buf: &mut [u8], width: usize, height: usize, mesh: &Mesh, clip: Rect, tex: &Tex) {
        for tri in mesh.indices.chunks_exact(3) {
            let a = mesh.vertices[tri[0] as usize];
            let b = mesh.vertices[tri[1] as usize];
            let c = mesh.vertices[tri[2] as usize];
            let min_x = a.pos.x.min(b.pos.x).min(c.pos.x).max(clip.min.x).max(0.0);
            let max_x = a
                .pos
                .x
                .max(b.pos.x)
                .max(c.pos.x)
                .min(clip.max.x)
                .min(width as f32);
            let min_y = a.pos.y.min(b.pos.y).min(c.pos.y).max(clip.min.y).max(0.0);
            let max_y = a
                .pos
                .y
                .max(b.pos.y)
                .max(c.pos.y)
                .min(clip.max.y)
                .min(height as f32);
            if max_x <= min_x || max_y <= min_y {
                continue;
            }
            let area = (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y)
                - (c.pos.x - a.pos.x) * (b.pos.y - a.pos.y);
            if area.abs() < 1e-6 {
                continue;
            }
            let inv = 1.0 / area;
            let ca = a.color.to_array();
            let cb = b.color.to_array();
            let cc = c.color.to_array();
            let x0 = min_x.floor() as usize;
            let x1 = (max_x.ceil() as usize).min(width);
            let y0 = min_y.floor() as usize;
            let y1 = (max_y.ceil() as usize).min(height);
            for py in y0..y1 {
                let fy = py as f32 + 0.5;
                for px in x0..x1 {
                    let fx = px as f32 + 0.5;
                    let w0 =
                        ((b.pos.x - fx) * (c.pos.y - fy) - (c.pos.x - fx) * (b.pos.y - fy)) * inv;
                    let w1 =
                        ((c.pos.x - fx) * (a.pos.y - fy) - (a.pos.x - fx) * (c.pos.y - fy)) * inv;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let u = w0 * a.uv.x + w1 * b.uv.x + w2 * c.uv.x;
                    let v = w0 * a.uv.y + w1 * b.uv.y + w2 * c.uv.y;
                    let tx =
                        ((u * tex.w as f32).floor() as isize).clamp(0, tex.w as isize - 1) as usize;
                    let ty =
                        ((v * tex.h as f32).floor() as isize).clamp(0, tex.h as isize - 1) as usize;
                    let t = tex.px[ty * tex.w + tx];
                    if t[3] == 0 {
                        continue;
                    }
                    let r = (w0 * ca[0] as f32 + w1 * cb[0] as f32 + w2 * cc[0] as f32) as f32;
                    let g = (w0 * ca[1] as f32 + w1 * cb[1] as f32 + w2 * cc[1] as f32) as f32;
                    let bl = (w0 * ca[2] as f32 + w1 * cb[2] as f32 + w2 * cc[2] as f32) as f32;
                    let al = (w0 * ca[3] as f32 + w1 * cb[3] as f32 + w2 * cc[3] as f32) as f32;
                    let sr = (r * t[0] as f32 / 255.0).round() as f32;
                    let sg = (g * t[1] as f32 / 255.0).round() as f32;
                    let sb = (bl * t[2] as f32 / 255.0).round() as f32;
                    let sa = (al * t[3] as f32 / 255.0) / 255.0;
                    let idx = (py * width + px) * 4;
                    for (k, s) in [(0, sr), (1, sg), (2, sb)] {
                        let dst = buf[idx + k] as f32;
                        buf[idx + k] = (s + dst * (1.0 - sa)).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }

    fn rasterize(
        width: usize,
        height: usize,
        background: egui::Color32,
        prims: &[ClippedPrimitive],
        textures: &TexMap,
    ) -> Vec<u8> {
        let mut buf = vec![0u8; width * height * 4];
        for p in buf.chunks_exact_mut(4) {
            p[0] = background.r();
            p[1] = background.g();
            p[2] = background.b();
            p[3] = 255;
        }
        for prim in prims {
            let Primitive::Mesh(mesh) = &prim.primitive else {
                continue;
            };
            let Some(tex) = textures.get(&mesh.texture_id) else {
                continue;
            };
            paint_mesh(&mut buf, width, height, mesh, prim.clip_rect, tex);
        }
        buf
    }

    fn render_dir() -> PathBuf {
        let dir = std::env::var("GIT_RENDER_DIR").unwrap_or_else(|_| {
            r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-51".into()
        });
        fs::create_dir_all(&dir).expect("create render dir");
        PathBuf::from(dir)
    }

    fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
        let file = fs::File::create(path).expect("create png");
        let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }

    /// Runs the frame twice, checks bounds, and writes the rasterized frame.
    pub fn capture(
        ctx: &Context,
        size: Vec2,
        background: egui::Color32,
        name: &str,
        mut build: impl FnMut(&mut egui::Ui),
    ) {
        let mut textures = TexMap::new();
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| build(ui));
            apply_deltas(&mut textures, &out.textures_delta);
            out.textures_delta.clear();
            shapes = out.shapes;
        }
        let output = egui::FullOutput {
            shapes,
            ..Default::default()
        };
        super::assert_inside(&output, size);
        let prims = ctx.tessellate(output.shapes, 1.0);
        let (w, h) = (size.x as usize, size.y as usize);
        let rgba = rasterize(w, h, background, &prims, &textures);
        let path = render_dir().join(name);
        save_png(&path, w, h, &rgba);
        println!("wrote {}", path.display());
    }
}

#[test]
fn git_panel_graph_and_stashes_capture_both_sizes() {
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut state = sample_graph_state();
        let name = format!("git-graph-stashes-{}x{}.png", size.x as u32, size.y as u32);
        raster::capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::Panel::left("git-graph-preview")
                .default_size(300.0)
                .min_size(300.0)
                .max_size(300.0)
                .frame(egui::Frame::NONE.fill(DARK.bg))
                .show(ui, |ui| {
                    let _ = git_view::show(ui, &mut state, &DARK);
                });
        });
    }
}

fn inline_file() -> OpenFile {
    let text = "fn main() {\n\
    let total = 1;\n\
    let label = \"one\";\n\
    println!(\"{label} {total}\");\n\
    let added = true;\n\
    let modified = total + 1;\n\
    println!(\"{modified}\");\n\
}\n";
    let mut file = OpenFile::new(Buffer::from_text(
        Some(PathBuf::from("inline_demo.rs")),
        text,
    ));
    file.view.inline_marks = vec![
        LineMark {
            line: 2,
            kind: MarkKind::Modified,
            hunk: 0,
        },
        LineMark {
            line: 4,
            kind: MarkKind::Added,
            hunk: 1,
        },
        LineMark {
            line: 5,
            kind: MarkKind::Modified,
            hunk: 1,
        },
    ];
    file
}

#[test]
fn editor_inline_change_markers_capture_both_sizes() {
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut file = inline_file();
        let name = format!("editor-inline-{}x{}.png", size.x as u32, size.y as u32);
        raster::capture(&ctx, size, DARK.bg, &name, |ui| {
            let out = editor_view::show(ui, &mut file, &DARK, &editor_style());
            assert!(!out.save);
        });
    }
}

#[test]
fn git_panel_stash_prompt_and_drop_confirm_capture_both_sizes() {
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let ctx = context();
        let mut state = sample_graph_state();
        state.stashes_open = true;
        state.stash_prompt_open = true;
        state.stash_message = "WIP: graph polish".into();
        state.confirm_drop = Some(1);
        let name = format!(
            "git-stash-prompt-{}x{}.png",
            size.x as u32,
            size.y as u32
        );
        raster::capture(&ctx, size, DARK.bg, &name, |ui| {
            egui::Panel::left("git-stash-prompt-preview")
                .default_size(300.0)
                .min_size(300.0)
                .max_size(300.0)
                .frame(egui::Frame::NONE.fill(DARK.bg))
                .show(ui, |ui| {
                    let outcome = git_view::show(ui, &mut state, &DARK);
                    assert!(outcome.stash_push.is_none() && outcome.stash_drop.is_none());
                });
        });
    }
}
