//! Main-only AI graph API / desktop edit-history composition fixture.
//! Injection happens at the same Project/EditTracker boundary as a GUI edit;
//! this is not a live IPC, permission, or pointer-input integration test.
use super::*;
use nodes::{graph_api, model::Value};

fn fixture() -> (egui::Context, NodesApp) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")));
    let request =
        graph_api::parse_request(include_bytes!("../examples/interop/ai-add.json")).unwrap();
    app.project = graph_api::build(&request).unwrap();
    app.project.name = "AI / GUI history fixture".into();
    app.project.controls = vec![0, 1];
    app.canvas = GraphCanvas::default();
    app.edits = EditTracker::new(&app.project);
    app.history.clear();
    (ctx, app)
}

fn snapshot(app: &NodesApp) -> Vec<u8> {
    app.project.validate().unwrap();
    serde_json::to_vec(&app.project).unwrap()
}

fn sum(app: &NodesApp) -> f64 {
    let evaluation = graph_api::evaluate(&app.project.graph, &|| false).unwrap();
    let value = evaluation.outputs[&2]
        .as_ref()
        .unwrap()
        .branches
        .values()
        .flatten()
        .next()
        .unwrap();
    let Value::Number(value) = value else {
        panic!("expected a numeric sum");
    };
    *value
}

fn discrete(
    app: &mut NodesApp,
    expected: (bool, bool),
    change: impl FnOnce(&mut NodesApp),
) {
    app.edits.begin(&app.project, false);
    change(app);
    assert_eq!(
        app.edits
            .finish(&app.project, false, false, &mut app.history),
        expected
    );
}

fn apply(app: &mut NodesApp, json: &str) {
    let request = graph_api::parse_request(json.as_bytes()).unwrap();
    graph_api::apply(&mut app.project.graph, &request).unwrap();
}

fn gui_numbers(app: &mut NodesApp, ids: [NodeId; 2], value: f64) {
    // This is the actual inspector batch-parameter mutation helper.
    let selected = BTreeSet::from(ids);
    assert!(apply_batch_parameter(
        &mut app.project.graph,
        &selected,
        NodeKind::Number,
        "value",
        value
    ));
}

fn finish_restore(app: &mut NodesApp) {
    assert!(app.suppress_history);
    assert_eq!(
        app.edits
            .finish(&app.project, false, true, &mut app.history),
        (false, false)
    );
    app.suppress_history = false;
}

#[test]
fn mixed_ai_and_gui_batches_restore_each_document_snapshot_in_order() {
    let (ctx, mut app) = fixture();
    assert_eq!(sum(&app), 12.);
    let mut states = vec![snapshot(&app)];

    discrete(&mut app, (true, true), |app| gui_numbers(app, [0, 1], 3.));
    assert_eq!(sum(&app), 6.);
    states.push(snapshot(&app));

    // Four operations, one completed edit boundary (not four checkpoints).
    discrete(&mut app, (true, true), |app| {
        apply(
            app,
            r#"{"api_version":1,"edits":[
                {"op":"add","alias":"c","kind":"number","position":[50,300]},
                {"op":"set","node":"c","input":"value","value":11},
                {"op":"connect","from":"c","to":"2","input":"a"},
                {"op":"move","node":"1","position":[90,230]}
            ]}"#,
        );
    });
    assert_eq!(app.project.graph.next_id, 4);
    assert_eq!(app.project.graph.node(2).unwrap().inputs["a"], 3);
    assert_eq!(app.project.graph.node(2).unwrap().inputs["b"], 1);
    assert_eq!(app.project.graph.node(1).unwrap().position, [90., 230.]);
    assert_eq!(sum(&app), 14.);
    states.push(snapshot(&app));

    discrete(&mut app, (true, true), |app| gui_numbers(app, [1, 3], 4.));
    assert_eq!(sum(&app), 8.);
    states.push(snapshot(&app));

    discrete(&mut app, (true, true), |app| {
        apply(
            app,
            r#"{"api_version":1,"edits":[
                {"op":"disconnect","to":"2","input":"b"},
                {"op":"reset","node":"1","input":"value"},
                {"op":"remove","node":"3"},
                {"op":"connect","from":"0","to":"2","input":"a"}
            ]}"#,
        );
    });
    assert!(app.project.graph.node(3).is_none());
    assert_eq!(app.project.graph.next_id, 4);
    assert_eq!(app.project.graph.node(2).unwrap().inputs.len(), 1);
    assert_eq!(app.project.graph.node(2).unwrap().inputs["a"], 0);
    let default = NodeKind::Number
        .spec()
        .inputs
        .iter()
        .find(|p| p.key == "value")
        .unwrap()
        .default
        .unwrap();
    assert_eq!(app.project.graph.node(1).unwrap().params["value"], default);
    states.push(snapshot(&app));

    discrete(&mut app, (true, true), |app| {
        apply(
            app,
            r#"{"api_version":1,"edits":[
                {"op":"connect","from":"1","to":"2","input":"b"},
                {"op":"set","node":"1","input":"value","value":-0.0}
            ]}"#,
        );
    });
    assert_eq!(
        app.project.graph.node(1).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(sum(&app), 3.);
    states.push(snapshot(&app));

    assert_eq!(states.len(), 6);
    assert!(!app.history.can_redo());
    for (index, expected) in states[..5].iter().enumerate().rev() {
        assert!(app.history.can_undo());
        app.undo(&ctx);
        assert_eq!(&snapshot(&app), expected, "undo to state {index}");
        finish_restore(&mut app);
    }
    assert!(!app.history.can_undo(), "unexpected extra checkpoint");
    assert_eq!(sum(&app), 12.);
    app.undo(&ctx);
    assert!(!app.suppress_history);
    assert_eq!(snapshot(&app), states[0]);

    for (index, expected) in states.iter().enumerate().skip(1) {
        assert!(app.history.can_redo());
        app.redo(&ctx);
        assert_eq!(&snapshot(&app), expected, "redo to state {index}");
        finish_restore(&mut app);
    }
    assert!(!app.history.can_redo());
    assert_eq!(sum(&app), 3.);
    app.redo(&ctx);
    assert!(!app.suppress_history);
    assert_eq!(snapshot(&app), states[5]);
}

#[test]
fn rejected_or_noop_ai_edits_keep_redo_but_new_ai_edit_forks_history() {
    let (ctx, mut app) = fixture();
    let initial = snapshot(&app);
    discrete(&mut app, (true, true), |app| gui_numbers(app, [0, 1], 3.));
    let after_gui = snapshot(&app);
    discrete(&mut app, (true, true), |app| {
        apply(
            app,
            r#"{"api_version":1,"edits":[
                {"op":"add","alias":"c","kind":"number","position":[50,300]},
                {"op":"set","node":"c","input":"value","value":11},
                {"op":"connect","from":"c","to":"2","input":"a"}
            ]}"#,
        );
    });
    let old_tip = snapshot(&app);
    app.undo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), after_gui);
    assert!(app.history.can_redo());

    discrete(&mut app, (false, false), |app| {
        let request = graph_api::parse_request(
            br#"{"api_version":1,"edits":[
                {"op":"add","alias":"candidate","kind":"number","position":[50,300]},
                {"op":"set","node":"0","input":"value","value":99},
                {"op":"connect","from":"missing","to":"2","input":"a"}
            ]}"#,
        )
        .unwrap();
        assert!(graph_api::apply(&mut app.project.graph, &request).is_err());
    });
    assert_eq!(snapshot(&app), after_gui);
    assert_eq!(app.project.graph.next_id, 3);
    assert!(app.history.can_redo());

    for json in [
        r#"{"api_version":1,"edits":[]}"#,
        r#"{"api_version":1,"edits":[{"op":"set","node":"0","input":"value","value":3}]}"#,
    ] {
        discrete(&mut app, (false, false), |app| apply(app, json));
        assert_eq!(snapshot(&app), after_gui);
        assert!(app.history.can_redo());
    }
    app.redo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), old_tip);
    app.undo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), after_gui);

    discrete(&mut app, (true, true), |app| {
        apply(
            app,
            r#"{"api_version":1,"edits":[
                {"op":"add","alias":"other","kind":"number","position":[80,350]},
                {"op":"set","node":"other","input":"value","value":13},
                {"op":"connect","from":"other","to":"2","input":"a"}
            ]}"#,
        );
    });
    let fork = snapshot(&app);
    assert_ne!(fork, old_tip);
    assert_eq!(sum(&app), 16.);
    assert!(!app.history.can_redo());
    app.redo(&ctx);
    assert!(!app.suppress_history);
    assert_eq!(snapshot(&app), fork);

    app.undo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), after_gui);
    app.undo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), initial);
    assert!(!app.history.can_undo());
    app.redo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), after_gui);
    app.redo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), fork);
    assert!(!app.history.can_redo());
}
