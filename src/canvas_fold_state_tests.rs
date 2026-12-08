//! Independent root-canvas display-state and large-graph operation regressions.
use super::*;
use nodes::{
    multi_port::PortProject,
    persistence::{decode_project, encode_normal_copy},
};

fn grid(count: usize) -> Project {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let add = graph.nodes[1].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let column = i % 100;
            let mut node = if column == 0 {
                number.clone()
            } else {
                let mut node = add.clone();
                node.inputs.insert("a".into(), (i - 1) as NodeId);
                node
            };
            node.id = i as NodeId;
            node.position = [60. + column as f32 * 300., 60. + (i / 100) as f32 * 200.];
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    let mut project = Project::new("折りたたみ fixture", graph);
    project.pan = [0., 0.];
    project
}

#[test]
fn fold_state_old_files_and_tagged_roundtrip() {
    let mut project = grid(4);
    let legacy = encode_normal_copy(&project).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&legacy).unwrap();
    assert!(json.get("folded_nodes").is_none());
    assert_eq!(decode_project(&legacy).unwrap(), project);
    let graph = project.graph.clone();
    assert!(project.toggle_node_fold(2));
    assert!(project.toggle_node_fold(1));
    let bytes = encode_normal_copy(&project).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(json["folded_nodes"], serde_json::json!([1, 2]));
    assert_eq!(decode_project(&bytes).unwrap(), project);
    assert_eq!(project.graph, graph);
    let tagged = PortProject::from_legacy(project.clone()).unwrap();
    let tagged = PortProject::decode(&tagged.encode().unwrap()).unwrap();
    assert_eq!(tagged.to_legacy().unwrap(), project);
    assert!(project.toggle_node_fold(1));
    assert!(project.toggle_node_fold(2));
    assert_eq!(encode_normal_copy(&project).unwrap(), legacy);
}

#[test]
fn fold_state_stale_ids_and_explicit_pruning() {
    let mut project = grid(4);
    let relay = project.graph.add(NodeKind::Reroute, [0., 0.]).unwrap();
    assert!(!project.toggle_node_fold(relay));
    assert!(!project.toggle_node_fold(99));
    assert!(project.toggle_node_fold(1));
    assert!(project.toggle_node_fold(2));
    let before = project.clone();
    project.graph.remove(1);
    project.prune_folded_nodes();
    assert_eq!(project.folded_nodes, BTreeSet::from([2]));
    assert_eq!(before.folded_nodes, BTreeSet::from([1, 2]));
    let new_id = project.graph.add(NodeKind::Add, [0., 0.]).unwrap();
    assert!(!project.folded_nodes.contains(&new_id));
    assert!(project.validate().is_ok());
    project.folded_nodes.insert(project.graph.next_id);
    assert!(encode_normal_copy(&project).is_err());
    let mut json: serde_json::Value =
        serde_json::from_slice(&encode_normal_copy(&before).unwrap()).unwrap();
    json["folded_nodes"] = serde_json::json!([before.graph.next_id]);
    assert!(decode_project(&serde_json::to_vec(&json).unwrap()).is_err());
}

#[test]
fn fold_state_10000_node_layout_is_repeatable_and_graph_only_positions_change() {
    let mut project = grid(10_000);
    project.folded_nodes = project
        .graph
        .nodes
        .iter()
        .filter(|node| node.id % 3 == 1)
        .map(|node| node.id)
        .collect();
    let original = project.clone();
    assert!(project.validate().is_ok());
    let mut canvas = GraphCanvas::default();
    canvas.auto_arrange(&mut project);
    assert!(canvas.fit_requested);
    let arranged = project.clone();
    canvas.auto_arrange(&mut project);
    assert_eq!(project, arranged);

    let mut reordered = original.clone();
    reordered.graph.nodes.reverse();
    canvas.auto_arrange(&mut reordered);
    reordered.graph.nodes.reverse();
    assert_eq!(reordered, arranged);

    for (node, before) in project.graph.nodes.iter_mut().zip(&original.graph.nodes) {
        assert_eq!(node.position[0], 30. + (node.id % 100) as f32 * 285.);
        assert!(node.position[1].is_finite());
        node.position = before.position;
    }
    assert_eq!(project, original);
    assert_eq!(
        decode_project(&encode_normal_copy(&arranged).unwrap()).unwrap(),
        arranged
    );
}

fn frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    modifiers: egui::Modifiers,
    events: Vec<egui::Event>,
) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 800.))),
            modifiers,
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, project, None, false);
            });
        },
    );
}

#[test]
fn fold_state_large_canvas_restored_socket_and_shift_selection() {
    let mut project = grid(1_000);
    assert!(project.toggle_node_fold(1));
    let mut canvas = GraphCanvas::default();
    canvas.hide_minimap = true;
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(1.5);
    let before = project.clone();
    frame(&ctx, &mut canvas, &mut project, egui::Modifiers::NONE, vec![]);
    let rect = canvas.last_rect.unwrap();
    let receiver = project.graph.node(1).unwrap();
    let compact = display_input(receiver, 0, rect, project.pan, project.zoom, true);
    let expanded = input_pos(receiver, 0, rect, project.pan, project.zoom);
    assert!(display_size(receiver, true).y < node_size(receiver).y);
    let target = nearest_wire_target(
        &project,
        rect,
        compact,
        DataType::Number,
        &BTreeSet::new(),
        &project.folded_nodes,
    )
    .unwrap();
    assert_eq!((target.node, target.key), (1, "a"));
    assert_ne!(
        display_output(receiver, rect, project.pan, project.zoom, true),
        output_pos(receiver, rect, project.pan, project.zoom)
    );
    assert!(compact.y <= expanded.y);
    for (id, modifiers) in [(0, egui::Modifiers::NONE), (1, egui::Modifiers::SHIFT)] {
        let node = project.graph.node(id).unwrap();
        let pos = to_screen(node.position, rect, project.pan, project.zoom) + egui::vec2(75., 17.);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut canvas,
                &mut project,
                modifiers,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    },
                ],
            );
        }
    }
    assert_eq!(canvas.selected, BTreeSet::from([0, 1]));
    assert_eq!(project, before);
    project = decode_project(&encode_normal_copy(&project).unwrap()).unwrap();
    canvas.restore_graph(&project.graph);
    frame(&ctx, &mut canvas, &mut project, egui::Modifiers::NONE, vec![]);
    assert_eq!(project.folded_nodes, BTreeSet::from([1]));
}
