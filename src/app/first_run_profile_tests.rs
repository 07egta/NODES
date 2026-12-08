//! Clean-profile startup contract; no production initialization changes.

use super::*;
use std::process::Command;
use std::{fs, thread};

const CHILD_ROOT: &str = "NODES_FIRST_RUN_FIXTURE_ROOT";
const TEST_NAME: &str = "app::first_run_profile_tests::clean_profile_initialization";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn contains_text(shape: &egui::Shape, expected: &str) -> bool {
    match shape {
        egui::Shape::Text(text) => text.galley.text() == expected,
        egui::Shape::Vec(shapes) => shapes.iter().any(|shape| contains_text(shape, expected)),
        _ => false,
    }
}

fn assert_initial_screen(app: &mut NodesApp, ctx: &egui::Context) {
    let mut frame = eframe::Frame::_new_kittest();
    let expected = ["ファイル", "表示", "mm / °", "はじめての形づくり"];
    let mut seen = [false; 4];
    // An egui Area can use its first pass for sizing. Inspect subsequent passes too.
    for _ in 0..3 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 900.),
                )),
                ..Default::default()
            },
            |ctx| {
                eframe::App::update(app, ctx, &mut frame);
                ctx.fonts_mut(|fonts| {
                    assert!(fonts.has_glyphs(
                        &FontId::proportional(13.),
                        "ファイル表示はじめての形づくり"
                    ));
                });
            },
        );
        for (index, label) in expected.iter().enumerate() {
            seen[index] |= output
                .shapes
                .iter()
                .any(|shape| contains_text(&shape.shape, label));
        }
    }
    for (label, present) in expected.into_iter().zip(seen) {
        assert!(present, "initial frame did not contain {label}");
    }
}

fn check_profile(root: &Path) {
    assert_eq!(fs::read(root.join("fixture-owner")).unwrap(), b"first-run");
    let profile = root.join("profile 日本語");
    assert!(!profile.exists(), "the fixture requires an unused profile");
    let settings_path = profile
        .join(if cfg!(windows) { "NODES" } else { "morphlet" })
        .join("settings.txt");
    assert_eq!(ui_polish::settings_path().unwrap(), settings_path);
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, None);

    assert!(app.workspace_mode == WorkspaceMode::Easy);
    assert_eq!(
        (app.show_library, app.show_workspace, app.show_inspector),
        (false, true, true)
    );
    assert_eq!(app.theme_mode, theme::Mode::Melt);
    assert_eq!(theme::mode(), theme::Mode::Melt);
    assert!(ctx.style().visuals.dark_mode);
    assert_eq!(app.ui_scale.to_bits(), 1.0_f32.to_bits());
    assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Standard);
    assert!(ui_polish::hover_labels_enabled());
    assert!(!app.canvas.hide_grid);
    assert_eq!(app.project.name, "ねじれの花器");
    assert_eq!(app.project.graph.nodes.len(), 3);
    assert!(
        app.project
            .graph
            .nodes
            .iter()
            .any(|node| node.kind == NodeKind::Vase && app.canvas.selected.contains(&node.id))
    );
    assert!(app.file_path.is_none());
    assert!(app.recovery.is_empty());
    assert!(!app.dirty);
    assert!(app.favorites.is_empty());
    assert!(!settings_path.exists(), "constructor must not write defaults");

    assert_initial_screen(&mut app, &ctx);
    assert!(!settings_path.exists(), "idle frames must not write defaults");

    // The existing settings writer materializes only explicitly changed preferences.
    app.set_theme(theme::Mode::Light, &ctx);
    assert_eq!(fs::read_to_string(&settings_path).unwrap(), "theme=light\n");
    app.switch_workspace(WorkspaceMode::Advanced);
    app.show_library = false;
    app.persist_workspace();
    let before = fs::read_to_string(&settings_path).unwrap();
    assert_eq!(
        before,
        "theme=light\nworkspace_mode=standard\nworkspace_standard=0,1,1\n"
    );
    drop(app);

    // A new app/context must read the persisted choices, not the missing-file defaults.
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let app = NodesApp::new(&cc, None, None);
    assert_eq!(app.theme_mode, theme::Mode::Light);
    assert!(!ctx.style().visuals.dark_mode);
    assert!(app.workspace_mode == WorkspaceMode::Advanced);
    assert_eq!(
        (app.show_library, app.show_workspace, app.show_inspector),
        (false, true, true)
    );
    assert_eq!(app.project.name, "ねじれの花器");
    assert_eq!(fs::read_to_string(&settings_path).unwrap(), before);
    drop(app);
    fs::write(root.join("receipt"), b"passed").unwrap();
}

#[test]
fn clean_profile_initialization() {
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        check_profile(Path::new(&root));
        return;
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nodes-first-run-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&path).unwrap();
    let root = Scratch(path);
    fs::write(root.0.join("fixture-owner"), b"first-run").unwrap();
    let profile = root.0.join("profile 日本語");

    // Only the child sees these variables; parallel tests and real user data
    // are untouched. The child also isolates the app's global navigation state.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(CHILD_ROOT, &root.0)
        .env("LOCALAPPDATA", &profile)
        .env("APPDATA", &profile)
        .env("USERPROFILE", &profile)
        .env("HOME", &profile)
        .env("XDG_DATA_HOME", &profile)
        .env("XDG_CONFIG_HOME", &profile)
        .env("XDG_CACHE_HOME", &profile)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("isolated first-run child did not finish: {result:?}");
            }
        }
    };
    assert!(status.success(), "first-run child failed: {status}");
    // An incorrect --exact filter can exit successfully without running any test.
    assert_eq!(fs::read(root.0.join("receipt")).unwrap(), b"passed");
}
