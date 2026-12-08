use super::{GraphCanvas, NodeId, NodeKind, Project};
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

fn collect_grid_dots(
    shape: &egui::Shape,
    color: egui::Color32,
    radius: f32,
    dots: &mut Vec<egui::Pos2>,
) {
    match shape {
        egui::Shape::Circle(dot)
            if dot.fill == color && (dot.radius - radius).abs() < 0.0001 =>
        {
            dots.push(dot.center);
        }
        egui::Shape::Vec(children) => {
            for child in children {
                collect_grid_dots(child, color, radius, dots);
            }
        }
        _ => {}
    }
}

#[test]
fn background_grid_display_fixture() {
    crate::theme::set_mode(crate::theme::Mode::Melt);
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas {
        hide_minimap: true,
        ..GraphCanvas::default()
    };
    let mut project = Project::new("background grid display", Graph::default());
    project.pan = [3.0, -5.0];
    // The old background disappeared at 25%; all three levels now share
    // exactly the same 24-point visible grid at these transition samples.
    for zoom in [0.25, 0.5, 1.0] {
        project.zoom = zoom;
        let output = canvas_frame(&ctx, &mut canvas, &mut project, None);
        let rect = canvas.last_rect.unwrap();
        let radius = 0.8_f32.max(1.0 / output.pixels_per_point.max(0.5));
        let color = crate::theme::grid_dot();
        let mut actual = Vec::new();
        for shape in &output.shapes {
            collect_grid_dots(&shape.shape, color, radius, &mut actual);
        }
        let mut expected = Vec::new();
        let mut x = rect.left() + 3.0;
        while x < rect.right() {
            let mut y = rect.top() + 19.0;
            while y < rect.bottom() {
                expected.push(egui::pos2(x, y));
                y += 24.0;
            }
            x += 24.0;
        }
        assert!(!expected.is_empty());
        assert_eq!(actual, expected, "zoom {zoom}");
        assert_eq!(project.pan, [3.0, -5.0]);
        assert_eq!(project.zoom, zoom);
        assert_eq!(super::GRID, 24.0);
        assert!(!ctx.tessellate(output.shapes, output.pixels_per_point).is_empty());
    }

    canvas.hide_grid = true;
    let output = canvas_frame(&ctx, &mut canvas, &mut project, None);
    let radius = 0.8_f32.max(1.0 / output.pixels_per_point.max(0.5));
    let mut hidden = Vec::new();
    for shape in &output.shapes {
        collect_grid_dots(&shape.shape, crate::theme::grid_dot(), radius, &mut hidden);
    }
    assert!(hidden.is_empty());
}

fn background_grid_frame(
    ctx: &egui::Context,
    rect: egui::Rect,
    pan: [f32; 2],
    zoom: f32,
    adaptive: bool,
) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(rect),
        ..Default::default()
    };
    ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0, crate::theme::canvas_bg());
            if adaptive {
                super::background_grid::paint(&painter, rect, pan, zoom, ctx.pixels_per_point());
            } else {
                // Pinned legacy display loop, identical spacing and radius.
                let spacing = super::GRID * zoom;
                if spacing >= 8.0 {
                    let mut x = rect.left() + pan[0].rem_euclid(spacing);
                    while x < rect.right() {
                        let mut y = rect.top() + pan[1].rem_euclid(spacing);
                        while y < rect.bottom() {
                            painter.circle_filled(
                                egui::pos2(x, y),
                                0.8,
                                crate::theme::grid_dot(),
                            );
                            y += spacing;
                        }
                        x += spacing;
                    }
                }
            }
        });
    })
}

/// Compare only background painting and egui CPU tessellation, not GPU FPS.
/// cargo test --release --locked --bin NODES benchmark_background_grid -- --ignored --nocapture
#[test]
#[ignore = "manual release background grid CPU benchmark"]
fn benchmark_background_grid() {
    crate::theme::set_mode(crate::theme::Mode::Melt);
    for size in [egui::vec2(1280.0, 800.0), egui::vec2(3840.0, 2160.0)] {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for zoom in [0.25, 0.35, 0.5, 0.75, 1.0, 2.0] {
            for adaptive in [false, true] {
                let ctx = egui::Context::default();
                let mut times = Vec::new();
                let mut shapes = 0;
                for frame in 0..36 {
                    let pan = [3.0 + frame as f32 * 0.375, -5.0];
                    let start = Instant::now();
                    let output = background_grid_frame(&ctx, rect, pan, zoom, adaptive);
                    let count = output.shapes.len();
                    black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
                    if frame >= 6 {
                        times.push(start.elapsed().as_secs_f64() * 1_000.0);
                        shapes += count;
                    }
                }
                times.sort_unstable_by(f64::total_cmp);
                let median = times[times.len() / 2];
                let p95 = times[(times.len() * 95).div_ceil(100) - 1];
                println!(
                    "grid {size:?} zoom={zoom:.2} adaptive={adaptive} p50_ms={median:.3} p95_ms={p95:.3} shapes_per_frame={:.1}",
                    shapes as f64 / times.len() as f64
                );
            }
        }
    }
}
