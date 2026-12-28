//! Headless render checks for the Source Control view's branch switcher,
//! remote sync row and commit history at both standard window sizes.

use egui::{pos2, Context, RawInput, Rect};

use oxicode::git::{GitCommit, GitEntry, GitInfo, GitStatus};
use oxicode::theme::{self, DARK};
use oxicode::ui::git_view::{self, GitUi};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn frame(
    ctx: &Context,
    size: egui::Vec2,
    mut build: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = None;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        out.textures_delta.clear();
        output = Some(out);
    }
    output.expect("at least one frame")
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

fn sample_state(open_menu: bool) -> GitUi {
    GitUi {
        status: GitStatus {
            branch: "feature/git-panel".into(),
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
            branches: vec![
                "feature/git-panel".into(),
                "main".into(),
                "release-0.2".into(),
            ],
            commits: (0..30)
                .map(|i| GitCommit {
                    hash: format!("{:07x}", 0xa1b2c30 + i),
                    subject: format!(
                        "Commit {i}: a reasonably long commit subject that should ellipsize"
                    ),
                    author: "Ada Lovelace".into(),
                    when: format!("{} hours ago", i + 1),
                    parents: Vec::new(),
                    refs: Vec::new(),
                })
                .collect(),
            stashes: Vec::new(),
            upstream: Some("origin/feature/git-panel".into()),
            ahead: 2,
            behind: 1,
            error: None,
        },
        branch_menu_open: open_menu,
        ..Default::default()
    }
}

#[test]
fn git_view_renders_branch_remote_and_history() {
    let ctx = context();
    let mut state = sample_state(false);
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let output = frame(&ctx, size, |ui| {
            let outcome = git_view::show(ui, &mut state, &DARK);
            assert!(
                !outcome.pull
                    && !outcome.push
                    && outcome.checkout.is_none()
                    && outcome.create_branch.is_none()
            );
        });
        assert_inside(&output, size);
    }
}

#[test]
fn git_view_renders_open_branch_menu() {
    let ctx = context();
    let mut state = sample_state(true);
    state.new_branch = "new-feature".into();
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        let output = frame(&ctx, size, |ui| {
            let outcome = git_view::show(ui, &mut state, &DARK);
            assert!(outcome.checkout.is_none() && outcome.create_branch.is_none());
        });
        assert_inside(&output, size);
    }
}

#[test]
fn git_view_survives_error_and_empty_history() {
    let ctx = context();
    let mut state = GitUi {
        status: GitStatus {
            branch: "main".into(),
            repo: true,
            error: Some(
                "Your local changes would be overwritten. Commit or stash them first.".into(),
            ),
            ..Default::default()
        },
        ..Default::default()
    };
    let size = egui::vec2(1280.0, 720.0);
    let output = frame(&ctx, size, |ui| {
        let outcome = git_view::show(ui, &mut state, &DARK);
        assert!(!outcome.refresh && !outcome.commit);
    });
    assert_inside(&output, size);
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
            r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\OXIC-22".into()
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
fn git_view_captures_frames() {
    for size in [egui::vec2(1280.0, 720.0), egui::vec2(1000.0, 620.0)] {
        for open in [false, true] {
            let ctx = context();
            let mut state = sample_state(open);
            if open {
                state.new_branch = "new-feature".into();
            }
            let name = format!(
                "git-{}-{}x{}.png",
                if open { "branch-menu" } else { "panel" },
                size.x as u32,
                size.y as u32
            );
            raster::capture(&ctx, size, DARK.bg, &name, |ui| {
                egui::Panel::left("git-preview")
                    .default_size(276.0)
                    .min_size(276.0)
                    .max_size(276.0)
                    .frame(egui::Frame::NONE.fill(DARK.bg))
                    .show(ui, |ui| {
                        let _ = git_view::show(ui, &mut state, &DARK);
                    });
            });
        }
    }
}
