//! Completed desktop history operations, exercising the existing tracker and
//! app navigation methods without a native window or synthetic UI hit tests.

use super::*;
use std::collections::BTreeMap;

fn fixture() -> (egui::Context, NodesApp) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = NodesApp::new(&cc, None, Some(PathBuf::from("unused.png")));
    app.project = Project::new("history operations", Graph::default());
    app.canvas = GraphCanvas::default();
    app.edits = EditTracker::new(&app.project);
    app.history.clear();
    (ctx, app)
}

fn snapshot(app: &NodesApp) -> Vec<u8> {
    app.project.validate().unwrap();
    serde_json::to_vec(&app.project).unwrap()
}

fn frame(
    app: &mut NodesApp,
    pressed: bool,
    down: bool,
    expected: (bool, bool),
    edit: impl FnOnce(&mut NodesApp),
) {
    app.edits.begin(&app.project, pressed);
    edit(app);
    assert_eq!(
        app.edits.finish(&app.project, down, false, &mut app.history),
        expected
    );
}

fn finish_restore(app: &mut NodesApp) {
    assert!(app.suppress_history, "navigation did not restore a snapshot");
    assert_eq!(
        app.edits.finish(&app.project, false, true, &mut app.history),
        (false, false)
    );
    app.suppress_history = false;
}

#[test]
fn completed_operations_restore_every_snapshot_in_both_directions() {
    let (ctx, mut app) = fixture();
    let graph = &mut app.project.graph;
    let a = graph.add(NodeKind::Number, [10., 20.]).unwrap();
    let b = graph.add(NodeKind::Number, [10., 120.]).unwrap();
    let sum = graph.add(NodeKind::Add, [300., 50.]).unwrap();
    graph.connect(a, sum, "a").unwrap();
    graph.connect(b, sum, "b").unwrap();
    assert_eq!([a, b, sum], [0, 1, 2]);
    app.edits = EditTracker::new(&app.project);
    let mut states = vec![snapshot(&app)];

    // An addition consumes exactly one ID and one history entry.
    let c = 3;
    frame(&mut app, false, false, (true, true), |app| {
        assert_eq!(
            app.project
                .graph
                .add(NodeKind::Number, [10., 220.])
                .unwrap(),
            c
        );
    });
    assert_eq!(app.project.graph.next_id, 4);
    assert_eq!(app.project.graph.nodes.len(), 4);
    states.push(snapshot(&app));

    // Replace one input, retaining the other input, then disconnect it.
    frame(&mut app, true, true, (false, false), |_| {});
    frame(&mut app, false, false, (true, true), |app| {
        app.project.graph.connect(c, sum, "a").unwrap();
    });
    assert_eq!(
        app.project.graph.node(sum).unwrap().inputs,
        BTreeMap::from([("a".into(), c), ("b".into(), b)])
    );
    states.push(snapshot(&app));

    frame(&mut app, false, false, (true, true), |app| {
        app.project.graph.disconnect(sum, "b");
    });
    assert_eq!(
        app.project.graph.node(sum).unwrap().inputs,
        BTreeMap::from([("a".into(), c)])
    );
    states.push(snapshot(&app));

    // Simulate the document mutations of a multi-selection drag across
    // frames; this tests history grouping, not pointer hit testing.
    app.canvas.selected = BTreeSet::from([a, c]);
    frame(&mut app, true, true, (false, false), |_| {});
    for (dx, dy) in [(7., -4.), (20., 30.)] {
        frame(&mut app, false, true, (true, false), |app| {
            let graph = &mut app.project.graph;
            graph.node_mut(a).unwrap().position = [10. + dx, 20. + dy];
            graph.node_mut(c).unwrap().position = [10. + dx, 220. + dy];
        });
    }
    frame(&mut app, false, false, (false, false), |_| {});
    assert_eq!(app.project.graph.node(a).unwrap().position, [30., 50.]);
    assert_eq!(app.project.graph.node(c).unwrap().position, [30., 250.]);
    assert_eq!(app.project.graph.node(b).unwrap().position, [10., 120.]);
    assert_eq!(
        app.project.graph.node(sum).unwrap().position,
        [300., 50.]
    );
    states.push(snapshot(&app));

    // A continuous value edit stores only the starting and final values;
    // signed zero must survive navigation at the bit level.
    frame(&mut app, true, true, (false, false), |_| {});
    for value in [2., 0., -0.] {
        frame(&mut app, false, true, (true, true), |app| {
            app.project
                .graph
                .node_mut(c)
                .unwrap()
                .params
                .insert("value".into(), value);
        });
    }
    frame(&mut app, false, false, (false, false), |_| {});
    assert_eq!(
        app.project.graph.node(c).unwrap().params["value"].to_bits(),
        (-0.0_f64).to_bits()
    );
    states.push(snapshot(&app));

    // Use the real selection-deletion path, including incident-wire cleanup.
    app.canvas.selected = BTreeSet::from([c]);
    frame(&mut app, false, false, (true, true), |app| {
        NodesApp::apply_canvas_delete(&mut app.project.graph, &mut app.canvas, None).unwrap();
    });
    assert!(app.project.graph.node(c).is_none());
    assert!(app.project.graph.node(sum).unwrap().inputs.is_empty());
    assert_eq!(app.project.graph.next_id, 4);
    states.push(snapshot(&app));

    assert_eq!(states.len(), 7);
    assert!(!app.history.can_redo());
    for (index, expected) in states[..6].iter().enumerate().rev() {
        assert!(app.history.can_undo());
        app.canvas.connecting = Some(c);
        if index == 0 {
            app.canvas.selected.insert(c);
        }
        app.undo(&ctx);
        assert_eq!(&snapshot(&app), expected, "undo to state {index}");
        assert!(app.canvas.connecting.is_none());
        assert!(
            app.canvas
                .selected
                .iter()
                .all(|id| app.project.graph.node(*id).is_some())
        );
        finish_restore(&mut app);
    }
    assert!(!app.history.can_undo(), "an edit was split into extra steps");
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
    app.redo(&ctx);
    assert!(!app.suppress_history);
    assert_eq!(snapshot(&app), states[6]);
}

#[test]
fn rejected_and_returned_gestures_preserve_redo_until_a_real_edit() {
    let (ctx, mut app) = fixture();
    let a = app.project.graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let sum = app.project.graph.add(NodeKind::Add, [300., 0.]).unwrap();
    app.project.graph.connect(a, sum, "a").unwrap();
    app.edits = EditTracker::new(&app.project);
    let before = snapshot(&app);

    frame(&mut app, false, false, (true, true), |app| {
        app.project.graph.add(NodeKind::Number, [0., 100.]).unwrap();
    });
    let added = snapshot(&app);
    app.undo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), before);
    assert_eq!(app.project.graph.next_id, 2);

    // Rejected cycle, unchanged parameter, and a drag returned to its exact
    // origin must not create checkpoints or discard a valid redo.
    frame(&mut app, false, false, (false, false), |app| {
        assert!(app.project.graph.connect(sum, sum, "a").is_err());
        app.project
            .graph
            .node_mut(a)
            .unwrap()
            .params
            .insert("value".into(), 1.);
    });
    frame(&mut app, true, true, (true, false), |app| {
        app.project.graph.node_mut(a).unwrap().position = [30., 40.];
    });
    frame(&mut app, false, false, (true, false), |app| {
        app.project.graph.node_mut(a).unwrap().position = [0., 0.];
    });
    assert_eq!(snapshot(&app), before);
    assert!(!app.history.can_undo());
    assert!(app.history.can_redo());

    app.redo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), added);
    app.undo(&ctx);
    finish_restore(&mut app);

    // A distinct edit after Undo forks the history. The retired ID may be
    // reused, but the obsolete node must never return through Redo.
    frame(&mut app, false, false, (true, true), |app| {
        assert_eq!(
            app.project.graph.add(NodeKind::Add, [40., 200.]).unwrap(),
            2
        );
    });
    let fork = snapshot(&app);
    assert!(!app.history.can_redo());
    assert_eq!(app.project.graph.node(2).unwrap().kind, NodeKind::Add);
    app.redo(&ctx);
    assert!(!app.suppress_history);
    assert_eq!(snapshot(&app), fork);
    app.undo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), before);
    assert!(!app.history.can_undo());
    app.redo(&ctx);
    finish_restore(&mut app);
    assert_eq!(snapshot(&app), fork);
}
