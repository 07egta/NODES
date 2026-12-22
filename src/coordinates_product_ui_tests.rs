use super::*;

fn frame(
    app: &mut NodesApp,
    ctx: &egui::Context,
    framework: &mut eframe::Frame,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 820.),
            )),
            events,
            ..Default::default()
        },
        |ctx| eframe::App::update(app, ctx, framework),
    )
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        modifiers,
        pressed: true,
        repeat: false,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    IdExhaustion,
    Enter,
    LateDialog,
    Mouse,
    EscapeThenEnter,
    DropThenEnter,
    CloseThenEnter,
}
fn label_center(s: &egui::Shape) -> Option<egui::Pos2> {
    match s {
        egui::Shape::Text(t) if t.galley.text() == "X・Y・Z 座標を取り出す" => {
            Some(t.pos + t.galley.size() * 0.5)
        }
        egui::Shape::Vec(v) => v.iter().find_map(label_center),
        _ => None,
    }
}
struct Scratch(PathBuf);

impl Scratch {
    fn create(parent: &std::path::Path, stem: &str) -> std::io::Result<Self> {
        for suffix in 0..64 {
            let path = parent.join(format!("{stem}-{suffix}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "all XYZ test scratch directory names are occupied",
        ))
    }

    fn fresh() -> std::io::Result<Self> {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::create(
            &std::env::temp_dir(),
            &format!("nodes-xyz-{}-{nonce}-{serial}", std::process::id()),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn xyz_test_scratch_does_not_reuse_an_occupied_directory() {
    let parent = Scratch::fresh().unwrap();
    let existing = Scratch::create(&parent.0, "same-tick").unwrap();
    let marker = existing.0.join("keep");
    std::fs::write(&marker, b"first test").unwrap();

    let next = Scratch::create(&parent.0, "same-tick").unwrap();
    assert_ne!(existing.0, next.0);
    let next_path = next.0.clone();
    drop(next);

    assert!(!next_path.exists());
    assert_eq!(std::fs::read(&marker).unwrap(), b"first test".to_vec());
}

fn check(action: Action) {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [300., 50.]).unwrap();
    graph.node_mut(point).unwrap().name = "穴の中心".into();
    if action == Action::IdExhaustion {
        // Leave exactly two valid additions; a third would overflow next_id.
        graph.next_id = NodeId::MAX - 2;
        let mut control = graph.clone();
        for _ in 0..2 {
            control.add(NodeKind::PointComponent, [0., 0.]).unwrap();
        }
        assert!(control.add(NodeKind::PointComponent, [0., 0.]).is_err());
    }
    let work = Scratch::fresh().unwrap();
    let project = work.0.join("xyz.morph");
    persistence::save(&project, &Project::new("座標の作品", graph.clone())).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, Some(project), Some(work.0.join("unused.png")));
    let mut shell = eframe::Frame::_new_kittest();
    frame(&mut app, &ctx, &mut shell, vec![]);
    frame(
        &mut app,
        &ctx,
        &mut shell,
        vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
    );
    frame(
        &mut app,
        &ctx,
        &mut shell,
        vec![egui::Event::Text("穴の中心".into())],
    );
    assert_eq!(app.canvas.selected, BTreeSet::from([point]));
    frame(
        &mut app,
        &ctx,
        &mut shell,
        vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
    );
    frame(
        &mut app,
        &ctx,
        &mut shell,
        vec![key(egui::Key::F10, egui::Modifiers::SHIFT)],
    );
    // egui can defer first paint to its next pass, but focus and open state
    // already exist. Accept Enter on the very next real input frame.
    assert!(
        egui::Popup::is_any_open(&ctx),
        "the output menu did not open"
    );
    if matches!(action, Action::DropThenEnter | Action::CloseThenEnter) {
        let mut replacement = Graph::default();
        let replacement_id = replacement.add(NodeKind::Number, [20., 50.]).unwrap();
        replacement.node_mut(replacement_id).unwrap().name = "交換作品".into();
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 820.),
            )),
            events: vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            ..Default::default()
        };
        if action == Action::DropThenEnter {
            let path = work.0.join("replacement.morph");
            persistence::save(&path, &Project::new("交換作品", replacement.clone())).unwrap();
            raw.dropped_files.push(egui::DroppedFile {
                path: Some(path),
                ..Default::default()
            });
        } else {
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        let _ = ctx.run(raw, |ctx| eframe::App::update(&mut app, ctx, &mut shell));
        assert_eq!(
            app.project.graph,
            if action == Action::DropThenEnter {
                replacement
            } else {
                graph
            }
        );
        assert!(!app.dirty && !app.history.can_undo());
        return;
    }
    if action == Action::LateDialog {
        app.shortcuts_open = true;
    }
    if action == Action::Mouse {
        let painted = frame(&mut app, &ctx, &mut shell, vec![]);
        let at = painted
            .shapes
            .iter()
            .find_map(|p| label_center(&p.shape))
            .expect("XYZ action is visible");
        frame(
            &mut app,
            &ctx,
            &mut shell,
            vec![egui::Event::PointerMoved(at)],
        );
        for pressed in [true, false] {
            frame(
                &mut app,
                &ctx,
                &mut shell,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            if pressed {
                assert!(
                    egui::Popup::is_any_open(&ctx),
                    "click press must not dismiss its own menu"
                );
            }
        }
    } else {
        let mut events = vec![];
        if action == Action::EscapeThenEnter {
            events.push(key(egui::Key::Escape, egui::Modifiers::NONE));
        }
        events.push(key(egui::Key::Enter, egui::Modifiers::NONE));
        frame(&mut app, &ctx, &mut shell, events);
    }
    if matches!(action, Action::LateDialog | Action::EscapeThenEnter) {
        assert_eq!(app.project.graph, graph);
        assert!(!app.dirty);
        return;
    }
    if action == Action::IdExhaustion {
        assert_eq!(
            serde_json::to_vec(&app.project.graph).unwrap(),
            serde_json::to_vec(&graph).unwrap()
        );
        assert!(!app.dirty && !app.history.can_undo());
        return;
    }
    assert_eq!(app.project.graph.nodes.len(), 5);
    assert!(app.dirty);
    for axis in 0..3 {
        let n = app.project.graph.node(axis + 2).unwrap();
        assert_eq!(n.kind, NodeKind::PointComponent);
        assert_eq!(n.params["axis"], axis as f64);
        assert_eq!(n.inputs["point"], point);
    }
    if action == Action::Enter {
        // This fixture selects a point near the usual centre. Without revealing
        // the new cards their outputs extend into the 3D-panel side of the split.
        let _ = frame(&mut app, &ctx, &mut shell, vec![]);
        app.canvas
            .assert_coordinates_in_view(&app.project, [point, 2, 3, 4]);
    }
    let next = app.project.graph.clone();
    app.undo(&ctx);
    assert_eq!(app.project.graph, graph);
    app.redo(&ctx);
    assert_eq!(app.project.graph, next);
}

#[test]
fn find_then_keyboard_xyz_is_one_real_app_edit() {
    check(Action::Enter);
}

#[test]
fn late_other_dialog_prevents_keyboard_xyz() {
    check(Action::LateDialog);
}

#[test]
fn pointer_click_works_after_shortcut_opened_popup() {
    check(Action::Mouse);
}
#[test]
fn escape_in_enter_batch_keeps_original_graph() {
    check(Action::EscapeThenEnter);
}

#[test]
fn replacement_drop_in_enter_frame_leaves_new_document_unchanged() {
    check(Action::DropThenEnter);
}
#[test]
fn close_request_in_enter_frame_leaves_document_clean() {
    check(Action::CloseThenEnter);
}

#[test]
fn xyz_id_exhaustion_keeps_graph_bytes_and_undo_unchanged() {
    check(Action::IdExhaustion);
}
