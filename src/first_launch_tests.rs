//! Exercise the real desktop constructor and egui frame with a clean profile.
use super::{NodesApp, WorkspaceMode, egui, theme, ui_polish};
use nodes::model::NodeKind;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ROOT_ENV: &str = "NODES_TEST_FIRST_LAUNCH_ROOT";
const PHASE_ENV: &str = "NODES_TEST_FIRST_LAUNCH_PHASE";
const TEST_NAME: &str = "app::first_launch_tests::clean_profile_first_launch";
const SAVED: &str = "theme=light\nworkspace_mode=standard\n";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_phase(root: &Path, phase: &str) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
        .env(ROOT_ENV, root)
        .env(PHASE_ENV, phase)
        .env("LOCALAPPDATA", root)
        .env("XDG_DATA_HOME", root)
        .env("HOME", root)
        .spawn()
        .expect("start isolated test process");
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("poll isolated test") {
            assert!(status.success(), "{phase}: {status}");
            break;
        }
        if started.elapsed() >= Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{phase}: isolated test timed out");
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        fs::read_to_string(root.join(format!("{phase}.receipt"))).unwrap(),
        phase
    );
}

fn has_text(shape: &egui::Shape, expected: &str) -> bool {
    match shape {
        egui::Shape::Text(text) => text.galley.text() == expected,
        egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_text(shape, expected)),
        _ => false,
    }
}

fn assert_initial_frame(app: &mut NodesApp, ctx: &egui::Context) {
    let mut frame = eframe::Frame::_new_kittest();
    let labels = ["ファイル", "編集", "mm / °", "はじめての形づくり"];
    let mut seen = [false; 4];
    // An egui Area may use its first pass for sizing. Observe actual text
    // shapes rather than looking for strings in production source.
    for _ in 0..4 {
        let output = ctx.run(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 720.),
                )),
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, &mut frame),
        );
        for (index, label) in labels.iter().enumerate() {
            seen[index] |= output
                .shapes
                .iter()
                .any(|shape| has_text(&shape.shape, label));
        }
    }
    for (label, found) in labels.into_iter().zip(seen) {
        assert!(found, "missing initial UI text: {label}");
    }
}

fn isolated_phase(root: &Path, phase: &str) {
    assert_eq!(
        fs::read_to_string(root.join("fixture-owner")).unwrap(),
        TEST_NAME
    );
    let expected_dir = if cfg!(target_os = "windows") {
        root.join("NODES")
    } else {
        root.join("morphlet")
    };
    let settings = expected_dir.join("settings.txt");
    assert_eq!(
        ui_polish::settings_path().as_deref(),
        Some(settings.as_path())
    );

    match phase {
        "initial" => assert!(!expected_dir.exists()),
        "reload" => assert_eq!(fs::read_to_string(&settings).unwrap(), SAVED),
        _ => panic!("unknown isolated phase: {phase}"),
    }

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // Normal launch: no existing document, no screenshot-mode shortcuts.
    let mut app = NodesApp::new(&cc, None, None);
    assert_eq!(app.project.name, "ねじれの花器");
    assert_eq!(
        app.project
            .graph
            .nodes
            .iter()
            .map(|node| node.kind)
            .collect::<Vec<_>>(),
        vec![NodeKind::Vase, NodeKind::Twist, NodeKind::Output]
    );
    assert!(app.canvas.fit_requested);
    assert!(app.file_path.is_none());
    assert!(app.recovery.is_empty());
    assert!(!app.dirty);
    assert!(app.favorites.is_empty());
    assert!(app.recent.kinds().is_empty());
    assert_eq!(app.ui_scale, 1.);
    assert!(!app.canvas.hide_grid);

    if phase == "initial" {
        assert_eq!(app.theme_mode, theme::Mode::Melt);
        assert_eq!(theme::mode(), theme::Mode::Melt);
        assert_eq!(ctx.style().visuals.panel_fill, theme::MELT_PANEL);
        assert_eq!(app.workspace_mode, WorkspaceMode::Easy);
        assert_eq!(
            (app.show_library, app.show_workspace, app.show_inspector),
            (false, true, true)
        );
        assert!(!settings.exists());
        assert_initial_frame(&mut app, &ctx);
        // Existing settings are sparse and written on change, not on startup.
        assert!(
            !settings.exists(),
            "idle startup unexpectedly wrote settings"
        );
        app.set_theme(theme::Mode::Melt, &ctx);
        app.switch_workspace(WorkspaceMode::Easy);
        assert!(!settings.exists(), "no-op settings action created a file");
        app.set_theme(theme::Mode::Light, &ctx);
        assert_eq!(fs::read_to_string(&settings).unwrap(), "theme=light\n");
        app.switch_workspace(WorkspaceMode::Advanced);
        assert_eq!(fs::read_to_string(&settings).unwrap(), SAVED);
    } else {
        assert_eq!(app.theme_mode, theme::Mode::Light);
        assert_eq!(theme::mode(), theme::Mode::Light);
        assert_eq!(app.workspace_mode, WorkspaceMode::Advanced);
        assert_eq!(
            (app.show_library, app.show_workspace, app.show_inspector),
            (true, true, true)
        );
        assert_eq!(fs::read_to_string(&settings).unwrap(), SAVED);
    }
    assert!(!app.dirty, "preferences must not dirty the demo document");
    fs::write(root.join(format!("{phase}.receipt")), phase).unwrap();
}

#[test]
fn clean_profile_first_launch() {
    if let Some(root) = std::env::var_os(ROOT_ENV) {
        let phase = std::env::var(PHASE_ENV).expect("isolated phase");
        isolated_phase(&PathBuf::from(root), &phase);
        return;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("nodes-first-launch-{}-{nonce}", std::process::id()));
    // Never reuse or remove a pre-existing profile.
    fs::create_dir(&root).unwrap();
    let root = Scratch(root);
    fs::write(root.0.join("fixture-owner"), TEST_NAME).unwrap();
    run_phase(&root.0, "initial");
    run_phase(&root.0, "reload");
}
