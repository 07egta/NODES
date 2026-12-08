//! Real headless canvas boundary fixtures; no GPU presentation or evaluator timing.
use super::*;
use nodes::model::{Tree, Value};
use std::{hint::black_box, time::Instant};

fn frame(
    ctx: &egui::Context,
    canvas: &mut GraphCanvas,
    project: &mut Project,
    evaluation: Option<&Evaluation>,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 800.))),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, project, evaluation, false);
            });
        },
    )
}

#[test]
fn offscreen_group_members_remain_selected_when_camera_moves() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut graph = Graph::default();
    let left = graph.add(NodeKind::Number, [100., 120.]).unwrap();
    let right = graph.add(NodeKind::Number, [2500., 120.]).unwrap();
    annotations::add_group(&mut graph, &[left, right], "boundary group").unwrap();
    let original_groups = graph.groups.clone();
    let mut project = Project::new("boundary group fixture", graph);
    project.pan = [0., 0.];
    project.zoom = 1.;
    frame(&ctx, &mut canvas, &mut project, None, vec![]);
    let rect = canvas.last_rect.unwrap();
    let bounds = group_rect(&project, &canvas.node_indices, &[left, right], rect).unwrap();
    assert!(bounds.intersects(rect));
    assert!(bounds.right() > rect.right());
    let at = bounds.min + egui::vec2(44., 12.);
    frame(
        &ctx,
        &mut canvas,
        &mut project,
        None,
        vec![egui::Event::PointerMoved(at)],
    );
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut canvas,
            &mut project,
            None,
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
    let expected = BTreeSet::from([left, right]);
    assert_eq!(canvas.selected, expected);
    project.pan = [-10_000., 0.];
    frame(
        &ctx,
        &mut canvas,
        &mut project,
        None,
        vec![egui::Event::PointerGone],
    );
    let rect = canvas.last_rect.unwrap();
    let hidden = group_rect(&project, &canvas.node_indices, &[left, right], rect).unwrap();
    assert!(!hidden.intersects(rect));
    assert_eq!(canvas.selected, expected);
    project.zoom = 0.75;
    project.pan = [-1700., 0.];
    frame(&ctx, &mut canvas, &mut project, None, vec![]);
    let rect = canvas.last_rect.unwrap();
    let returned = group_rect(&project, &canvas.node_indices, &[left, right], rect).unwrap();
    assert!(returned.intersects(rect));
    assert!(returned.left() < rect.left());
    assert_eq!(canvas.selected, expected);
    assert_eq!(project.graph.groups, original_groups);
    assert_eq!(project.graph.node(left).unwrap().position, [100., 120.]);
    assert_eq!(project.graph.node(right).unwrap().position, [2500., 120.]);
}

fn dense_edge_fixture(count: usize) -> (Graph, Evaluation) {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let template = graph.nodes[0].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let mut node = template.clone();
            node.id = i as NodeId;
            node.position = [(i % 100) as f32 * 300., (i / 100) as f32 * 180.];
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    assert!(graph.validate().is_ok());
    let mut evaluation = Evaluation::default();
    let mut dense = Tree::default();
    for branch in 0..8192 {
        dense.branches.insert(vec![branch], vec![Value::Number(1.)]);
    }
    // The right-edge columns exercise the original 28pt overscan while
    // keeping the rest of the scene sparse. The result tree is not evaluated
    // during the timing loop.
    for row in 0..6 {
        for col in [4, 5] {
            evaluation
                .outputs
                .insert((row * 100 + col) as NodeId, Ok(dense.clone()));
        }
    }
    (graph, evaluation)
}

/// Same fixture can be copied into the pinned baseline and registered as a
/// test module without the production change. Compare release builds on one
/// machine. Timings include draw and CPU tessellation, not GPU or OS display.
#[test]
#[ignore = "paired release CPU benchmark of clipped card text"]
fn benchmark_canvas_clipped_text() {
    for count in [1_000, 10_000] {
        let (graph, evaluation) = dense_edge_fixture(count);
        for zoom in [0.75, 1., 1.25] {
            let ctx = egui::Context::default();
            let mut canvas = GraphCanvas::default();
            let mut project = Project::new("edge benchmark", graph.clone());
            project.zoom = zoom;
            frame(&ctx, &mut canvas, &mut project, Some(&evaluation), vec![]);
            let width = canvas.last_rect.unwrap().width();
            let edge_x = if zoom < 1. { 1500. } else { 1200. };
            let mut samples = Vec::new();
            let mut shapes = 0;
            for index in 0..110 {
                project.pan = [width + 4. + (index % 24) as f32 - edge_x * zoom, 16.];
                let start = Instant::now();
                let output = frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    Some(&evaluation),
                    vec![],
                );
                let count = output.shapes.len();
                black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
                if index >= 10 {
                    samples.push(start.elapsed().as_secs_f64() * 1_000.);
                    shapes += count;
                }
            }
            samples.sort_unstable_by(f64::total_cmp);
            let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
            println!(
                "clipped-text nodes={count} zoom={zoom} frames={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} shapes_mean={:.1}",
                samples.len(),
                percentile(50),
                percentile(95),
                percentile(99),
                shapes as f64 / samples.len() as f64,
            );
        }
    }
}
