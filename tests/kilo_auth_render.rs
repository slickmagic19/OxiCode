//! Headless renders for the Kilo sign-in and sign-out cards and the signed-in
//! account badge at 1280x720 and 1000x620, with a bounds check.

use std::collections::HashMap;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use egui::epaint::{Mesh, Primitive};
use egui::{pos2, vec2, Context, RawInput, Rect, TextureId};

use oxicode::agent::types::{AgentStatus, Profile, SignInPhase, SignInState};
use oxicode::config::Settings;
use oxicode::theme::{self, DARK};
use oxicode::ui::agent_panel::{self, AgentData, AgentPrefs, AgentUi};
use oxicode::ui::settings_view::{self, Page, Scope, View};

fn context() -> Context {
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply_style(&ctx, 12.5, 1.0);
    ctx
}

fn prefs() -> AgentPrefs<'static> {
    AgentPrefs {
        model: None,
        agent_name: Some("build"),
        full_auto: false,
        free_only: true,
        reasoning: None,
        pinned: &[],
    }
}

fn ready_data() -> AgentData {
    AgentData {
        status: AgentStatus::Ready {
            version: "7.10.0".into(),
            cli: "kilo".into(),
        },
        connected: true,
        account_known: true,
        ..AgentData::default()
    }
}

fn render_dir() -> PathBuf {
    let dir = std::env::var("KILO_AUTH_RENDER_DIR").unwrap_or_else(|_| {
        r"C:\Users\Superior\.capy\artifacts\captain-cap-oxi\renders\W5F-3".into()
    });
    fs::create_dir_all(&dir).expect("create render dir");
    PathBuf::from(dir)
}

fn assert_inside(out: &egui::FullOutput, size: egui::Vec2) {
    assert!(!out.shapes.is_empty(), "nothing was painted");
    let bounds = Rect::from_min_size(pos2(0.0, 0.0), size);
    for shape in &out.shapes {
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

fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::epaint::Shape::Vec(items) => {
            for item in items {
                collect_texts(item, out);
            }
        }
        _ => {}
    }
}

fn collect_text_rects(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::epaint::Shape::Text(t) => out.push((
            t.galley.text().to_string(),
            Rect::from_min_size(t.pos, t.galley.size()),
        )),
        egui::epaint::Shape::Vec(items) => {
            for item in items {
                collect_text_rects(item, out);
            }
        }
        _ => {}
    }
}

fn capture(size: egui::Vec2, name: &str, mut build: impl FnMut(&mut egui::Ui)) -> Vec<String> {
    let ctx = context();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut texts = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| build(ui));
        apply_deltas(&mut textures, &out.textures_delta);
        assert_inside(&out, size);
        out.textures_delta.clear();
        texts.clear();
        for shape in &out.shapes {
            collect_texts(&shape.shape, &mut texts);
        }
        shapes = out.shapes;
    }
    let prims = ctx.tessellate(shapes, 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut buf = vec![0u8; w * h * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = DARK.bg.r();
        p[1] = DARK.bg.g();
        p[2] = DARK.bg.b();
        p[3] = 255;
    }
    for prim in &prims {
        let Primitive::Mesh(mesh) = &prim.primitive else {
            continue;
        };
        let Some(tex) = textures.get(&mesh.texture_id) else {
            continue;
        };
        paint_mesh(&mut buf, w, h, mesh, prim.clip_rect, tex);
    }
    let path = render_dir().join(name);
    save_png(&path, w, h, &buf);
    println!("wrote {}", path.display());
    texts
}

fn sizes() -> [(&'static str, egui::Vec2); 2] {
    [
        ("1280x720", vec2(1280.0, 720.0)),
        ("1000x620", vec2(1000.0, 620.0)),
    ]
}

fn render_agent_card(size: egui::Vec2, name: &str, data: &AgentData) -> Vec<String> {
    let mut state = AgentUi::new();
    state.stick_bottom = true;
    let panel_w = if size.x >= 1200.0 { 560.0 } else { 480.0 };
    capture(size, name, |ui| {
        egui::Panel::right("kilo-auth-card-render")
            .resizable(false)
            .default_size(panel_w)
            .min_size(panel_w)
            .max_size(panel_w)
            .frame(egui::Frame::NONE.fill(DARK.panel))
            .show(ui, |ui| {
                let _ = agent_panel::show(ui, data, &mut state, &DARK, prefs());
            });
    })
}

#[test]
fn render_signin_waiting_with_code_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        data.signin = SignInState {
            phase: SignInPhase::Waiting,
            waiting: true,
            url: Some("https://uts.kiloapps.io/device".into()),
            code: Some("DVTT-RMMK".into()),
            error: None,
            browser_error: None,
            succeeded_at: None,
        };
        render_agent_card(size, &format!("signin-waiting-{label}.png"), &data);
    }
}

#[test]
fn render_signin_error_with_retry_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        let mut state = SignInState {
            phase: SignInPhase::Waiting,
            waiting: true,
            url: Some("https://uts.kiloapps.io/device".into()),
            code: Some("DVTT-RMMK".into()),
            error: None,
            browser_error: None,
            succeeded_at: None,
        };
        state.fail("Sign-in failed: timed out after 5 minutes. Try again, or run `kilo account login --device` in a terminal.");
        state.browser_error = Some("ShellExecuteW failed with code 5".into());
        data.signin = state;
        render_agent_card(size, &format!("signin-error-{label}.png"), &data);
    }
}

#[test]
fn render_signout_error_with_actions_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        data.profile = Some(Profile {
            name: "Achi".into(),
            email: "achi@example.com".into(),
        });
        data.signout_error = Some(
            "This Kilo server does not support sign-out (DELETE /auth/kilo returned 404). Update the Kilo Code CLI, or run `kilo account logout` in a terminal. Details: DELETE /auth/kilo → HTTP 404 Not Found".into(),
        );
        render_agent_card(size, &format!("signout-error-{label}.png"), &data);
    }
}

#[test]
fn render_signed_in_account_badge_at_both_sizes() {
    for (label, size) in sizes() {
        let ctx = context();
        let mut settings = Settings::default();
        let profile = Profile {
            name: "Achi".into(),
            email: "achi@example.com".into(),
        };
        let update = oxicode::update::Updater::new();
        let mut textures = TexMap::new();
        let mut shapes = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        for frame in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                focused: true,
                ..Default::default()
            };
            let mut page = if frame == 0 {
                Page::TextEditor
            } else {
                Page::Application
            };
            let mut scope = Scope::User;
            let mut out = ctx.run_ui(input, |ui| {
                let action = settings_view::show(
                    ui,
                    &mut settings,
                    View {
                        status: &AgentStatus::Ready {
                            version: "7.10.0".into(),
                            cli: "kilo".into(),
                        },
                        has_workspace: true,
                        baseline: &Settings::default(),
                        model_label: "kilo-auto/free",
                        usage: Default::default(),
                        profile: Some(&profile),
                        update: &update,
                    },
                    &mut page,
                    &mut scope,
                    &DARK,
                );
                assert!(!action.sign_out, "render makes no action");
            });
            apply_deltas(&mut textures, &out.textures_delta);
            out.textures_delta.clear();
            assert_inside(&out, size);
            texts = out
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            shapes = out.shapes;
        }
        assert!(
            texts.iter().any(|t| t == "Achi"),
            "the signed-in name is rendered at {label}: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Sign out"),
            "Sign out is rendered at {label}"
        );
        let prims = ctx.tessellate(shapes, 1.0);
        let (w, h) = (size.x as usize, size.y as usize);
        let mut buf = vec![0u8; w * h * 4];
        for p in buf.chunks_exact_mut(4) {
            p[0] = DARK.bg.r();
            p[1] = DARK.bg.g();
            p[2] = DARK.bg.b();
            p[3] = 255;
        }
        for prim in &prims {
            let Primitive::Mesh(mesh) = &prim.primitive else {
                continue;
            };
            if let Some(tex) = textures.get(&mesh.texture_id) {
                paint_mesh(&mut buf, w, h, mesh, prim.clip_rect, tex);
            }
        }
        let path = render_dir().join(format!("signed-in-badge-{label}.png"));
        save_png(&path, w, h, &buf);
        println!("wrote {}", path.display());
    }
}

#[test]
fn render_signin_idle_card_at_both_sizes() {
    for (label, size) in sizes() {
        let data = ready_data();
        assert!(data.profile.is_none());
        let texts = render_agent_card(size, &format!("signin-idle-{label}.png"), &data);
        assert!(
            texts.iter().any(|t| t == "Sign in to Kilo Code"),
            "title: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Sign in"),
            "one Sign in button: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("without a terminal")),
            "calm description: {texts:?}"
        );
    }
}

#[test]
fn render_loading_agent_hides_signin_invite_at_both_sizes() {
    for (label, size) in sizes() {
        let mut starting = ready_data();
        starting.status = AgentStatus::Starting;
        starting.account_known = false;
        let texts = render_agent_card(
            size,
            &format!("signin-loading-starting-{label}.png"),
            &starting,
        );
        assert!(
            !texts.iter().any(|t| t.contains("Sign in to Kilo Code")),
            "{label}: invite must not flash while starting: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Sign in"),
            "{label}: no sign-in button while starting: {texts:?}"
        );

        let mut unknown = ready_data();
        unknown.account_known = false;
        let texts = render_agent_card(
            size,
            &format!("signin-loading-unknown-{label}.png"),
            &unknown,
        );
        assert!(
            !texts.iter().any(|t| t.contains("Sign in to Kilo Code")),
            "{label}: invite must wait for the account answer: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Sign in"),
            "{label}: no sign-in button before the account answer: {texts:?}"
        );
    }
}

#[test]
fn render_signin_starting_card_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        data.signin.begin();
        let texts = render_agent_card(size, &format!("signin-starting-{label}.png"), &data);
        assert!(
            texts.iter().any(|t| t == "Starting Kilo sign-in…"),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Cancel"), "{texts:?}");
        assert!(
            !texts.iter().any(|t| t == "Sign-in failed"),
            "no error while starting"
        );
    }
}

#[test]
fn render_signin_signed_in_card_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        data.profile = Some(Profile {
            name: "Achi".into(),
            email: "achi@example.com".into(),
        });
        data.signin.begin();
        data.signin.challenge(
            Some("https://uts.kiloapps.io/device".into()),
            Some("XBKM-NBFM".into()),
        );
        data.signin.succeed();
        let texts = render_agent_card(size, &format!("signin-signed-in-{label}.png"), &data);
        assert!(
            texts.iter().any(|t| t == "Signed in to Kilo Code"),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Done"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t.contains("Achi")),
            "the account name is shown: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("Sign-in failed")),
            "a signed-in flow never shows an error: {texts:?}"
        );
    }
}

#[test]
fn render_signin_plain_error_card_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        data.signin.begin();
        data.signin.challenge(
            Some("https://uts.kiloapps.io/device".into()),
            Some("XBKM-NBFM".into()),
        );
        data.signin.fail("Sign-in failed: device code expired");
        let texts = render_agent_card(size, &format!("signin-failed-{label}.png"), &data);
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Sign-in failed: device code expired")),
            "plain reason: {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Retry"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t == "kilo account login --device"),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Open browser & sign in"),
            "no stale primary action"
        );
    }
}

#[test]
fn render_verified_signed_in_and_clean_error_cards_at_both_sizes() {
    for (label, size) in sizes() {
        let mut data = ready_data();
        data.profile = Some(Profile {
            name: "Achi".into(),
            email: "achi@example.com".into(),
        });
        let mut state = SignInState::default();
        state.begin();
        state.challenge(
            Some("https://uts.kiloapps.io/device".into()),
            Some("XBKM-NBFM".into()),
        );
        // A stale failure toast text must be dropped once the account verifies.
        state.fail("Sign-in failed: --auto     auto-approve permissions that are not explicitly denied (dangerous!)");
        state.succeed();
        data.signin = state;
        let texts = render_agent_card(
            size,
            &format!("signin-verified-signed-in-{label}.png"),
            &data,
        );
        assert!(
            texts.iter().any(|t| t == "Signed in as Achi"),
            "the verified account name is shown: {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Done"), "{texts:?}");
        assert!(
            !texts.iter().any(|t| t.contains("Sign-in failed")),
            "no stale failure on the signed-in card: {texts:?}"
        );

        let mut data = ready_data();
        data.signin.begin();
        data.signin.challenge(
            Some("https://uts.kiloapps.io/device".into()),
            Some("XBKM-NBFM".into()),
        );
        data.signin.fail(
            "Sign-in failed: Kilo CLI exited before showing a sign-in code. Run `kilo account login --device` in a terminal for details.",
        );
        let texts = render_agent_card(
            size,
            &format!("signin-clean-error-{label}.png"),
            &data,
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("exited before showing a sign-in code")),
            "clean failure reason is shown: {texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Retry"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t == "kilo account login --device"),
            "manual fallback is offered: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("--auto") || t.contains("auto-approve")),
            "help text never reaches the error card: {texts:?}"
        );
    }
}

fn render_account_card(
    size: egui::Vec2,
    name: &str,
    profile: Option<&Profile>,
) -> Vec<(String, Rect)> {
    let ctx = context();
    let mut settings = Settings::default();
    let update = oxicode::update::Updater::new();
    let mut textures = TexMap::new();
    let mut shapes = Vec::new();
    let mut labelled: Vec<(String, Rect)> = Vec::new();
    for frame in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            focused: true,
            ..Default::default()
        };
        let mut page = if frame == 0 {
            Page::TextEditor
        } else {
            Page::Application
        };
        let mut scope = Scope::User;
        let mut out = ctx.run_ui(input, |ui| {
            let action = settings_view::show(
                ui,
                &mut settings,
                View {
                    status: &AgentStatus::Offline("Kilo Code CLI not found".into()),
                    has_workspace: false,
                    baseline: &Settings::default(),
                    model_label: "kilo-auto/free",
                    usage: Default::default(),
                    profile,
                    update: &update,
                },
                &mut page,
                &mut scope,
                &DARK,
            );
            assert!(
                !action.sign_in && !action.sign_in_again && !action.sign_out,
                "a render makes no account action"
            );
        });
        apply_deltas(&mut textures, &out.textures_delta);
        out.textures_delta.clear();
        assert_inside(&out, size);
        labelled.clear();
        for shape in &out.shapes {
            collect_text_rects(&shape.shape, &mut labelled);
        }
        shapes = out.shapes;
    }
    let prims = ctx.tessellate(shapes, 1.0);
    let (w, h) = (size.x as usize, size.y as usize);
    let mut buf = vec![0u8; w * h * 4];
    for p in buf.chunks_exact_mut(4) {
        p[0] = DARK.bg.r();
        p[1] = DARK.bg.g();
        p[2] = DARK.bg.b();
        p[3] = 255;
    }
    for prim in &prims {
        let Primitive::Mesh(mesh) = &prim.primitive else {
            continue;
        };
        if let Some(tex) = textures.get(&mesh.texture_id) {
            paint_mesh(&mut buf, w, h, mesh, prim.clip_rect, tex);
        }
    }
    let path = render_dir().join(name);
    save_png(&path, w, h, &buf);
    println!("wrote {}", path.display());
    labelled
}

fn text_rect(labelled: &[(String, Rect)], text: &str) -> Option<Rect> {
    labelled
        .iter()
        .find(|(t, _)| t == text)
        .map(|(_, rect)| *rect)
}

#[test]
fn account_card_layout_is_aligned_at_both_sizes() {
    let profile = Profile {
        name: "Achi".into(),
        email: "achi@example.com".into(),
    };
    let bounds = |size: egui::Vec2| Rect::from_min_size(pos2(0.0, 0.0), size);
    for (label, size) in sizes() {
        let labelled =
            render_account_card(size, &format!("account-card-{label}.png"), Some(&profile));
        let names: Vec<&str> = labelled.iter().map(|(t, _)| t.as_str()).collect();
        let heading = text_rect(&labelled, "Kilo Code: Account")
            .unwrap_or_else(|| panic!("account heading missing at {label}: {names:?}"));
        let name = text_rect(&labelled, "Achi")
            .unwrap_or_else(|| panic!("account name missing at {label}: {names:?}"));
        let again = text_rect(&labelled, "Sign in again")
            .unwrap_or_else(|| panic!("Sign in again missing at {label}: {names:?}"));
        let out = text_rect(&labelled, "Sign out")
            .unwrap_or_else(|| panic!("Sign out missing at {label}: {names:?}"));
        let initial = text_rect(&labelled, "A")
            .unwrap_or_else(|| panic!("avatar initial missing at {label}: {names:?}"));
        let window = bounds(size);
        for (what, rect) in [
            ("heading", heading),
            ("name", name),
            ("initial", initial),
            ("Sign in again", again),
            ("Sign out", out),
        ] {
            assert!(
                window.contains_rect(rect),
                "{what} at {label} escapes the window: {rect:?} in {window:?}"
            );
        }
        assert!(
            (again.center().y - out.center().y).abs() <= 1.0,
            "buttons share one row at {label}: {again:?} vs {out:?}"
        );
        assert!(
            (again.height() - out.height()).abs() <= 1.0,
            "buttons share one height at {label}: {again:?} vs {out:?}"
        );
        assert!(
            again.left() < out.left(),
            "Sign in again sits before Sign out at {label}: {again:?} vs {out:?}"
        );
        assert!(
            name.bottom() <= again.top() + 1.0,
            "the name has its own line above the buttons at {label}: name {name:?}, buttons {again:?}"
        );
        assert!(
            initial.right() <= name.left() + 1.0,
            "the avatar sits beside the name at {label}: {initial:?} vs {name:?}"
        );
        assert!(
            again.left() >= heading.left(),
            "the account control stays in the right column at {label}"
        );
    }
}

#[test]
fn account_card_signed_out_variant_at_both_sizes() {
    for (label, size) in sizes() {
        let labelled =
            render_account_card(size, &format!("account-card-signed-out-{label}.png"), None);
        let names: Vec<&str> = labelled.iter().map(|(t, _)| t.as_str()).collect();
        assert!(text_rect(&labelled, "Sign in").is_some(), "{names:?}");
        assert!(text_rect(&labelled, "Sign out").is_none(), "{names:?}");
        assert!(
            text_rect(&labelled, "Kilo Code: Account").is_some(),
            "{names:?}"
        );
    }
}

// ---- rasterizer ------------------------------------------------------------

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
        let area =
            (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (c.pos.x - a.pos.x) * (b.pos.y - a.pos.y);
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
                let w0 = ((b.pos.x - fx) * (c.pos.y - fy) - (c.pos.x - fx) * (b.pos.y - fy)) * inv;
                let w1 = ((c.pos.x - fx) * (a.pos.y - fy) - (a.pos.x - fx) * (c.pos.y - fy)) * inv;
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
                let sr = (r * t[0] as f32 / 255.0).round();
                let sg = (g * t[1] as f32 / 255.0).round();
                let sb = (bl * t[2] as f32 / 255.0).round();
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

fn save_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
    let file = fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}
