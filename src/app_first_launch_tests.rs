//! Fresh profile startup contract. Never change the test runner's environment.
use super::*;
use std::process::Command;
use std::thread;

const PROFILE_ENV: &str = "NODES_TEST_FIRST_LAUNCH_PROFILE";
const TEST_NAME: &str = "app::first_launch_tests::fresh_profile_startup_contract";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings_for(profile: &Path) -> PathBuf {
    if cfg!(target_os = "windows") {
        profile.join("NODES/settings.txt")
    } else {
        profile.join("morphlet/settings.txt")
    }
}

fn label_position(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(text) if text.galley.text() == label => {
            Some(text.pos + text.galley.rect.center().to_vec2())
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| label_position(shape, label)),
        _ => None,
    }
}

fn find_label(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    output
        .shapes
        .iter()
        .find_map(|shape| label_position(&shape.shape, label))
}

fn frame(
    app: &mut NodesApp,
    ctx: &egui::Context,
    native: &mut eframe::Frame,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 900.),
            )),
            events,
            ..Default::default()
        },
        |ctx| eframe::App::update(app, ctx, native),
    )
}

fn check_initial_profile(profile: &Path) {
    let settings = settings_for(profile);
    assert_eq!(ui_polish::settings_path().as_ref(), Some(&settings));
    assert_eq!(std::fs::read_dir(profile).unwrap().count(), 0);

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, None);
    assert_eq!(app.theme_mode, theme::Mode::Melt);
    assert_eq!(theme::mode(), theme::Mode::Melt);
    assert_eq!(ctx.style().visuals.panel_fill, theme::MELT_PANEL);
    assert_eq!(app.ui_scale, 1.);
    assert_eq!(app.workspace_mode, WorkspaceMode::Easy);
    assert_eq!(
        (app.show_library, app.show_workspace, app.show_inspector),
        (false, true, false)
    );
    assert!(!app.canvas.hide_grid);
    assert!(app.file_path.is_none());
    assert!(app.recovery.is_empty());
    assert!(app.toast.active().is_none());
    assert!(!app.dirty);
    let kinds: Vec<_> = app
        .project
        .graph
        .nodes
        .iter()
        .map(|node| node.kind)
        .collect();
    assert_eq!(kinds, [NodeKind::Vase, NodeKind::Twist, NodeKind::Output]);
    let vase = &app.project.graph.nodes[0];
    assert!(app.canvas.selected.contains(&vase.id));
    assert_eq!(vase.params["height"], 104.);
    assert!(!settings.exists());

    let mut native = eframe::Frame::_new_kittest();
    // egui areas can need a layout pass before their text shapes are visible.
    let mut output = frame(&mut app, &ctx, &mut native, vec![]);
    for _ in 0..4 {
        output = frame(&mut app, &ctx, &mut native, vec![]);
    }
    for label in ["はじめての形づくり", "作品例を見る", "mm / °", "診断"] {
        assert!(
            find_label(&output, label).is_some(),
            "first screen missing {label}"
        );
    }
    assert!(
        !settings.exists(),
        "idle first launch must not write defaults"
    );
    assert!(!app.dirty);

    // Use the existing first-run dismissal, not a new onboarding or reset API.
    let at = find_label(&output, "あとで（もう出さない）").unwrap();
    frame(
        &mut app,
        &ctx,
        &mut native,
        vec![egui::Event::PointerMoved(at)],
    );
    for pressed in [true, false] {
        frame(
            &mut app,
            &ctx,
            &mut native,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    let snapshot = ui_polish::SettingsSnapshot::load();
    assert_eq!(snapshot.get("tutorial").as_deref(), Some("done"));
    assert!(settings.is_file());
    assert_eq!(snapshot.get("theme"), None);

    // The normal workspace action writes another key without losing dismissal.
    app.switch_workspace(WorkspaceMode::Advanced);
    let snapshot = ui_polish::SettingsSnapshot::load();
    assert_eq!(snapshot.get("workspace_mode").as_deref(), Some("standard"));
    assert_eq!(snapshot.get("tutorial").as_deref(), Some("done"));
    drop(app);

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut reopened = NodesApp::new(&cc, None, None);
    assert_eq!(reopened.theme_mode, theme::Mode::Melt);
    assert_eq!(reopened.workspace_mode, WorkspaceMode::Advanced);
    let mut native = eframe::Frame::_new_kittest();
    let mut output = frame(&mut reopened, &ctx, &mut native, vec![]);
    for _ in 0..4 {
        output = frame(&mut reopened, &ctx, &mut native, vec![]);
    }
    assert!(find_label(&output, "はじめての形づくり").is_none());
    assert!(find_label(&output, "mm / °").is_some());
    assert!(!reopened.dirty);
}

#[test]
fn fresh_profile_startup_contract() {
    if let Some(profile) = std::env::var_os(PROFILE_ENV) {
        check_initial_profile(Path::new(&profile));
        return;
    }

    // A child process owns the isolated environment. Other tests (and the
    // developer's real LOCALAPPDATA/HOME) cannot be affected by this fixture.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // The clock alone is too coarse on Windows: parallel tests can read the same tick.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = format!(
        "{nonce}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let root = Scratch(
        std::env::temp_dir().join(format!("nodes-first-launch-{}-{nonce}", std::process::id())),
    );
    std::fs::create_dir(&root.0).unwrap();
    let profile = root.0.join("profile");
    std::fs::create_dir(&profile).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST_NAME, "--nocapture"])
        .current_dir(&root.0)
        .env(PROFILE_ENV, &profile)
        .env("LOCALAPPDATA", &profile)
        .env("XDG_DATA_HOME", &profile)
        .env("HOME", &profile)
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("first-launch fixture exceeded 90 seconds");
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "first-launch child failed: {status}");
    // Also reject a false success from a misspelled --exact filter (zero tests).
    let saved = std::fs::read_to_string(settings_for(&profile)).unwrap();
    assert!(saved.lines().any(|line| line == "tutorial=done"));
    assert!(saved.lines().any(|line| line == "workspace_mode=standard"));
}
