//! Independent root-canvas display-state and large-graph operation regressions.
use super::*;
use nodes::{
    engine::Evaluator,
    model::Value,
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
    project.graph.nodes[0].params.insert("value".into(), 2.);
    for node in &mut project.graph.nodes[1..] {
        node.params.insert("b".into(), 3.);
    }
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
    let loaded = decode_project(&bytes).unwrap();
    assert_eq!(loaded, project);
    assert_eq!(project.graph, graph);
    for graph in [&graph, &loaded.graph] {
        let evaluation = Evaluator::default().evaluate(graph, &|| false);
        let values = &evaluation.outputs[&3].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(values.as_slice(), &[Value::Number(11.)]);
    }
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
    let selection = BTreeSet::from([1, 2, relay, 99]);
    assert!(project.set_node_folds(&selection, true));
    assert!(!project.set_node_folds(&selection, true));
    assert_eq!(project.folded_nodes, BTreeSet::from([1, 2]));
    assert!(project.set_node_folds(&BTreeSet::from([1]), false));
    assert_eq!(project.folded_nodes, BTreeSet::from([2]));
    assert!(project.toggle_node_fold(1));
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
fn fold_state_metadata_limit_and_stale_compaction() {
    let mut project = grid(4);
    let maximum = nodes::model::MAX_NODES as NodeId;
    project.graph.next_id = maximum + 11;
    project.folded_nodes = (10..=maximum + 10).collect();
    assert!(project.validate().is_err());

    // A valid set at capacity may contain stale past IDs. Folding a live
    // selection prunes them once rather than overflowing the metadata limit.
    project.folded_nodes = (5..maximum + 5).collect();
    assert_eq!(project.folded_nodes.len(), nodes::model::MAX_NODES);
    assert!(project.validate().is_ok());
    assert!(project.set_node_folds(&BTreeSet::from([0, 1]), true));
    assert_eq!(project.folded_nodes, BTreeSet::from([0, 1]));
    assert!(project.validate().is_ok());
}

#[test]
fn fold_state_10000_node_layout_is_repeatable_and_graph_only_positions_change() {
    let mut project = grid(10_000);
    let selected = (0..10_000).filter(|id| id % 3 == 1).collect();
    assert!(project.set_node_folds(&selected, true));
    assert_eq!(project.folded_nodes, selected);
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
    // Reuse the canvas with the same IDs in another document: no session leak.
    project = grid(1_000);
    canvas.restore_graph(&project.graph);
    frame(&ctx, &mut canvas, &mut project, egui::Modifiers::NONE, vec![]);
    assert!(project.folded_nodes.is_empty());
}

#[test]
fn fold_state_layout_removes_inverted_one_to_one_crossings() {
    const ROWS: usize = 512;
    let mut project = grid(ROWS * 2);
    let number = project.graph.nodes[0].clone();
    let add = project.graph.nodes[1].clone();
    for (i, node) in project.graph.nodes.iter_mut().enumerate() {
        if i < ROWS {
            *node = number.clone();
            node.position = [60., i as f32 * 200.];
        } else {
            let row = i - ROWS;
            *node = add.clone();
            node.inputs.insert("a".into(), row as NodeId);
            node.position = [360., (ROWS - 1 - row) as f32 * 200.];
        }
        node.id = i as NodeId;
    }
    let selected: BTreeSet<_> = (ROWS as NodeId..(ROWS * 2) as NodeId).collect();
    assert!(project.set_node_folds(&selected, true));
    assert!(project.validate().is_ok());
    let count_crossings = |project: &Project| {
        // In a two-column one-to-one graph, each inversion of endpoint row
        // order is exactly one crossing of the straight monotone wiring.
        let mut count = 0;
        for (i, left) in project.graph.nodes[ROWS..].iter().enumerate() {
            for right in &project.graph.nodes[ROWS + i + 1..] {
                if left.position[1] > right.position[1] {
                    count += 1;
                }
            }
        }
        count
    };
    assert_eq!(count_crossings(&project), ROWS * (ROWS - 1) / 2);
    GraphCanvas::default().auto_arrange(&mut project);
    assert_eq!(count_crossings(&project), 0);
    for (row, node) in project.graph.nodes[ROWS..].iter().enumerate() {
        assert_eq!(node.inputs["a"], row as NodeId);
    }
}

#[test]
#[ignore = "manual layout and fold metadata CPU benchmark; no performance threshold"]
fn fold_state_benchmark_large_graph() {
    use std::{hint::black_box, time::Instant};
    for count in [1_000, 10_000] {
        let expanded = grid(count);
        let mut folded = expanded.clone();
        let selected: BTreeSet<_> = folded.graph.nodes.iter().map(|node| node.id).collect();
        folded.set_node_folds(&selected, true);
        for (label, fixture) in [("expanded", expanded), ("folded", folded)] {
            let mut samples = Vec::new();
            for _ in 0..20 {
                let mut project = fixture.clone();
                let mut canvas = GraphCanvas::default();
                let start = Instant::now();
                canvas.auto_arrange(black_box(&mut project));
                samples.push(start.elapsed());
                black_box(&project);
            }
            samples.sort_unstable();
            println!(
                "{label}: {count} nodes, layout p50={:?}, p95={:?}",
                samples[9], samples[18]
            );
        }
    }
}
