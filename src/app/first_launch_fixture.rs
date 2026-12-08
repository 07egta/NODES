//! Normal-launch regression in a separate libtest process per profile and phase.
//! Never change the parent process's environment or use its real settings.

use super::*;
use std::fs::{self, File};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const TEST: &str = "app::first_launch_fixture::clean_profile_startup";
const PHASE: &str = "NODES_FIRST_LAUNCH_FIXTURE_PHASE";
const PROFILE: &str = "NODES_FIRST_LAUNCH_FIXTURE_PROFILE";
const OWNER: &str = "first-launch-fixture-owned";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn settings_in(profile: &Path) -> PathBuf {
    if cfg!(windows) {
        profile.join("NODES/settings.txt")
    } else {
        profile.join("morphlet/settings.txt")
    }
}

fn run_child(profile: &Path, phase: &str) {
    let log_path = profile.join(format!("{phase}.log"));
    let log = File::create(&log_path).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .current_dir(profile)
        .env(PHASE, phase)
        .env(PROFILE, profile)
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log));
    for key in [
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "HOME",
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
    ] {
        command.env(key, profile);
    }
    let mut child = command.spawn().unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "{phase} timed out: {}",
                fs::read_to_string(&log_path).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let log = fs::read_to_string(&log_path).unwrap_or_default();
    assert!(status.success(), "{phase}: {status}\n{log}");
    // A typo in the exact libtest filter can return success with zero tests.
    assert_eq!(
        fs::read_to_string(profile.join(format!("{phase}.receipt"))).unwrap(),
        phase
    );
    println!("{phase}: child completed in {}", profile.display());
}

fn text_position(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(text) if text.galley.text() == label => {
            Some(text.pos + text.galley.size() * 0.5)
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_position(s, label)),
        _ => None,
    }
}

fn label_position(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    output.shapes.iter().find_map(|shape| {
        text_position(&shape.shape, label).filter(|pos| shape.clip_rect.contains(*pos))
    })
}

fn assert_demo(app: &NodesApp) {
    assert_eq!(app.project.name, "ねじれの花器");
    assert_eq!(app.project.graph.nodes.len(), 3);
    let vase = app
        .project
        .graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Vase)
        .unwrap();
    assert_eq!(app.canvas.selected, BTreeSet::from([vase.id]));
    assert_eq!(vase.params["radius"], 32.);
    assert!(app.file_path.is_none());
    assert!(!app.dirty);
    assert!(app.recovery.is_empty());
}

fn check_phase(profile: &Path, phase: &str) {
    assert_eq!(fs::read_to_string(profile.join(OWNER)).unwrap(), OWNER);
    assert_eq!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        profile.canonicalize().unwrap()
    );
    let path = settings_in(profile);
    assert_eq!(ui_polish::settings_path().as_ref(), Some(&path));
    let fresh = phase != "reopen";
    if fresh {
        assert!(!path.try_exists().unwrap());
        assert_eq!(
            path.parent().unwrap().try_exists().unwrap(),
            phase == "existing-parent"
        );
    }
    let expected = "tutorial=done\ntheme=light\nworkspace_mode=standard\n";
    if !fresh {
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // Neither open_file nor screenshot: exercise the normal first-run branch.
    let mut app = NodesApp::new(&cc, None, None);
    assert_demo(&app);
    assert_eq!(app.ui_scale, 1.);
    assert_eq!(ctx.zoom_factor(), 1.);
    assert_eq!(ui_polish::nav_preset(), ui_polish::NavPreset::Standard);
    assert!(ui_polish::hover_labels_enabled());
    assert!(!app.canvas.hide_grid);
    assert!(app.shelf.favorites().is_empty());
    assert!(app.recent.kinds().is_empty());

    let layout = (app.show_library, app.show_workspace, app.show_inspector);
    if fresh {
        assert_eq!(app.theme_mode, theme::Mode::Melt);
        assert_eq!(theme::mode(), theme::Mode::Melt);
        assert!(ctx.style().visuals.dark_mode);
        assert_eq!(ctx.style().visuals.panel_fill, theme::MELT_PANEL);
        assert_eq!(app.workspace_mode, WorkspaceMode::Easy);
        assert_eq!(layout, (false, true, true));
        assert!(!path.try_exists().unwrap(), "constructor wrote defaults");
    } else {
        assert_eq!(app.theme_mode, theme::Mode::Light);
        assert_eq!(theme::mode(), theme::Mode::Light);
        assert!(!ctx.style().visuals.dark_mode);
        assert_eq!(app.workspace_mode, WorkspaceMode::Advanced);
        assert_eq!(layout, (true, true, true));
    }

    let mut frame = eframe::Frame::_new_kittest();
    let mut time = 0.;
    let mut run = |app: &mut NodesApp, events| {
        time += 0.2;
        ctx.run(
            egui::RawInput {
                focused: true,
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| eframe::App::update(app, ctx, &mut frame),
        )
    };
    // Allow the area/font layout and opacity animation to settle.
    let _ = run(&mut app, vec![]);
    let _ = run(&mut app, vec![]);
    let output = run(&mut app, vec![]);
    for label in ["ファイル", "編集", "ヘルプ", "mm / °"] {
        assert!(label_position(&output, label).is_some(), "missing {label}");
    }
    let guide = label_position(&output, "はじめての形づくり");
    if fresh {
        assert!(guide.is_some(), "missing first-run guide");
        assert!(!path.try_exists().unwrap(), "idle frames wrote defaults");
        let later = label_position(&output, "あとで（もう出さない）")
            .expect("existing dismiss button must be visible");
        let _ = run(&mut app, vec![egui::Event::PointerMoved(later)]);
        for pressed in [true, false] {
            let _ = run(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: later,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "tutorial=done\n");
        assert!(label_position(&run(&mut app, vec![]), "はじめての形づくり").is_none());

        // Reuse the existing actions; no substitute settings writer in the fixture.
        app.set_theme(theme::Mode::Light, &ctx);
        app.switch_workspace(WorkspaceMode::Advanced);
        let _ = run(&mut app, vec![]);
    } else {
        assert!(guide.is_none(), "dismissed guide reappeared");
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(!app.dirty);
    assert!(app.toast.as_ref().is_none_or(|(_, error, _)| !error));
    assert!(!path.with_file_name("favorites.json").try_exists().unwrap());
    assert!(!path.with_file_name("recovery.morph").try_exists().unwrap());
    fs::write(profile.join(format!("{phase}.receipt")), phase).unwrap();
}

#[test]
fn clean_profile_startup() {
    if let Ok(phase) = std::env::var(PHASE) {
        assert!(matches!(
            phase.as_str(),
            "missing-parent" | "existing-parent" | "reopen"
        ));
        let profile = PathBuf::from(std::env::var_os(PROFILE).unwrap());
        check_phase(&profile, &phase);
        return;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = Scratch(std::env::temp_dir().join(format!(
        "nodes-first-launch-{}-{nonce}",
        std::process::id()
    )));
    fs::create_dir(&root.0).unwrap();
    for phase in ["missing-parent", "existing-parent"] {
        let profile = root.0.join(format!("{phase} 日本語"));
        fs::create_dir(&profile).unwrap();
        fs::write(profile.join(OWNER), OWNER).unwrap();
        if phase == "existing-parent" {
            fs::create_dir(settings_in(&profile).parent().unwrap()).unwrap();
        }
        run_child(&profile, phase);
        run_child(&profile, "reopen");
    }
}
