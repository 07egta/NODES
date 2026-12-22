//! Press/move/release on the real Shelf through NodesApp::update.
use super::*;

const CHILD: &str = "NODES_TEST_SHELF_FILE_PICKER_HOME";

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
    source: PathBuf,
}

impl Fixture {
    fn new(root: &Path, label: &str) -> Self {
        let source = root.join(format!("{label}.morph"));
        let mut project = Project::new("棚の操作", Graph::default());
        project.pan = [0., 0.];
        project.zoom = 1.;
        persistence::save(&source, &project).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new_with_recovery_path(
            &cc,
            Some(source.clone()),
            Some(root.join("unused.png")),
            None,
        );
        app.workspace_mode = WorkspaceMode::Mixed;
        app.focus_mode = false;
        app.show_workspace = false;
        app.show_library = false;
        app.canvas = GraphCanvas::default();
        app.shelf = crate::node_shelf::Shelf::new(
            vec![NodeKind::Number],
            &ui_polish::SettingsSnapshot::load(),
        );
        app.shelf.set_recommendations(false);
        Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            app,
            source,
        }
    }

    fn draw(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) -> egui::FullOutput {
        self.ctx.run(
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
        )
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

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> egui::FullOutput {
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
        )
    }

    fn begin_shelf_drag(&mut self) {
        for _ in 0..4 {
            self.draw(vec![], egui::Modifiers::NONE);
        }
        let frame = self.draw(vec![], egui::Modifiers::NONE);
        let label = saw_label(&frame, NodeKind::Number.spec().label, Some(10.5))
            .expect("the painted Number shelf card, not its category tab");
        let origin = label - egui::vec2(0., 13.);
        self.motion(origin);
        self.button(origin, true);
        self.motion(origin + egui::vec2(0., 35.));
        assert!(self.app.project.graph.nodes.is_empty());
    }

    fn new_drop_and_undo(&mut self) {
        self.begin_shelf_drag();
        let target = self.app.canvas.last_rect.unwrap().center();
        self.motion(target);
        self.button(target, false);
        let [added] = self.app.project.graph.nodes.as_slice() else {
            panic!("one ordinary shelf drag should place exactly one node");
        };
        assert_eq!(added.kind, NodeKind::Number);
        assert_eq!(
            self.app.canvas.selected.iter().copied().collect::<Vec<_>>(),
            vec![added.id]
        );
        self.key(egui::Key::Z, egui::Modifiers::COMMAND);
        assert!(self.app.project.graph.nodes.is_empty());
        assert!(!self.app.history.can_undo(), "exactly one accepted drop");
    }
}

fn saw_label(frame: &egui::FullOutput, label: &str, size: Option<f32>) -> Option<egui::Pos2> {
    fn walk(
        shape: &egui::Shape,
        clip: egui::Rect,
        label: &str,
        size: Option<f32>,
    ) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t)
                if t.galley.text() == label
                    && size.is_none_or(|n| {
                        t.galley
                            .job
                            .sections
                            .first()
                            .is_some_and(|section| section.format.font_id.size == n)
                    }) =>
            {
                let p = t.visual_bounding_rect().center();
                clip.contains(p).then_some(p)
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, clip, label, size)),
            _ => None,
        }
    }
    frame
        .shapes
        .iter()
        .find_map(|s| walk(&s.shape, s.clip_rect, label, size))
}

#[test]
fn captured_shelf_drop_respects_picker_and_a_fresh_press() {
    // The real add_node_at writes recent-node frequency. Keep that write and
    // all preference reads in a subprocess with an isolated data directory.
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let scratch = Scratch(
            std::env::temp_dir().join(format!("nodes-shelf-picker-{}-{nonce}", std::process::id())),
        );
        std::fs::create_dir(&scratch.0).unwrap();
        std::fs::write(scratch.0.join("fixture.marker"), b"shelf").unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, &scratch.0)
            .env("XDG_DATA_HOME", &scratch.0)
            .env("LOCALAPPDATA", &scratch.0)
            .env("HOME", &scratch.0)
            .args(["--exact", "app::shelf_file_picker_tests::captured_shelf_drop_respects_picker_and_a_fresh_press", "--nocapture"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    assert_eq!(
        std::fs::read(root.join("fixture.marker")).unwrap(),
        b"shelf"
    );

    Fixture::new(&root, "ordinary").new_drop_and_undo();
    for (release_in_picker, label) in [(true, "inside"), (false, "after_escape")] {
        let mut f = Fixture::new(&root, label);
        let original = std::fs::read(&f.source).unwrap();
        f.begin_shelf_drag();
        f.key(egui::Key::O, egui::Modifiers::COMMAND);
        assert!(f.app.file_picker.is_some());
        let now = f.draw(vec![], egui::Modifiers::NONE);
        let title = saw_label(&now, "作品を開く", None).expect("foreground FilePicker");
        let target = title + egui::vec2(70., 85.);
        assert!(f.app.canvas.last_rect.unwrap().contains(target));
        if release_in_picker {
            f.motion(target);
            f.button(target, false);
            assert!(
                f.app.file_picker.is_some(),
                "the release did not select a path"
            );
        }
        f.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(f.app.file_picker.is_none());
        if !release_in_picker {
            f.motion(target);
            f.button(target, false);
        }
        assert!(f.app.project.graph.nodes.is_empty());
        assert!(f.app.canvas.selected.is_empty());
        assert!(!f.app.history.can_undo());
        f.new_drop_and_undo();
        assert_eq!(std::fs::read(&f.source).unwrap(), original);
    }
}
