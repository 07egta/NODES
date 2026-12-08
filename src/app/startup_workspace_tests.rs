//! Normal-launch creation readiness, using isolated child profiles.
use super::*;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const CHILD: &str = "app::startup_workspace_tests::startup_workspace_child";
const SCENARIO: &str = "NODES_STARTUP_WORKSPACE_SCENARIO";
const ROOT: &str = "NODES_STARTUP_WORKSPACE_ROOT";

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn startup_workspace_contract() {
    let root = std::env::temp_dir().join(format!(
        "nodes-startup-workspace-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let root = Scratch(root);
    for scenario in ["fresh", "nodes", "mixed", "legacy", "invalid"] {
        let profile = root.0.join(scenario);
        std::fs::create_dir(&profile).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", CHILD, "--ignored", "--nocapture"])
            .env(SCENARIO, scenario)
            .env(ROOT, &profile)
            .env("LOCALAPPDATA", &profile)
            .env("XDG_DATA_HOME", &profile)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success(), "startup scenario {scenario}: {status}");
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("startup scenario {scenario} timed out");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn frame(
    app: &mut NodesApp,
    ctx: &egui::Context,
    frame: &mut eframe::Frame,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600., 900.),
            )),
            events,
            ..Default::default()
        },
        |ctx| eframe::App::update(app, ctx, frame),
    )
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn text_point(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
    match shape {
        egui::Shape::Text(shape) if shape.galley.text() == text => {
            Some(shape.pos + shape.galley.size() * 0.5)
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| text_point(shape, text)),
        _ => None,
    }
}

fn assert_blank(app: &NodesApp) {
    assert!(app.project.graph.nodes.is_empty());
    assert_eq!(app.project.name, "新しい作品");
    assert!(app.file_path.is_none());
    assert!(app.canvas.selected.is_empty());
    assert!(!app.history.can_undo());
    assert!(!app.history.can_redo());
    assert!(!app.dirty);
    assert!(app.recovery.is_empty());
    assert!(app.confirm_action.is_none());
    assert!(app.external_open_failure.is_none());
    assert!(app.file_picker.is_none());
    assert!(!app.template_open);
    assert!(app.viewport.orthographic);
    assert!(app.viewport.show_grid);
    assert!(!app.viewport.auto_rotate);
    assert!(!app.cad_workspace.quad);
    let state = app.viewport.test_cache_state();
    assert!(!state.has_bounds);
    assert_eq!(state.triangles, 0);
    assert_eq!(
        state.camera,
        [-std::f64::consts::PI / 3., 0.48, 140., 0., 0., 0.]
    );
}

#[test]
#[ignore = "isolated child; run startup_workspace_contract"]
fn startup_workspace_child() {
    let scenario = std::env::var(SCENARIO).expect("fixture child only");
    let root = PathBuf::from(std::env::var_os(ROOT).expect("fixture root"));
    let settings = ui_polish::settings_path().expect("isolated settings path");
    assert!(settings.starts_with(&root));
    assert!(!settings.exists());
    let (saved, expected) = match scenario.as_str() {
        "fresh" => (None, WorkspaceMode::Cad),
        "nodes" => (Some("nodes"), WorkspaceMode::Nodes),
        "mixed" => (Some("mixed"), WorkspaceMode::Mixed),
        "legacy" => (Some("professional"), WorkspaceMode::Expert),
        "invalid" => (Some("unknown"), WorkspaceMode::Cad),
        _ => panic!("unknown fixture scenario"),
    };
    if let Some(mode) = saved {
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, format!("workspace_mode={mode}\n")).unwrap();
    }
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, None);
    let mut native = eframe::Frame::_new_kittest();
    assert_eq!(app.workspace_mode, expected);
    assert_eq!((app.show_library, app.show_workspace), expected.panels());
    assert_blank(&app);
    let _ = frame(&mut app, &ctx, &mut native, vec![]);
    let output = frame(&mut app, &ctx, &mut native, vec![]);
    assert_blank(&app);
    for label in ["通常CAD", "ノード", "混合"] {
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| text_point(&shape.shape, label).is_some()),
            "startup mode control missing: {label}"
        );
    }
    if expected.is_cad() {
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| text_point(&shape.shape, "CAD ビュー").is_some())
        );
        // Use the visible empty-state route, not a direct workspace mutation.
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| text_point(&shape.shape, "ノードCADで作成（混合）"))
            .expect("empty CAD creation route");
        let _ = frame(
            &mut app,
            &ctx,
            &mut native,
            vec![egui::Event::PointerMoved(pos)],
        );
        for pressed in [true, false] {
            let _ = frame(
                &mut app,
                &ctx,
                &mut native,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_eq!(app.workspace_mode, WorkspaceMode::Mixed);
        assert_blank(&app);
    }
    let _ = frame(&mut app, &ctx, &mut native, vec![]);
    let _ = frame(
        &mut app,
        &ctx,
        &mut native,
        vec![key(egui::Key::K, egui::Modifiers::COMMAND)],
    );
    assert!(
        app.palette_open,
        "node creation must be reachable immediately"
    );
    let _ = frame(
        &mut app,
        &ctx,
        &mut native,
        vec![egui::Event::Text("box".into())],
    );
    assert_eq!(app.palette_query, "box");
    let _ = frame(
        &mut app,
        &ctx,
        &mut native,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert_eq!(app.project.graph.nodes.len(), 1);
    assert_eq!(app.project.graph.nodes[0].kind, NodeKind::Box);
    assert!(app.dirty);
    assert!(app.history.can_undo());
    // The screenshot launch remains the opt-in demo, without changing normal startup.
    let screenshot = NodesApp::new(&cc, None, Some(root.join("unused.png")));
    assert_eq!(screenshot.workspace_mode, WorkspaceMode::Advanced);
    assert!(!screenshot.project.graph.nodes.is_empty());
    // Native-file launch must use the requested document, not the new blank default.
    let path = root.join("作品 起動.morph");
    persistence::save(&path, &app.project).unwrap();
    let opened = NodesApp::new(&cc, Some(path.clone()), None);
    assert_eq!(opened.file_path.as_deref(), Some(path.as_path()));
    assert_eq!(opened.project.graph.nodes.len(), 1);
    assert_eq!(opened.project.graph.nodes[0].kind, NodeKind::Box);

    let missing = root.join("存在しない作品.morph");
    let failed = NodesApp::new(&cc, Some(missing.clone()), None);
    assert!(failed.external_open_failure.is_some());
    assert!(failed.file_path.is_none());
    assert!(!failed.project.graph.nodes.is_empty());
    assert!(!missing.exists());
}
