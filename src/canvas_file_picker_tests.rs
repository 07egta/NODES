//! A foreground file picker retires a captured canvas gesture without a snap or rollback.
use super::*;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
    let mut fixture = Fixture::new();
    let start = fixture.begin_drag();
    fixture.motion(start + egui::vec2(80., 20.));
    fixture.button(start + egui::vec2(100., 30.), false);
    assert_eq!(fixture.position(), [260., 190.]);
    fixture.undo_redo([260., 190.]);
}

#[test]
fn ctrl_o_stops_held_canvas_drag_until_a_new_press() {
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
