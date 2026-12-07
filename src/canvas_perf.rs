use super::{CardLayout, GraphCanvas, NodeId, NodeKind, Project, node_size, to_screen};
use eframe::egui;
use nodes::{
    engine::Evaluation,
    model::{Graph, Tree, Value},
};
use std::{hint::black_box, time::Instant};

fn canvas_frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    evaluation: Option<&Evaluation>,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280., 800.),
        )),
        ..Default::default()
    };
    ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            canvas.show(ui, project, evaluation, false);
        });
    })
}

fn grid(count: usize, columns: usize) -> Graph {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let number = graph.nodes[0].clone();
    let add = graph.nodes[1].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let mut node = if i % columns == 0 {
                number.clone()
            } else {
                let mut node = add.clone();
                node.inputs.insert("a".into(), (i - 1) as NodeId);
                node
            };
            node.id = i as NodeId;
            node.position = [(i % columns) as f32 * 300., (i / columns) as f32 * 165.];
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    graph
}

fn long_empty_wires() -> (Graph, Evaluation) {
    let mut graph = Graph::default();
    let mut evaluation = Evaluation::default();
    for row in 0..12 {
        let y = row as f32 * 58.;
        let source = graph.add(NodeKind::Number, [-50_000., y]).unwrap();
        let destination = graph.add(NodeKind::Add, [50_000., y]).unwrap();
        graph.connect(source, destination, "a").unwrap();
        evaluation.outputs.insert(source, Ok(Tree::default()));
    }
    (graph, evaluation)
}

/// Run with cargo test --release --locked --bin NODES canvas::perf::benchmark_canvas_pan -- --exact --ignored --nocapture
#[test]
#[ignore = "manual release benchmark of egui canvas drawing and tessellation"]
fn benchmark_canvas_pan() {
    let (long_graph, evaluation) = long_empty_wires();
    let mut dense_tree_evaluation = Evaluation::default();
    let mut dense_tree = Tree::default();
    for branch in 0..16_384 {
        dense_tree
            .branches
            .insert(vec![branch], vec![Value::Number(1.)]);
    }
    for node in &long_graph.nodes {
        if node.kind == NodeKind::Number {
            dense_tree_evaluation
                .outputs
                .insert(node.id, Ok(dense_tree.clone()));
        }
    }
    let scenarios = [
        ("small-grid", grid(60, 12), None),
        ("large-grid", grid(12_000, 120), None),
        ("long-empty-wires", long_graph.clone(), Some(&evaluation)),
        (
            "large-data-tree-wires",
            long_graph,
            Some(&dense_tree_evaluation),
        ),
    ];
    for (name, graph, evaluation) in scenarios {
        report_canvas_pan(name, graph, evaluation, 1.);
    }
}

/// Run with cargo test --release --locked --bin NODES benchmark_canvas_pan_1000 -- --ignored --nocapture
/// Measures headless CPU drawing and tessellation only; different zoom levels
/// show different numbers of nodes, so these rows are not an equal-coverage LOD comparison.
#[test]
#[ignore = "manual 1,000-node canvas benchmark for issue #33"]
fn benchmark_canvas_pan_1000() {
    let graph = grid(1_000, 40);
    assert_eq!(graph.nodes.len(), 1_000);
    assert_eq!(
        graph
            .nodes
            .iter()
            .map(|node| node.inputs.len())
            .sum::<usize>(),
        975
    );
    assert!(graph.validate().is_ok());
    for (name, zoom) in [
        ("issue-33-grid-full-1.00", 1.),
        ("issue-33-grid-header-0.50", 0.5),
        ("issue-33-grid-shape-0.30", 0.3),
    ] {
        report_canvas_pan(name, graph.clone(), None, zoom);
    }
}

fn report_canvas_pan(name: &str, graph: Graph, evaluation: Option<&Evaluation>, zoom: f32) {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut project = Project::new(name, graph);
    project.zoom = zoom;
    let mut elapsed = Vec::new();
    let mut shape_count = 0;
    for frame in 0..90 {
        project.pan = [26. - (frame % 30) as f32 * 29., 27.];
        let started = Instant::now();
        let output = canvas_frame(&ctx, &mut canvas, &mut project, evaluation);
        let shapes = output.shapes.len();
        black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
        if frame >= 10 {
            elapsed.push(started.elapsed().as_secs_f64() * 1_000.);
            shape_count += shapes;
        }
    }
    elapsed.sort_unstable_by(f64::total_cmp);
    let median = elapsed[elapsed.len() / 2];
    let p95 = elapsed[(elapsed.len() * 95).div_ceil(100) - 1];
    let p99 = elapsed[(elapsed.len() * 99).div_ceil(100) - 1];
    println!(
        "{name} nodes={} frames={} p50_ms={median:.3} p95_ms={p95:.3} p99_ms={p99:.3} cpu_frame_capacity_fps={:.1} shapes_per_frame={:.1}",
        project.graph.nodes.len(),
        elapsed.len(),
        1000. / median.max(f64::MIN_POSITIVE),
        shape_count as f64 / elapsed.len() as f64
    );
}

fn scalar_card_bounds(
    graph: &Graph,
    rect: egui::Rect,
    pan: [f32; 2],
    zoom: f32,
) -> Vec<(usize, egui::Rect)> {
    graph
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let bounds = egui::Rect::from_min_size(
                to_screen(node.position, rect, pan, zoom),
                node_size(node) * zoom,
            );
            bounds
                .expand(28.)
                .intersects(rect)
                .then_some((index, bounds))
        })
        .collect()
}

#[test]
fn cached_card_layout_matches_scalar_10000() {
    let mut graph = grid(10_000, 100);
    let rect = egui::Rect::from_min_size(egui::pos2(17., 41.), egui::vec2(1280., 800.));
    let mut layout = CardLayout::default();
    for zoom in [0.1, 0.3, 0.38, 0.5, 0.62, 1., 3.] {
        for pan in [[0., 0.], [-6200.5, -921.25], [1e6, -1e6], [218., 28.]] {
            assert_eq!(
                layout.visible(&graph.nodes, rect, pan, zoom),
                scalar_card_bounds(&graph, rect, pan, zoom)
            );
        }
    }
    // Replacement with the same count, movement, reorder, changed dimensions,
    // coincident coordinates, deletion, and exact expanded-rect edge contact.
    graph.nodes[0].position = [1280. + 28., 0.];
    graph.nodes[1].position = [-218. - 28., 0.];
    graph.nodes[2].position = [0., -28.];
    graph.nodes[3].kind = NodeKind::Reroute;
    graph.nodes.swap(0, 9999);
    graph.nodes[4].position = graph.nodes[5].position;
    assert_eq!(
        layout.visible(&graph.nodes, rect, [0., 0.], 1.),
        scalar_card_bounds(&graph, rect, [0., 0.], 1.)
    );
    graph.nodes.pop();
    assert_eq!(
        layout.visible(&graph.nodes, rect, [0., 0.], 1.),
        scalar_card_bounds(&graph, rect, [0., 0.], 1.)
    );
    // Very tall and very wide fixtures exercise the alternative search axis.
    for columns in [1, 10_000] {
        let graph = grid(10_000, columns);
        assert_eq!(
            layout.visible(&graph.nodes, rect, [0., 0.], 0.5),
            scalar_card_bounds(&graph, rect, [0., 0.], 0.5)
        );
    }
    assert!(layout.visible(&[], rect, [0., 0.], 1.).is_empty());
}

#[test]
#[ignore = "manual release benchmark of cached card enumeration and 10k canvas frames"]
fn benchmark_canvas_card_layout_10000() {
    let graph = grid(10_000, 100);
    assert_eq!(graph.nodes.len(), 10_000);
    assert!(graph.validate().is_ok());
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 800.));
    let mut layout = CardLayout::default();
    for zoom in [0.3, 0.5, 1.] {
        let mut scalar = Vec::new();
        let mut cached = Vec::new();
        for frame in 0..110 {
            let pan = [-500. - (frame % 50) as f32 * 97., -300.];
            let started = Instant::now();
            let expected = black_box(scalar_card_bounds(&graph, rect, pan, zoom));
            let scalar_time = started.elapsed();
            let started = Instant::now();
            let actual = black_box(layout.visible(&graph.nodes, rect, pan, zoom));
            let cached_time = started.elapsed();
            assert_eq!(actual, expected);
            if frame >= 10 {
                scalar.push(scalar_time.as_secs_f64() * 1_000.);
                cached.push(cached_time.as_secs_f64() * 1_000.);
            }
        }
        scalar.sort_unstable_by(f64::total_cmp);
        cached.sort_unstable_by(f64::total_cmp);
        println!(
            "10k-card-query zoom={zoom} scalar_p50_ms={:.3} scalar_p95_ms={:.3} cached_p50_ms={:.3} cached_p95_ms={:.3}",
            scalar[50], scalar[94], cached[50], cached[94]
        );
        report_canvas_pan("10k-wired", graph.clone(), None, zoom);
        let mut unwired = graph.clone();
        for node in &mut unwired.nodes {
            node.inputs.clear();
        }
        report_canvas_pan("10k-unwired", unwired, None, zoom);
    }
}
