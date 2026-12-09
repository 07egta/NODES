//! Actual local IPC + headless desktop key dispatch, not a manual History adapter.
use super::spawn_request;
use super::super::{DEADLINE, POLL, Session, random_hex};
use super::super::super::NodesApp;
use eframe::egui;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::thread;
use std::time::{Duration, Instant};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Desktop {
    app: NodesApp,
    ctx: egui::Context,
    frame: eframe::Frame,
    descriptor: Value,
    _scratch: Scratch,
}

impl Desktop {
    fn new(project: &Project) -> Self {
        let scratch = Scratch(
            std::env::temp_dir().join(format!("nodes-mixed-history-{}", random_hex().unwrap())),
        );
        std::fs::create_dir(&scratch.0).unwrap();
        let path = scratch.0.join("history.morph");
        persistence::save(&path, project).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = NodesApp::new(&cc, Some(path), Some(scratch.0.join("unused.png")));
        let mut desktop = Self {
            app,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            descriptor: Value::Null,
            _scratch: scratch,
        };
        desktop.update(vec![]);
        assert!(desktop.app.gui_ipc.is_none());
        // Enter the existing opt-in session state, as in the parent fixture.
        desktop.app.gui_ipc = Some(Session::start(desktop.ctx.clone()).unwrap());
        let until = Instant::now() + DEADLINE;
        desktop.descriptor = loop {
            desktop.update(vec![]);
            if let Some(descriptor) = desktop.app.gui_ipc.as_ref().unwrap().connection_json() {
                break serde_json::from_str(&descriptor).unwrap();
            }
            assert!(Instant::now() < until, "IPC startup timed out");
            thread::sleep(POLL);
        };
        desktop
    }

    fn update(&mut self, events: Vec<egui::Event>) {
        // Keep this short-lived fixture out of the unrelated autosave path.
        self.app.last_autosave = Instant::now();
        let _ = self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1800., 900.),
                )),
                events,
                ..Default::default()
            },
            |ctx| eframe::App::update(&mut self.app, ctx, &mut self.frame),
        );
    }

    fn key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.update(vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                modifiers: egui::Modifiers::COMMAND,
                pressed,
                repeat: false,
            }]);
        }
    }

    fn request(&mut self, command: Value) -> Value {
        let (client, receive) = spawn_request(&self.descriptor, command);
        let until = Instant::now() + DEADLINE + Duration::from_secs(1);
        loop {
            self.update(vec![]);
            match receive.try_recv() {
                Ok(response) => {
                    client.join().unwrap();
                    return response;
                }
                Err(TryRecvError::Disconnected) => panic!("IPC client failed"),
                Err(TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < until, "IPC request timed out");
            thread::sleep(POLL);
        }
    }

    fn inspect(&mut self) -> Value {
        let response = self.request(json!({"op": "inspect"}));
        assert_eq!(response["ok"], true, "{response}");
        response
    }

    fn edit(&mut self, edits: Value) -> Value {
        // GUI edits and Undo/Redo can advance the live revision. Always
        // inspect rather than assume the previous request's revision.
        let revision = self.inspect()["revision"].as_u64().unwrap();
        self.request(json!({
            "op": "edit",
            "expected_revision": revision,
            "request": {"api_version": 1, "edits": edits}
        }))
    }

    fn assert_document(&mut self, expected: &Project) {
        // Canvas pan/zoom and selection are session view state, not the
        // document edits under test. Graph equality includes next_id,
        // node order, all attributes, parameters and connections.
        assert_eq!(self.app.project.schema_version, expected.schema_version);
        assert_eq!(self.app.project.name, expected.name);
        assert_eq!(self.app.project.controls, expected.controls);
        assert_eq!(self.app.project.graph, expected.graph);
        let remote = self.inspect();
        assert_eq!(
            remote["graph"],
            serde_json::to_value(&expected.graph).unwrap()
        );
    }
}

#[test]
fn live_ipc_and_gui_share_one_history() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Number, [80., 80.]).unwrap();
    let sum = graph.add(NodeKind::Add, [350., 150.]).unwrap();
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 7.);
    graph.connect(source, sum, "a").unwrap();
    let mut initial = Project::new("混合履歴", graph);
    initial.controls = vec![source];

    // Expected documents are derived from the initial fixture, not copied
    // from the app after a successful request.
    let mut after_ai = initial.clone();
    let extra = after_ai
        .graph
        .add(NodeKind::Number, [80., 220.])
        .unwrap();
    after_ai
        .graph
        .node_mut(extra)
        .unwrap()
        .params
        .insert("value".into(), 5.);
    after_ai.graph.connect(extra, sum, "b").unwrap();

    let mut after_gui = after_ai.clone();
    for node in &mut after_gui.graph.nodes {
        node.preview = false;
    }

    let mut after_second_ai = after_gui.clone();
    after_second_ai
        .graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 11.);
    after_second_ai.graph.node_mut(extra).unwrap().position = [90., 240.];
    after_second_ai
        .graph
        .node_mut(sum)
        .unwrap()
        .inputs
        .remove("b");

    let mut desktop = Desktop::new(&initial);
    desktop.assert_document(&initial);
    assert!(!desktop.app.history.can_undo());
    assert!(!desktop.app.history.can_redo());

    let response = desktop.edit(json!([
        {"op":"add","alias":"extra","kind":NodeKind::Number,"position":[80,220]},
        {"op":"set","node":"extra","input":"value","value":5},
        {"op":"connect","from":"extra","to":sum.to_string(),"input":"b"}
    ]));
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["aliases"]["extra"].as_u64(), Some(extra));
    desktop.assert_document(&after_ai);

    // Actual keyboard dispatch: select all, then hide the previews. The
    // selection alone must not make an extra history entry.
    desktop.key(egui::Key::A);
    assert_eq!(desktop.app.canvas.selected.len(), 3);
    desktop.assert_document(&after_ai);
    desktop.key(egui::Key::Q);
    desktop.assert_document(&after_gui);

    let response = desktop.edit(json!([
        {"op":"set","node":source.to_string(),"input":"value","value":11},
        {"op":"move","node":extra.to_string(),"position":[90,240]},
        {"op":"disconnect","to":sum.to_string(),"input":"b"}
    ]));
    assert_eq!(response["ok"], true, "{response}");
    desktop.assert_document(&after_second_ai);

    // One GUI Undo per completed batch, then the reverse order for Redo.
    for expected in [&after_gui, &after_ai, &initial] {
        desktop.key(egui::Key::Z);
        desktop.assert_document(expected);
    }
    assert!(!desktop.app.history.can_undo());
    desktop.key(egui::Key::Z);
    desktop.assert_document(&initial);
    for expected in [&after_ai, &after_gui, &after_second_ai] {
        desktop.key(egui::Key::Y);
        desktop.assert_document(expected);
    }
    assert!(!desktop.app.history.can_redo());

    // Neither a rejected request with a valid prefix nor an empty or
    // idempotent success may consume the existing redo branch.
    desktop.key(egui::Key::Z);
    desktop.assert_document(&after_gui);
    let failed = desktop.edit(json!([
        {"op":"set","node":source.to_string(),"input":"value","value":99},
        {"op":"move","node":"missing","position":[0,0]}
    ]));
    assert_eq!(failed["error"], "graph_edit_rejected", "{failed}");
    desktop.assert_document(&after_gui);
    assert!(desktop.app.history.can_redo());
    for edits in [
        json!([]),
        json!([{"op":"set","node":source.to_string(),"input":"value","value":7}]),
    ] {
        let response = desktop.edit(edits);
        assert_eq!(response["ok"], true, "{response}");
        desktop.assert_document(&after_gui);
        assert!(desktop.app.history.can_redo());
    }
    desktop.key(egui::Key::Y);
    desktop.assert_document(&after_second_ai);

    // A new AI edit after Undo creates a new branch, without deleting the
    // preceding GUI checkpoint. An intervening GUI edit can branch too.
    desktop.key(egui::Key::Z);
    desktop.assert_document(&after_gui);
    let mut branch = after_gui.clone();
    branch
        .graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("value".into(), 19.);
    let response =
        desktop.edit(json!([{"op":"set","node":source.to_string(),"input":"value","value":19}]));
    assert_eq!(response["ok"], true, "{response}");
    desktop.assert_document(&branch);
    assert!(!desktop.app.history.can_redo());
    desktop.key(egui::Key::Y);
    desktop.assert_document(&branch);
    desktop.key(egui::Key::Z);
    desktop.assert_document(&after_gui);

    desktop.key(egui::Key::A);
    desktop.key(egui::Key::Q);
    desktop.assert_document(&after_ai);
    assert!(!desktop.app.history.can_redo());

    for expected in [&after_gui, &after_ai, &initial] {
        desktop.key(egui::Key::Z);
        desktop.assert_document(expected);
    }
    assert!(!desktop.app.history.can_undo());
}
