use super::*;
use std::{hint::black_box, sync::Arc, time::Instant};

fn graph_with_nodes(count: usize) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let template = graph.nodes[0].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let mut node = template.clone();
            node.id = i as NodeId;
            node.position = [(i % 100) as f32 * 300., (i / 100) as f32 * 165.];
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    graph
}

fn drawing(graph: &Graph) -> MinimapDrawing {
    MinimapDrawing::new(
        &graph.nodes,
        &BTreeSet::new(),
        Rect::from_min_size(Pos2::ZERO, egui::vec2(138., 80.)),
        theme::is_dark(),
        1.,
        TessellationOptions::default(),
    )
    .unwrap()
}

fn observed_match(graph: &Graph, cached: &MinimapDrawing) -> bool {
    let mut check = MinimapNodeCheck::new(Some(cached), graph.nodes.len());
    for node in &graph.nodes {
        check.observe(node);
    }
    check.matches()
}

#[test]
fn minimap_cache_observation_matches_exact_snapshot() {
    let mut graph = graph_with_nodes(10_000);
    let cached = drawing(&graph);
    assert!(observed_match(&graph, &cached));
    let mut partial = MinimapNodeCheck::new(Some(&cached), graph.nodes.len());
    partial.observe(&graph.nodes[0]);
    assert!(!partial.matches());

    graph.nodes[9_999].name.push('!');
    assert!(observed_match(&graph, &cached));
    graph.nodes[9_999].position[1] += 1.;
    assert!(!observed_match(&graph, &cached));
    graph.nodes[9_999].position[1] -= 1.;
    assert!(observed_match(&graph, &cached));

    graph.nodes.swap(0, 9_999);
    assert!(!observed_match(&graph, &cached));
    graph.nodes.swap(0, 9_999);
    graph.nodes[0].kind = NodeKind::Reroute;
    assert!(!observed_match(&graph, &cached));
    graph.nodes[0].kind = NodeKind::Number;
    assert!(observed_match(&graph, &cached));

    let added = graph.add(NodeKind::Number, [-500., -300.]).unwrap();
    assert!(!observed_match(&graph, &cached));
    graph.remove(added);
    assert!(observed_match(&graph, &cached));
    graph.nodes.pop();
    assert!(!observed_match(&graph, &cached));
}

fn frame(ctx: &egui::Context, canvas: &mut GraphCanvas, project: &mut Project) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            canvas.show(ui, project, None, false);
        });
    });
}

fn mesh(canvas: &GraphCanvas) -> Arc<egui::Mesh> {
    match &canvas.minimap.as_ref().unwrap().shape {
        Shape::Mesh(mesh) => mesh.clone(),
        _ => panic!("minimap should be a mesh"),
    }
}

fn assert_current_snapshot(canvas: &GraphCanvas, project: &Project) {
    let cached = canvas.minimap.as_ref().unwrap();
    assert!(
        project
            .graph
            .nodes
            .iter()
            .map(MinimapNode::from)
            .eq(cached.nodes.iter().copied())
    );
    assert_eq!(cached.selected, canvas.selected);
    let bounds = project.graph.nodes.iter().fold(Rect::NOTHING, |bounds, node| {
        bounds.union(Rect::from_min_size(node.position.into(), node_size(node)))
    });
    assert_eq!(cached.bounds, bounds);
}

#[test]
fn minimap_cache_real_frames_reuse_and_invalidate() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut project = Project::new("minimap", graph_with_nodes(12));
    project.zoom = 1.;
    project.pan = [0., 0.];
    frame(&ctx, &mut canvas, &mut project);
    let initial = mesh(&canvas);
    for _ in 0..3 {
        frame(&ctx, &mut canvas, &mut project);
        assert!(Arc::ptr_eq(&initial, &mesh(&canvas)));
    }

    project.pan = [100., -50.];
    project.zoom = 0.5;
    frame(&ctx, &mut canvas, &mut project);
    assert!(Arc::ptr_eq(&initial, &mesh(&canvas)));
    assert_current_snapshot(&canvas, &project);

    canvas.select_only(project.graph.nodes[0].id);
    frame(&ctx, &mut canvas, &mut project);
    let selected = mesh(&canvas);
    assert!(!Arc::ptr_eq(&initial, &selected));
    assert_current_snapshot(&canvas, &project);

    let added = project.graph.add(NodeKind::Reroute, [-400., -600.]).unwrap();
    frame(&ctx, &mut canvas, &mut project);
    let after_add = mesh(&canvas);
    assert!(!Arc::ptr_eq(&selected, &after_add));
    assert_current_snapshot(&canvas, &project);

    project.graph.remove(added);
    frame(&ctx, &mut canvas, &mut project);
    let after_remove = mesh(&canvas);
    assert!(!Arc::ptr_eq(&after_add, &after_remove));
    assert_current_snapshot(&canvas, &project);

    // Even an off-screen direct mutation, without any UI event or graph
    // revision, must invalidate the old drawing when the map is visible again.
    canvas.hide_minimap = true;
    project.graph.nodes[11].position[1] += 400.;
    frame(&ctx, &mut canvas, &mut project);
    canvas.hide_minimap = false;
    frame(&ctx, &mut canvas, &mut project);
    let after_move = mesh(&canvas);
    assert!(!Arc::ptr_eq(&after_remove, &after_move));
    assert_current_snapshot(&canvas, &project);

    // Replacing the graph with the same number and order of IDs cannot hide
    // a geometry change; explicit restoration also discards cached geometry.
    let mut replacement = project.graph.clone();
    replacement.nodes[0].position[0] -= 500.;
    project.graph = replacement;
    frame(&ctx, &mut canvas, &mut project);
    let after_replace = mesh(&canvas);
    assert!(!Arc::ptr_eq(&after_move, &after_replace));
    assert_current_snapshot(&canvas, &project);

    canvas.restore_graph(&project.graph);
    assert!(canvas.minimap.is_none());
    frame(&ctx, &mut canvas, &mut project);
    assert!(!Arc::ptr_eq(&after_replace, &mesh(&canvas)));
    assert_current_snapshot(&canvas, &project);
}

// Compare the real exact snapshot check with the same card-bounds traversal
// in both variants. No timing threshold: scheduler noise must not fail CI.
// This isolates cache validation, not GPU rendering or full-frame latency.
fn validation_pass(graph: &Graph, cached: &MinimapDrawing, fused: bool) -> (usize, bool) {
    let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.));
    let mut check = MinimapNodeCheck::new(fused.then_some(cached), graph.nodes.len());
    let visible = graph
        .nodes
        .iter()
        .filter(|node| {
            if fused {
                check.observe(node);
            }
            Rect::from_min_size(
                to_screen(node.position, canvas, [0., 0.], 1.),
                node_size(node),
            )
            .expand(28.)
            .intersects(canvas)
        })
        .count();
    let matches = if fused {
        check.matches()
    } else {
        graph.nodes.len() == cached.nodes.len()
            && graph
                .nodes
                .iter()
                .map(MinimapNode::from)
                .eq(cached.nodes.iter().copied())
    };
    (visible, matches)
}

#[test]
#[ignore = "manual release timing of minimap snapshot validation"]
fn benchmark_minimap_cache_validation() {
    const ITERATIONS: u128 = 128;
    for count in [1_000, 10_000] {
        let graph = graph_with_nodes(count);
        let cached = drawing(&graph);
        let expected = validation_pass(&graph, &cached, false);
        assert_eq!(validation_pass(&graph, &cached, true), expected);
        assert!(expected.1);
        let mut stock = Vec::new();
        let mut fused = Vec::new();
        for sample in 0..7 {
            for candidate in [sample % 2 == 0, sample % 2 != 0] {
                let start = Instant::now();
                for _ in 0..ITERATIONS {
                    black_box(validation_pass(
                        black_box(&graph),
                        black_box(&cached),
                        black_box(candidate),
                    ));
                }
                let nanos = start.elapsed().as_nanos() / ITERATIONS;
                if candidate {
                    fused.push(nanos);
                } else {
                    stock.push(nanos);
                }
            }
        }
        stock.sort_unstable();
        fused.sort_unstable();
        println!(
            "minimap {count} nodes: stock={} ns/update, fused={} ns/update (median of 7; 128 iterations each; CPU validation only)",
            stock[3], fused[3]
        );
    }
}
