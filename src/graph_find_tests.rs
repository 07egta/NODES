//! In-work Ctrl+F regression fixtures. No palette or coordinate implementation changes.
use super::*;

const DUPLICATE_NAME: &str = "積層試験カナ";
const MISS: &str = "存在しない語ゼロ";

fn graph_fixture() -> (Graph, [NodeId; 3]) {
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Number, [3000., -1800.]).unwrap();
    let second = graph.add(NodeKind::Number, [-5000., 2600.]).unwrap();
    let relay = graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    for id in [first, second] {
        graph.node_mut(id).unwrap().name = DUPLICATE_NAME.into();
    }
    graph.node_mut(relay).unwrap().name = "独立表示名".into();
    graph.connect(second, relay, "value").unwrap();
    (graph, [first, second, relay])
}

#[test]
fn existing_nodes_match_names_and_kinds_without_collapsing_duplicate_ids() {
    let (graph, [first, second, relay]) = graph_fixture();
    let before = graph.clone();
    for query in ["積層試験", " 積層試験かな　", DUPLICATE_NAME] {
        assert_eq!(
            ui_polish::find_in_graph(&graph, query),
            vec![first, second],
            "query: {query}"
        );
    }
    for query in ["リルート点", "中継", "ＲＥＲＯＵＴＥ"] {
        assert_eq!(
            ui_polish::find_in_graph(&graph, query),
            vec![relay],
            "query: {query}"
        );
    }
    for query in ["", "　 ", MISS, "twist"] {
        assert!(ui_polish::find_in_graph(&graph, query).is_empty());
    }
    assert!(ui_polish::find_in_graph(&Graph::default(), DUPLICATE_NAME).is_empty());
    assert_eq!(graph, before);
}

#[test]
fn two_hundred_nodes_preserve_graph_order_and_live_names() {
    let mut graph = Graph::default();
    let ids: Vec<_> = (0..200)
        .map(|i| {
            let id = graph.add(NodeKind::Number, [i as f32 * 300., 0.]).unwrap();
            graph.node_mut(id).unwrap().name = format!("試験番号{i}");
            id
        })
        .collect();
    for id in [ids[199], ids[17]] {
        graph.node_mut(id).unwrap().name = DUPLICATE_NAME.into();
    }
    assert_eq!(
        ui_polish::find_in_graph(&graph, DUPLICATE_NAME),
        vec![ids[17], ids[199]]
    );
    graph.node_mut(ids[17]).unwrap().name = "改名後".into();
    assert_eq!(
        ui_polish::find_in_graph(&graph, DUPLICATE_NAME),
        vec![ids[199]]
    );
    assert_eq!(ui_polish::find_in_graph(&graph, "改名後"), vec![ids[17]]);
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers,
            pressed,
            repeat: false,
        })
        .collect()
}

fn input(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1200., 800.),
        )),
        focused: true,
        events,
        ..Default::default()
    }
}

fn has_label(output: &egui::FullOutput, label: &str) -> bool {
    fn has(shape: &egui::Shape, label: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text() == label,
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has(shape, label)),
            _ => false,
        }
    }
    output.shapes.iter().any(|shape| has(&shape.shape, label))
}

struct FindFixture {
    ctx: egui::Context,
    canvas_ctx: egui::Context,
    app: NodesApp,
    ids: [NodeId; 3],
    before: Graph,
}

impl FindFixture {
    fn new() -> Self {
        let (graph, ids) = graph_fixture();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // As in the existing preview fixtures: suppress recovery loading, and
        // never run the full app update or any autosave/screenshot path.
        let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused-graph-find.png")));
        app.project = Project::new("graph find fixture", graph.clone());
        app.project.pan = [0., 0.];
        app.project.zoom = 1.;
        app.canvas.fit_requested = false;
        app.canvas.fit_selection_requested = false;
        app.canvas.select_only(ids[2]);
        app.focus_mode = true;
        app.show_workspace = false;
        Self {
            ctx,
            canvas_ctx: egui::Context::default(),
            app,
            ids,
            before: graph,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.ctx.run(input(events), |ctx| {
            self.app.find_window(ctx);
        })
    }

    fn open(&mut self) {
        let _ = self
            .ctx
            .run(input(key(egui::Key::F, egui::Modifiers::COMMAND)), |ctx| {
                self.app.keyboard(ctx);
                self.app.find_window(ctx);
            });
        // Give the window its normal first-layout/focus pass before editing.
        self.frame(vec![]);
        self.frame(vec![]);
        assert!(self.app.find_open);
        assert!(self.ctx.wants_keyboard_input());
        assert!(!self.app.palette_open);
        assert!(!self.app.command_palette.open);
        assert_eq!(self.app.project.graph, self.before);
    }

    fn replace_query(&mut self, text: &str) -> egui::FullOutput {
        let mut events = key(egui::Key::A, egui::Modifiers::COMMAND);
        if text.is_empty() {
            events.extend(key(egui::Key::Backspace, egui::Modifiers::NONE));
        } else {
            events.push(egui::Event::Paste(text.into()));
        }
        let output = self.frame(events);
        assert_eq!(self.app.find_query, text);
        output
    }

    fn assert_target_and_frame_canvas(&mut self, id: NodeId) {
        assert_eq!(self.app.canvas.selected, BTreeSet::from([id]));
        assert!(self.app.canvas.fit_selection_requested);
        assert!(!self.app.focus_mode);
        assert!(self.app.show_workspace);
        let _ = self.canvas_ctx.run(input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.app.canvas.show(ui, &mut self.app.project, None, false);
            });
        });
        assert!(!self.app.canvas.fit_selection_requested);
        let rect = self.app.canvas.last_rect.unwrap();
        let project = &self.app.project;
        let position = project.graph.node(id).unwrap().position;
        let screen = rect.min
            + egui::vec2(
                position[0] * project.zoom + project.pan[0],
                position[1] * project.zoom + project.pan[1],
            );
        assert!(project.zoom.is_finite() && project.zoom > 0.);
        assert!(rect.shrink(10.).contains(screen));
        assert_eq!(self.app.canvas.selected, BTreeSet::from([id]));
        assert_eq!(project.graph, self.before);
        assert!(!self.app.dirty);
        assert!(!self.app.palette_open);
        assert!(!self.app.command_palette.open);
    }
}

#[test]
fn ctrl_f_cycles_distinct_same_name_targets_and_frames_each_selection() {
    let mut fixture = FindFixture::new();
    let [first, second, relay] = fixture.ids;
    fixture.open();
    let output = fixture.replace_query("積層試験かな");
    assert!(has_label(&output, "2 件 · 1 / 2"));
    fixture.assert_target_and_frame_canvas(first);
    let first_pan = fixture.app.project.pan;

    for (press, modifiers, expected, label) in [
        (
            egui::Key::Enter,
            egui::Modifiers::NONE,
            second,
            "2 件 · 2 / 2",
        ),
        (
            egui::Key::ArrowDown,
            egui::Modifiers::NONE,
            first,
            "2 件 · 1 / 2",
        ),
        (
            egui::Key::Enter,
            egui::Modifiers::SHIFT,
            second,
            "2 件 · 2 / 2",
        ),
        (
            egui::Key::ArrowUp,
            egui::Modifiers::NONE,
            first,
            "2 件 · 1 / 2",
        ),
    ] {
        let output = fixture.frame(key(press, modifiers));
        assert!(has_label(&output, label));
        fixture.assert_target_and_frame_canvas(expected);
        if expected == second {
            assert_ne!(fixture.app.project.pan, first_pan);
        }
    }

    let output = fixture.replace_query("ＲＥＲＯＵＴＥ");
    assert!(has_label(&output, "1 件 · 1 / 1"));
    fixture.assert_target_and_frame_canvas(relay);
}

#[test]
fn no_matches_and_clear_do_not_move_or_mutate_the_current_work() {
    let mut fixture = FindFixture::new();
    let [first, _, _] = fixture.ids;
    fixture.open();
    fixture.replace_query(DUPLICATE_NAME);
    fixture.assert_target_and_frame_canvas(first);
    let view = (fixture.app.project.pan, fixture.app.project.zoom);

    let output = fixture.replace_query(MISS);
    assert!(has_label(&output, "一致するノードはありません。"));
    for press in [egui::Key::Enter, egui::Key::ArrowDown, egui::Key::ArrowUp] {
        let output = fixture.frame(key(press, egui::Modifiers::NONE));
        assert!(has_label(&output, "一致するノードはありません。"));
        assert!(!fixture.app.canvas.fit_selection_requested);
        assert_eq!(fixture.app.canvas.selected, BTreeSet::from([first]));
    }

    let output = fixture.replace_query("");
    assert!(has_label(
        &output,
        "Enter で次へ · Shift+Enter で前へ · Esc で閉じる"
    ));
    assert!(!fixture.app.canvas.fit_selection_requested);
    fixture.frame(key(egui::Key::Escape, egui::Modifiers::NONE));
    assert!(!fixture.app.find_open);
    assert_eq!(fixture.app.canvas.selected, BTreeSet::from([first]));
    assert_eq!((fixture.app.project.pan, fixture.app.project.zoom), view);
    assert_eq!(fixture.app.project.graph, fixture.before);
    assert!(!fixture.app.dirty);
    assert!(!fixture.app.palette_open);
    assert!(!fixture.app.command_palette.open);
}

fn with_foreground_picker_fixture(
    run: impl FnOnce(&egui::Context, &mut eframe::Frame, &mut NodesApp, &Path, [NodeId; 3]),
) {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Scratch(
        std::env::temp_dir().join(format!("nodes-find-modal-{}-{nonce}", std::process::id())),
    );
    std::fs::create_dir(&dir.0).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new_with_recovery_path(&cc, None, Some(dir.0.join("unused.png")), None);
    let (graph, ids) = graph_fixture();
    app.project = Project::new("作品内検索と保存", graph);
    app.edits = EditTracker::new(&app.project);
    app.canvas.select_only(ids[0]);
    app.find_open = true;
    app.find_focus = true;
    app.find_query = DUPLICATE_NAME.into();
    let mut frame = eframe::Frame::_new_kittest();
    app_frame(&ctx, &mut frame, &mut app, vec![]);
    run(&ctx, &mut frame, &mut app, &dir.0, ids);
}

fn app_frame(
    ctx: &egui::Context,
    frame: &mut eframe::Frame,
    app: &mut NodesApp,
    events: Vec<egui::Event>,
) {
    let _ = ctx.run(input(events), |ctx| eframe::App::update(app, ctx, frame));
}

#[test]
fn foreground_save_as_receives_enter_without_moving_find_selection() {
    with_foreground_picker_fixture(|ctx, frame, app, dir, [first, second, _]| {
        let graph = app.project.graph.clone();
        let filename = "別名の作品.morph";
        app.file_picker = Some(FilePicker::new(
            FileTask::Save,
            dir.to_owned(),
            filename.into(),
        ));
        app_frame(ctx, frame, app, vec![]);
        app_frame(
            ctx,
            frame,
            app,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        );

        assert!(
            app.file_picker.is_none(),
            "foreground choice must be accepted"
        );
        assert_eq!(app.file_path.as_deref(), Some(dir.join(filename).as_path()));
        assert_eq!(persistence::load(&dir.join(filename)).unwrap().graph, graph);
        assert!(app.find_open);
        assert_eq!(app.find_query, DUPLICATE_NAME);
        assert_eq!(app.find_cursor, 0);
        assert_eq!(app.canvas.selected, BTreeSet::from([first]));

        app_frame(ctx, frame, app, vec![]);
        app_frame(
            ctx,
            frame,
            app,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        );
        assert_eq!(app.canvas.selected, BTreeSet::from([second]));
        assert_eq!(app.project.graph, graph);
    });
}

#[test]
fn foreground_escape_closes_picker_before_find_and_drops_stale_ime_preedit() {
    with_foreground_picker_fixture(|ctx, frame, app, dir, [first, second, _]| {
        app_frame(
            ctx,
            frame,
            app,
            vec![egui::Event::Ime(egui::ImeEvent::Preedit("変換途中".into()))],
        );
        assert!(app.find_ime);
        assert_eq!(app.find_query, DUPLICATE_NAME);

        let filename = "取り消す作品.morph";
        app.file_picker = Some(FilePicker::new(
            FileTask::Save,
            dir.to_owned(),
            filename.into(),
        ));
        app_frame(
            ctx,
            frame,
            app,
            vec![egui::Event::Ime(egui::ImeEvent::Disabled)],
        );
        app_frame(
            ctx,
            frame,
            app,
            key(egui::Key::Escape, egui::Modifiers::NONE),
        );
        assert!(app.file_picker.is_none());
        assert!(!dir.join(filename).exists());
        assert!(app.find_open);
        assert!(!app.find_ime);
        assert_eq!(app.find_query, DUPLICATE_NAME);
        assert_eq!(app.canvas.selected, BTreeSet::from([first]));

        app_frame(ctx, frame, app, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(egui::Id::new("graph_find_query"))));
        app_frame(
            ctx,
            frame,
            app,
            key(egui::Key::Enter, egui::Modifiers::NONE),
        );
        assert_eq!(app.canvas.selected, BTreeSet::from([second]));
        app_frame(
            ctx,
            frame,
            app,
            key(egui::Key::Escape, egui::Modifiers::NONE),
        );
        assert!(!app.find_open, "a later Escape belongs to Find again");
    });
}
