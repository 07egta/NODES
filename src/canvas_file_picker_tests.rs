//! A foreground file picker retires a captured canvas gesture without a snap or rollback.
use super::*;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Both app-level gestures can mark the project dirty and start timed recovery.
/// Run the real UI update in an isolated profile rather than writing the test
/// graph into a developer's normal recovery directory.
fn enter_isolated_canvas_fixture(test_name: &str) -> bool {
    const CHILD: &str = "NODES_TEST_CANVAS_FILE_PICKER_PROFILE";
    if let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) {
        assert!(root.is_absolute());
        assert_eq!(
            std::fs::read(root.join("fixture.marker")).unwrap(),
            test_name.as_bytes()
        );
        for key in ["XDG_DATA_HOME", "LOCALAPPDATA", "HOME", "USERPROFILE"] {
            assert_eq!(
                std::env::var_os(key).map(PathBuf::from),
                Some(root.join("profile"))
            );
        }
        return true;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = Scratch(
        std::path::absolute(std::env::temp_dir().join(format!(
            "nodes-canvas-picker-profile-{}-{nonce}",
            std::process::id()
        )))
        .unwrap(),
    );
    std::fs::create_dir(&scratch.0).unwrap();
    std::fs::write(scratch.0.join("fixture.marker"), test_name.as_bytes()).unwrap();
    let profile = scratch.0.join("profile");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    for key in [
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "LOCALAPPDATA",
        "APPDATA",
        "HOME",
        "USERPROFILE",
    ] {
        child.env(key, &profile);
    }
    let output = child
        .env(CHILD, &scratch.0)
        .args(["--exact", test_name, "--nocapture"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

struct Fixture {
    ctx: egui::Context,
    frame: eframe::Frame,
    app: NodesApp,
    node: NodeId,
    source: PathBuf,
    _scratch: Scratch,
}

impl Fixture {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = Scratch(std::env::temp_dir().join(format!(
            "nodes-canvas-file-picker-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir(&dir.0).unwrap();
        let source = dir.0.join("元のグラフ.morph");
        let mut graph = Graph::default();
        let node = graph.add(NodeKind::Reroute, [160., 160.]).unwrap();
        let mut project = Project::new("編集中の作品", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        persistence::save(&source, &project).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new_with_recovery_path(
            &cc,
            Some(source.clone()),
            Some(dir.0.join("not-rendered.png")),
            None,
        );
        app.workspace_mode = WorkspaceMode::Mixed;
        app.show_workspace = false;
        app.show_library = false;
        app.canvas = GraphCanvas::default();
        app.canvas.snap = false;
        Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            app,
            node,
            source,
            _scratch: dir,
        }
    }

    fn draw(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
        let _ = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 900.),
                )),
                focused: true,
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut self.app, ctx, &mut self.frame),
        );
    }

    fn motion(&mut self, p: egui::Pos2) {
        self.draw(vec![egui::Event::PointerMoved(p)], egui::Modifiers::NONE);
    }

    fn button(&mut self, pos: egui::Pos2, pressed: bool) {
        self.draw(
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
            egui::Modifiers::NONE,
        );
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.draw(
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .collect(),
            modifiers,
        );
    }

    fn position(&self) -> [f32; 2] {
        self.app.project.graph.node(self.node).unwrap().position
    }

    fn begin_drag(&mut self) -> egui::Pos2 {
        self.draw(vec![], egui::Modifiers::NONE);
        let start = self.app.canvas.last_rect.unwrap().min + egui::vec2(177., 173.);
        self.motion(start);
        self.button(start, true);
        self.motion(start + egui::vec2(36., 0.));
        assert_eq!(
            self.position(),
            [196., 160.],
            "actual node drag was captured"
        );
        start
    }

    fn undo_redo(&mut self, endpoint: [f32; 2]) {
        self.draw(vec![], egui::Modifiers::NONE);
        self.key(egui::Key::Z, egui::Modifiers::COMMAND);
        assert_eq!(self.position(), [160., 160.]);
        assert!(!self.app.history.can_undo(), "one drag, one undo step");
        self.key(egui::Key::Y, egui::Modifiers::COMMAND);
        assert_eq!(self.position(), endpoint);
    }
}

#[test]
fn ordinary_drag_still_takes_release_and_has_one_undo_step() {
    if !enter_isolated_canvas_fixture(
        "app::canvas_file_picker_tests::ordinary_drag_still_takes_release_and_has_one_undo_step",
    ) {
        return;
    }
    let mut fixture = Fixture::new();
    let start = fixture.begin_drag();
    fixture.motion(start + egui::vec2(80., 20.));
    fixture.button(start + egui::vec2(100., 30.), false);
    assert_eq!(fixture.position(), [260., 190.]);
    fixture.undo_redo([260., 190.]);
}

#[test]
fn ctrl_o_stops_held_canvas_drag_until_a_new_press() {
    if !enter_isolated_canvas_fixture(
        "app::canvas_file_picker_tests::ctrl_o_stops_held_canvas_drag_until_a_new_press",
    ) {
        return;
    }
    for release_in_picker in [false, true] {
        let mut fixture = Fixture::new();
        let on_disk = std::fs::read(&fixture.source).unwrap();
        let start = fixture.begin_drag();
        let before = fixture.position();
        fixture.key(egui::Key::O, egui::Modifiers::COMMAND);
        assert!(fixture.app.file_picker.is_some());
        let within_picker = start + egui::vec2(320., 160.);
        fixture.motion(within_picker);
        assert_eq!(fixture.position(), before);
        if release_in_picker {
            fixture.button(within_picker + egui::vec2(20., 0.), false);
            assert_eq!(fixture.position(), before);
        }
        fixture.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(fixture.app.file_picker.is_none());
        if !release_in_picker {
            fixture.motion(within_picker + egui::vec2(60., 30.));
            fixture.button(within_picker + egui::vec2(70., 40.), false);
            assert_eq!(fixture.position(), before);
        }
        fixture.undo_redo(before);

        let fresh_start = start + egui::vec2(36., 0.);
        fixture.motion(fresh_start);
        fixture.button(fresh_start, true);
        fixture.motion(fresh_start + egui::vec2(22., 9.));
        fixture.button(fresh_start + egui::vec2(30., 10.), false);
        assert_eq!(fixture.position(), [226., 170.]);
        assert_eq!(std::fs::read(&fixture.source).unwrap(), on_disk);
    }
}
