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
    app.toast = None;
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
    assert_eq!(&app.project.graph.nodes[..before.nodes.len()], &before.nodes);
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
    assert_eq!(&app.project.graph.nodes[..before.nodes.len()], &before.nodes);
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
    assert_eq!(&app.project.graph.nodes[..before.nodes.len()], &before.nodes);
    assert_eq!(
        app.project.graph.node(first),
        Some(&expected_copy(before.node(a).unwrap(), first, [-45., 65.]))
    );
    assert_eq!(
        app.project.graph.node(second),
        Some(&expected_copy(before.node(b).unwrap(), second, [135., 240.]))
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
    assert!(app.toast.is_none());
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
    assert!(app.toast.as_ref().is_some_and(|(_, error, _)| *error));
}
