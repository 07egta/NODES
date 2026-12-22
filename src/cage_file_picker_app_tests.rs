//! The actual app route must not commit a captured cage preview behind a picker.
use super::*;
use nodes::subd::{EditOp, edits_text, parse_edits};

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
    path: PathBuf,
    cage: NodeId,
}

impl Fixture {
    fn new(dir: &Path, name: &str) -> Self {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::SubdCylinderCage, [0., 0.]).unwrap();
        let cage = graph.add(NodeKind::SubdCageEdit, [180., 0.]).unwrap();
        graph.connect(source, cage, "cage").unwrap();
        graph.node_mut(cage).unwrap().script = edits_text(&[EditOp::Move {
            verts: vec![0],
            d: [0.25, 0., 0.],
            sym: None,
        }]);
        let path = dir.join(format!("{name}.morph"));
        persistence::save(&path, &Project::new("ケージ編集検証", graph)).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = NodesApp::new_with_recovery_path(
            &cc,
            Some(path.clone()),
            Some(dir.join("unused.png")),
            None,
        );
        app.workspace_mode = WorkspaceMode::Mixed;
        app.keyboard_bindings = Bindings::default();
        app.viewport = Viewport::default().with_view_cube(false);
        app.focus_mode = false;
        app.show_workspace = true;
        app.show_library = false;
        app.show_inspector = false;
        app.preview_mode = 0;
        app.canvas.select_only(cage);
        // Only session setup is seeded: source evaluation and the already-
        // selected handle. Input, picker creation, and commits run via update.
        app.cage_edit.test_select_cage_vertex(cage, source, 0);
        app.edits = EditTracker::new(&app.project);
        app.evaluation = Some(Evaluator::default().evaluate(&app.project.graph, &|| false));
        app.pending_compute = false;
        app.in_flight = None;
        app.result_revision = app.revision;
        let mut fixture = Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            app,
            path,
            cage,
        };
        for _ in 0..4 {
            fixture.draw(vec![], egui::Modifiers::NONE);
        }
        assert!(!fixture.app.stale());
        fixture
    }

    fn draw(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) -> egui::FullOutput {
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 960.),
                )),
                focused: true,
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut self.app, ctx, &mut self.frame),
        )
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

    fn motion(&mut self, p: egui::Pos2, modifiers: egui::Modifiers) {
        self.draw(vec![egui::Event::PointerMoved(p)], modifiers);
    }

    fn ctrl_button(&mut self, p: egui::Pos2, pressed: bool) {
        self.draw(
            vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::CTRL,
            }],
            egui::Modifiers::CTRL,
        );
    }

    fn overlay(&mut self) -> crate::cage_edit::CageOverlay {
        self.app
            .cage_edit
            .overlay(&self.app.project.graph, self.app.evaluation.as_ref())
            .expect("current cage editing session")
    }

    fn begin_drag(&mut self) -> egui::Pos2 {
        let rect = self
            .app
            .viewport
            .test_viewport_rect()
            .expect("painted 3D viewport");
        let p = rect.center() - egui::vec2(48., 10.);
        let q = p + egui::vec2(38., 14.);
        assert!(rect.contains(p) && rect.contains(q));
        self.motion(p, egui::Modifiers::NONE);
        self.ctrl_button(p, true);
        self.motion(q, egui::Modifiers::CTRL);
        let pending = self.overlay();
        assert!(
            pending.moving.contains(&0),
            "real viewport response captured"
        );
        assert!(pending.offset.iter().any(|value| value.abs() > 1e-4));
        q
    }

    fn script(&self) -> &str {
        &self.app.project.graph.node(self.cage).unwrap().script
    }

    fn assert_only_one_fresh_move(&self, original: &str) {
        let baseline = parse_edits(original).unwrap();
        let result = parse_edits(self.script()).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(edits_text(&result[..1]), edits_text(&baseline));
        assert!(matches!(
            &result[1],
            EditOp::Move { verts, d, sym: None }
                if verts.as_slice() == [0] && d.iter().all(|v| v.is_finite())
                    && d.iter().any(|v| v.abs() > 1e-4)
        ));
        assert!(self.app.history.can_undo());
    }
}

fn picker_title(output: &egui::FullOutput) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, clip: egui::Rect) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == "作品を開く" => {
                let p = text.visual_bounding_rect().center();
                clip.contains(p).then_some(p)
            }
            egui::Shape::Vec(items) => items.iter().find_map(|s| find(s, clip)),
            _ => None,
        }
    }
    output
        .shapes
        .iter()
        .find_map(|s| find(&s.shape, s.clip_rect))
}

#[test]
fn modal_picker_cancels_actual_viewport_cage_capture_without_mutating_the_document() {
    // The real app's timed recovery writes after an edit even in screenshot
    // mode. Isolate settings and recovery in a child so this test is safe to
    // run from a developer's normal profile (and safe under parallel libtest).
    const CHILD: &str = "NODES_TEST_CAGE_FILE_PICKER_PROFILE";
    const TEST: &str = "app::cage_file_picker_app_tests::modal_picker_cancels_actual_viewport_cage_capture_without_mutating_the_document";
    let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let scratch = Scratch(
            std::path::absolute(std::env::temp_dir().join(format!(
                "nodes-cage-file-picker-{}-{nonce}",
                std::process::id()
            )))
            .unwrap(),
        );
        std::fs::create_dir(&scratch.0).unwrap();
        std::fs::write(scratch.0.join("fixture.marker"), b"cage-picker").unwrap();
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
            .args(["--exact", TEST, "--nocapture"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("test result: ok. 1 passed;"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    assert!(root.is_absolute());
    assert_eq!(
        std::fs::read(root.join("fixture.marker")).unwrap(),
        b"cage-picker"
    );
    for key in ["XDG_DATA_HOME", "LOCALAPPDATA", "HOME", "USERPROFILE"] {
        assert_eq!(
            std::env::var_os(key).map(PathBuf::from),
            Some(root.join("profile"))
        );
    }
    let dir = root.join("models");
    std::fs::create_dir(&dir).unwrap();

    let mut ordinary = Fixture::new(&dir, "ordinary");
    let original = ordinary.script().to_owned();
    let q = ordinary.begin_drag();
    ordinary.ctrl_button(q, false);
    ordinary.assert_only_one_fresh_move(&original);

    for (release_inside, name) in [(true, "inside"), (false, "after_escape")] {
        let mut f = Fixture::new(&dir, name);
        let old_bytes = std::fs::read(&f.path).unwrap();
        let original = f.script().to_owned();
        let q = f.begin_drag();
        assert_eq!(f.script(), original, "a held cage offset is not committed");
        f.key(egui::Key::O, egui::Modifiers::CTRL);
        let painted = f.draw(vec![], egui::Modifiers::CTRL);
        assert!(f.app.file_picker.is_some());
        let title = picker_title(&painted).expect("painted foreground picker");
        assert!(f.app.viewport.cage_overlay.is_none());
        let cancelled = f.overlay();
        assert!(cancelled.selected.contains(&0));
        assert!(cancelled.moving.is_empty());
        assert_eq!(cancelled.offset, [0.; 3]);

        if release_inside {
            let release = title + egui::vec2(70., 85.);
            f.motion(release, egui::Modifiers::CTRL);
            f.ctrl_button(release, false);
            assert!(f.app.file_picker.is_some());
        }
        f.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(f.app.file_picker.is_none());
        if !release_inside {
            let release = q - egui::vec2(26., 18.);
            f.motion(release, egui::Modifiers::CTRL);
            f.ctrl_button(release, false);
        }
        assert_eq!(f.script(), original);
        assert!(!f.app.history.can_undo(), "no abandoned draft history");
        f.draw(vec![], egui::Modifiers::NONE);
        let next = f.begin_drag();
        f.ctrl_button(next, false);
        f.assert_only_one_fresh_move(&original);
        assert_eq!(std::fs::read(&f.path).unwrap(), old_bytes);
    }
}
