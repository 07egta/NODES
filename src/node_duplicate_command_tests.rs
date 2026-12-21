//! Command-layer fixtures, independent of the shared clipboard implementation.
use super::*;

fn fixture(graph: Graph) -> (egui::Context, NodesApp) {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    // Screenshot mode skips recovery discovery and first-run prompts. No
    // screenshot is written because these tests only dispatch commands.
    let mut app = NodesApp::new(
        &cc,
        None,
        Some(PathBuf::from("unused-duplicate-command.png")),
    );
    app.project = Project::new("Duplicate command fixture", graph);
    app.canvas = GraphCanvas::default();
    app.toast = Default::default();
    (ctx, app)
}

fn shortcut(ctx: &egui::Context, app: &mut NodesApp) {
    let modifiers = egui::Modifiers::COMMAND;
    let _ = ctx.run(
        egui::RawInput {
            focused: true,
            modifiers,
            events: vec![egui::Event::Key {
                key: egui::Key::D,
                physical_key: Some(egui::Key::D),
                modifiers,
                pressed: true,
                repeat: false,
            }],
            ..Default::default()
        },
        |ctx| {
            assert!(!ctx.wants_keyboard_input());
            let _ = app.keyboard(ctx);
        },
    );
}

fn number(graph: &mut Graph, position: [f32; 2], value: f64, name: &str) -> NodeId {
    let id = graph.add(NodeKind::Number, position).unwrap();
    let node = graph.node_mut(id).unwrap();
    node.params.insert("value".into(), value);
    node.name = name.into();
    node.preview = false;
    id
}

fn expected_copy(source: &Node, id: NodeId, position: [f32; 2]) -> Node {
    let mut expected = source.clone();
    expected.id = id;
    expected.position = position;
    expected
}

#[test]
fn palette_duplicate_then_ctrl_d_duplicates_only_the_new_selection() {
    let mut graph = Graph::default();
    let original_id = number(&mut graph, [10., -20.], -7.25, "original");
    number(&mut graph, [-200., 100.], 19.5, "unselected");
    let before = graph.clone();
    let (ctx, mut app) = fixture(graph);
    app.canvas.select_only(original_id);

    app.execute_command(CommandAction::Duplicate, &ctx);

    let first = before.next_id;
    let expected_first = expected_copy(before.node(original_id).unwrap(), first, [45., 20.]);
    assert_eq!(app.canvas.selected, BTreeSet::from([first]));
    assert_eq!(app.project.graph.next_id, first + 1);
    assert_eq!(
        &app.project.graph.nodes[..before.nodes.len()],
        &before.nodes
    );
    assert_eq!(app.project.graph.nodes.len(), before.nodes.len() + 1);
    assert_eq!(app.project.graph.node(first), Some(&expected_first));

    // The second command must target the first copy, not the original.
    shortcut(&ctx, &mut app);
    let second = first + 1;
    let expected_second = expected_copy(&expected_first, second, [80., 60.]);
    assert_eq!(app.canvas.selected, BTreeSet::from([second]));
    assert_eq!(app.project.graph.next_id, second + 1);
    assert_eq!(app.project.graph.nodes.len(), before.nodes.len() + 2);
    assert_eq!(app.project.graph.node(second), Some(&expected_second));
    app.project
        .graph
        .node_mut(second)
        .unwrap()
        .params
        .insert("value".into(), 99.);
    assert_eq!(app.project.graph.node(first), Some(&expected_first));
    assert_eq!(
        &app.project.graph.nodes[..before.nodes.len()],
        &before.nodes
    );
    app.project.graph.validate().unwrap();
}

#[test]
fn ctrl_d_replaces_multiselection_with_exactly_the_new_nodes() {
    let mut graph = Graph::default();
    let a = number(&mut graph, [-80., 25.], -2.5, "A");
    number(&mut graph, [0., 0.], 90., "not selected");
    let b = number(&mut graph, [100., 200.], 3.125, "B");
    let before = graph.clone();
    let (ctx, mut app) = fixture(graph);
    app.canvas.selected = BTreeSet::from([a, b]);

    shortcut(&ctx, &mut app);

    let first = before.next_id;
    let second = first + 1;
    assert_eq!(app.canvas.selected, BTreeSet::from([first, second]));
    assert_eq!(app.project.graph.next_id, second + 1);
    assert_eq!(app.project.graph.nodes.len(), before.nodes.len() + 2);
    assert_eq!(
        &app.project.graph.nodes[..before.nodes.len()],
        &before.nodes
    );
    assert_eq!(
        app.project.graph.node(first),
        Some(&expected_copy(before.node(a).unwrap(), first, [-45., 65.]))
    );
    assert_eq!(
        app.project.graph.node(second),
        Some(&expected_copy(
            before.node(b).unwrap(),
            second,
            [135., 240.]
        ))
    );
    app.project.graph.validate().unwrap();
}

#[test]
fn duplicate_command_without_selection_is_a_noop() {
    let mut graph = Graph::default();
    number(&mut graph, [10., 20.], 4., "unselected");
    let before = graph.clone();
    let (ctx, mut app) = fixture(graph);

    app.execute_command(CommandAction::Duplicate, &ctx);
    shortcut(&ctx, &mut app);

    assert_eq!(app.project.graph, before);
    assert!(app.canvas.selected.is_empty());
    assert!(app.toast.active().is_none());
}

#[test]
fn duplicate_command_rejection_preserves_selection_and_original_graph() {
    let mut graph = Graph::default();
    let a = number(&mut graph, [10., 20.], 1., "A");
    let b = number(&mut graph, [100., 200.], 2., "B");
    // One ID can still be allocated, but the second would overflow. A failed
    // operation must not publish the partially inserted candidate or select it.
    graph.next_id = NodeId::MAX - 1;
    let before = graph.clone();
    let selection = BTreeSet::from([a, b]);
    let (ctx, mut app) = fixture(graph);
    app.canvas.selected = selection.clone();

    app.execute_command(CommandAction::Duplicate, &ctx);

    assert_eq!(app.project.graph, before);
    assert_eq!(app.canvas.selected, selection);
    assert!(app.toast.active().is_some_and(|t| t.error));
}

fn clipboard_event(ctx: &egui::Context, app: &mut NodesApp, event: egui::Event) {
    let _ = ctx.run(
        egui::RawInput {
            focused: true,
            events: vec![event],
            ..Default::default()
        },
        |ctx| {
            assert!(!ctx.wants_keyboard_input());
            let _ = app.keyboard(ctx);
        },
    );
}

fn connected_fixture() -> (Graph, NodeId, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let outside = number(&mut graph, [-400., 0.], 11., "outside");
    let a = number(&mut graph, [-20., 30.], 7.25, "source");
    let b = graph.add(NodeKind::Add, [180., -10.]).unwrap();
    graph.node_mut(b).unwrap().params.insert("b".into(), -3.5);
    let sink = graph.add(NodeKind::Add, [400., 0.]).unwrap();
    graph.connect(a, b, "a").unwrap();
    graph.connect(outside, b, "b").unwrap();
    graph.connect(b, sink, "a").unwrap();
    (graph, outside, a, b, sink)
}

fn evaluated_number(graph: &Graph, id: NodeId) -> f64 {
    let evaluation = Evaluator::default().evaluate(graph, &|| false);
    evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0]
        .number()
        .unwrap()
}

#[test]
fn clipboard_events_paste_connected_snapshot_twice_with_independent_ids() {
    let (graph, _, a, b, sink) = connected_fixture();
    let captured = graph.clone();
    let (ctx, mut app) = fixture(graph);
    app.canvas.selected = BTreeSet::from([a, b]);
    clipboard_event(&ctx, &mut app, egui::Event::Copy);
    let marker = app.clipboard_marker.clone().expect("node copy marker");

    // Edits after Copy must not change the captured parameters.
    app.project
        .graph
        .node_mut(a)
        .unwrap()
        .params
        .insert("value".into(), 99.);
    app.canvas.select_only(sink);
    let before = app.project.graph.clone();
    clipboard_event(&ctx, &mut app, egui::Event::Paste("unrelated text".into()));
    assert_eq!(app.project.graph, before);
    assert_eq!(app.canvas.selected, BTreeSet::from([sink]));

    let first = before.next_id;
    for a2 in [first, first + 2] {
        let b2 = a2 + 1;
        clipboard_event(&ctx, &mut app, egui::Event::Paste(marker.clone()));
        let graph = &app.project.graph;
        assert_eq!(app.canvas.selected, BTreeSet::from([a2, b2]));
        assert_eq!(graph.next_id, b2 + 1);
        assert_eq!(graph.node(sink).unwrap().inputs["a"], b);
        // With no drawn canvas, center_for_add uses [50, 50]. The
        // selection's minimum x/y is [-20, -10], not one node's origin.
        let expected_a = expected_copy(captured.node(a).unwrap(), a2, [50., 90.]);
        let mut expected_b = expected_copy(captured.node(b).unwrap(), b2, [250., 50.]);
        expected_b.inputs.clear();
        expected_b.inputs.insert("a".into(), a2);
        assert_eq!(graph.node(a2), Some(&expected_a));
        assert_eq!(graph.node(b2), Some(&expected_b));
        assert_eq!(&graph.nodes[..before.nodes.len()], before.nodes.as_slice());
        assert_eq!(evaluated_number(graph, b2), 3.75);
        graph.validate().unwrap();
    }

    let graph = &mut app.project.graph;
    graph
        .node_mut(first + 2)
        .unwrap()
        .params
        .insert("value".into(), 20.);
    assert_eq!(evaluated_number(graph, first + 1), 3.75);
    assert_eq!(evaluated_number(graph, first + 3), 16.5);
    assert_eq!(evaluated_number(graph, b), 110.);
    assert_eq!(graph.nodes.len(), before.nodes.len() + 4);
}

#[test]
fn ctrl_d_connected_selection_keeps_only_original_inbound_external_routes() {
    let (graph, outside, a, b, sink) = connected_fixture();
    let before = graph.clone();
    let (ctx, mut app) = fixture(graph);
    app.canvas.selected = BTreeSet::from([a, b]);
    shortcut(&ctx, &mut app);

    let graph = &mut app.project.graph;
    let a2 = before.next_id;
    let b2 = a2 + 1;
    let expected_a = expected_copy(before.node(a).unwrap(), a2, [15., 70.]);
    let mut expected_b = expected_copy(before.node(b).unwrap(), b2, [215., 30.]);
    expected_b.inputs.insert("a".into(), a2);
    assert_eq!(app.canvas.selected, BTreeSet::from([a2, b2]));
    assert_eq!(graph.node(a2), Some(&expected_a));
    assert_eq!(graph.node(b2), Some(&expected_b));
    assert_eq!(graph.node(b2).unwrap().inputs["b"], outside);
    assert_eq!(graph.node(sink).unwrap().inputs["a"], b);
    assert_eq!(&graph.nodes[..before.nodes.len()], before.nodes.as_slice());
    assert_eq!(graph.nodes.len(), before.nodes.len() + 2);
    assert_eq!(evaluated_number(graph, b2), 18.25);
    graph.validate().unwrap();

    // Editing the duplicate's own value changes only its internal downstream
    // result. The explicitly retained external input remains shared.
    let copied = graph.node_mut(a2).unwrap();
    copied.params.insert("value".into(), 20.);
    assert_eq!(evaluated_number(graph, b2), 31.);
    assert_eq!(evaluated_number(graph, b), 18.25);
    assert_eq!(&graph.nodes[..before.nodes.len()], before.nodes.as_slice());

    // Rewire only the copied Add input; the original wiring is independent.
    graph.connect(outside, b2, "a").unwrap();
    assert_eq!(evaluated_number(graph, b2), 22.);
    assert_eq!(evaluated_number(graph, b), 18.25);
    assert_eq!(&graph.nodes[..before.nodes.len()], before.nodes.as_slice());

    // Reverse isolation: editing the original source does not change
    // the copied calculation. Shared external input is still intentional.
    graph
        .node_mut(a)
        .unwrap()
        .params
        .insert("value".into(), -2.);
    assert_eq!(evaluated_number(graph, b), 9.);
    assert_eq!(evaluated_number(graph, b2), 22.);
    graph
        .node_mut(outside)
        .unwrap()
        .params
        .insert("value".into(), 12.);
    assert_eq!(evaluated_number(graph, b), 10.);
    assert_eq!(evaluated_number(graph, b2), 24.);
    assert_eq!(graph.node(a2).unwrap().params["value"], 20.);
    assert_eq!(graph.node(b).unwrap().inputs["a"], a);
    assert_eq!(graph.node(b2).unwrap().inputs["a"], outside);
    assert_eq!(graph.node(sink).unwrap().inputs["a"], b);
    assert_eq!(app.canvas.selected, BTreeSet::from([a2, b2]));
    graph.validate().unwrap();
}
