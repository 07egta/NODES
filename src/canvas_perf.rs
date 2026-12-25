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

/// Run with cargo test --release --locked --bin NODES3D canvas::perf::benchmark_canvas_pan -- --exact --ignored --nocapture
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

/// Run with cargo test --release --locked --bin NODES3D benchmark_canvas_pan_1000 -- --ignored --nocapture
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
    report_canvas_pan_with_layout(name, graph, evaluation, zoom, false);
}

fn report_canvas_pan_with_layout(
    name: &str,
    graph: Graph,
    evaluation: Option<&Evaluation>,
    zoom: f32,
    scalar_only: bool,
) {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    canvas.card_layout.scalar_only = scalar_only;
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
fn offscreen_selected_members_keep_crossing_group_visible() {
    fn has_group_fill(shape: &egui::Shape, bounds: egui::Rect, fill: egui::Color32) -> bool {
        match shape {
            egui::Shape::Rect(rect) => rect.rect == bounds && rect.fill == fill,
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .any(|shape| has_group_fill(shape, bounds, fill)),
            _ => false,
        }
    }

    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut graph = Graph::default();
    let left = graph.add(NodeKind::Number, [-10_000., 200.]).unwrap();
    let right = graph.add(NodeKind::Number, [10_000., 200.]).unwrap();
    super::annotations::add_group(&mut graph, &[left, right], "crossing group").unwrap();
    let [r, g, b] = graph.groups[0].color;
    let fill = egui::Color32::from_rgba_unmultiplied(r, g, b, 30);
    let selected: std::collections::BTreeSet<_> = [left, right].into_iter().collect();
    canvas.selected = selected.clone();
    let mut project = Project::new("offscreen group fixture", graph);

    for zoom in [1., 0.5] {
        project.zoom = zoom;
        for (pan, expected_count) in [([0., 0.], 0), ([10_000. * zoom, 0.], 1)] {
            project.pan = pan;
            let output = canvas_frame(&ctx, &mut canvas, &mut project, None);
            let rect = canvas.last_rect.unwrap();
            let visible = canvas
                .card_layout
                .visible(&project.graph.nodes, rect, pan, zoom);
            assert_eq!(visible.len(), expected_count);
            if expected_count == 1 {
                assert_eq!(project.graph.nodes[visible[0].0].id, left);
            }
            assert_eq!(canvas.selected, selected);
            let bounds =
                super::group_rect(&project, &canvas.node_indices, &[left, right], rect).unwrap();
            assert!(rect.intersects(bounds));
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| has_group_fill(&shape.shape, bounds, fill)),
                "a group spanning the canvas must remain painted"
            );
        }
    }
}

#[test]
#[ignore = "manual release benchmark of cached card enumeration and 10k canvas frames"]
fn benchmark_canvas_card_layout_10000() {
    for (count, columns) in [(1_000, 40), (10_000, 100)] {
        let graph = grid(count, columns);
        assert_eq!(graph.nodes.len(), count);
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
                "{count}-card-query zoom={zoom} scalar_p50_ms={:.3} scalar_p95_ms={:.3} cached_p50_ms={:.3} cached_p95_ms={:.3}",
                scalar[50], scalar[94], cached[50], cached[94]
            );

            let mut unwired = graph.clone();
            for node in &mut unwired.nodes {
                node.inputs.clear();
            }
            // Compare identical scene, camera path and detail mode. Only
            // visibility enumeration changes; this is not an A/B test of all
            // visual changes in the PR, nor a Windows/GPU utilization test.
            for (kind, fixture) in [("wired", &graph), ("unwired", &unwired)] {
                for (mode, scalar_only) in [("scalar", true), ("cached", false)] {
                    report_canvas_pan_with_layout(
                        &format!("{count}-{kind}-{mode}-zoom-{zoom}"),
                        fixture.clone(),
                        None,
                        zoom,
                        scalar_only,
                    );
                }
            }
        }
    }
}

#[test]
fn cached_card_layout_dense_view_preserves_graph_order() {
    let mut graph = grid(10_000, 100);
    for (i, node) in graph.nodes.iter_mut().enumerate() {
        node.position = [(i % 11) as f32, (i % 13) as f32];
    }
    graph.nodes.reverse();
    let rect = egui::Rect::from_min_size(egui::pos2(17., 41.), egui::vec2(1280., 800.));
    let mut layout = CardLayout::default();
    for zoom in [0.3, 0.5, 1.] {
        let actual = layout.visible(&graph.nodes, rect, [100., 100.], zoom);
        assert_eq!(actual.len(), graph.nodes.len());
        assert_eq!(actual, scalar_card_bounds(&graph, rect, [100., 100.], zoom));
    }
}

fn collect_grid_dots(
    shape: &egui::Shape,
    color: egui::Color32,
    radius: f32,
    dots: &mut Vec<egui::Pos2>,
) {
    match shape {
        egui::Shape::Circle(dot) => {
            if dot.fill == color && (dot.radius - radius).abs() < 0.0001 {
                dots.push(dot.center);
            }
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
fn card_culling_preserves_selected_ring_on_reentry() {
    fn has_ring(shape: &egui::Shape, bounds: egui::Rect) -> bool {
        match shape {
            egui::Shape::Rect(r) => r.rect == bounds && r.stroke.color == crate::theme::teal(),
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| has_ring(shape, bounds)),
            _ => false,
        }
    }

    let mut graph = Graph::default();
    let left = graph.add(NodeKind::Number, [-2000., 160.]).unwrap();
    let center = graph.add(NodeKind::Number, [80., 200.]).unwrap();
    let selected = std::collections::BTreeSet::from([left, center]);
    let mut project = Project::new("card-culling", graph);
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    canvas.selected.clone_from(&selected);
    for (pan, zoom) in [
        ([0., 0.], 1.),
        ([2000., 0.], 1.),
        ([0., 0.], 0.3),
        ([0., 0.], 1.),
    ] {
        project.pan = pan;
        project.zoom = zoom;
        let output = canvas_frame(&ctx, &mut canvas, &mut project, None);
        assert_eq!(canvas.selected, selected);
        let rect = canvas.last_rect.unwrap();
        for id in [left, center] {
            let node = project.graph.node(id).unwrap();
            let bounds = egui::Rect::from_min_size(
                to_screen(node.position, rect, pan, zoom),
                node_size(node) * zoom,
            );
            let ring = output
                .shapes
                .iter()
                .any(|shape| has_ring(&shape.shape, bounds));
            if bounds.intersects(rect) {
                assert!(ring, "selected card must reappear with its selection ring");
            } else if !bounds.expand(28.).intersects(rect) {
                assert!(
                    !ring,
                    "fully offscreen card must not submit its selection ring"
                );
            }
        }
    }
}

/// Alternating same-frame scalar/cached trials, with identical rendering and
/// continuous camera motion. CPU-only elapsed time (not process utilization
/// or native GPU frame latency). Run with --ignored --nocapture.
#[test]
#[ignore = "manual same-process scalar/cached headless canvas comparison"]
fn benchmark_canvas_card_frame_comparison() {
    for (count, columns) in [(1_000, 40), (10_000, 100)] {
        for wired in [false, true] {
            let mut graph = grid(count, columns);
            if !wired {
                for node in &mut graph.nodes {
                    node.inputs.clear();
                }
            }
            assert!(graph.validate().is_ok());
            let mut projects = [
                Project::new("scalar", graph.clone()),
                Project::new("cached", graph),
            ];
            let mut canvases = [GraphCanvas::default(), GraphCanvas::default()];
            canvases[0].card_layout.scalar_only = true;
            let contexts = [egui::Context::default(), egui::Context::default()];
            let mut elapsed = [Vec::new(), Vec::new()];
            let mut shape_counts = [0, 0];
            for frame in 0..100 {
                let phase = (frame % 40) as f32 / 20.;
                let zoom = 0.3 + 0.7 * (1. - (phase - 1.).abs());
                let pan = [26. - (frame % 30) as f32 * 29., 27.];
                // Alternate which variant goes first to reduce order bias.
                for i in [frame % 2, 1 - frame % 2] {
                    projects[i].pan = pan;
                    projects[i].zoom = zoom;
                    let started = Instant::now();
                    let output =
                        canvas_frame(&contexts[i], &mut canvases[i], &mut projects[i], None);
                    let shapes = output.shapes.len();
                    black_box(contexts[i].tessellate(output.shapes, output.pixels_per_point));
                    if frame >= 20 {
                        elapsed[i].push(started.elapsed().as_secs_f64() * 1_000.);
                        shape_counts[i] += shapes;
                    }
                }
            }
            for (i, mode) in ["scalar", "cached"].into_iter().enumerate() {
                let times = &mut elapsed[i];
                times.sort_unstable_by(f64::total_cmp);
                let n = times.len();
                let mean = times.iter().sum::<f64>() / n as f64;
                let p50 = times[n / 2];
                let p95 = times[(n * 95).div_ceil(100) - 1];
                let p99 = times[(n * 99).div_ceil(100) - 1];
                println!(
                    "card-frame nodes={count} wired={wired} mode={mode} frames={n} cpu_wall_mean_ms={mean:.3} p50_ms={p50:.3} p95_ms={p95:.3} p99_ms={p99:.3} shapes_per_frame={:.1}",
                    shape_counts[i] as f64 / n as f64
                );
            }
        }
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
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        assert!(!primitives.is_empty());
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
                            let color = crate::theme::grid_dot();
                            painter.circle_filled(egui::pos2(x, y), 0.8, color);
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
/// cargo test --release --locked --bin NODES3D benchmark_background_grid -- --ignored --nocapture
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

fn wire_fixture(index: usize) -> [egui::Pos2; 2] {
    let a = egui::pos2((index % 100) as f32 * 3., (index / 100) as f32 * 4.);
    [a, a + egui::vec2(300., 65.)]
}

// Independent legacy sampling formula: check bit-for-bit vertex equality.
fn legacy_wire_samples(a: egui::Pos2, b: egui::Pos2) -> [egui::Pos2; 41] {
    let handle = ((b.x - a.x).abs() * 0.5).clamp(40., 160.);
    let p1 = a + egui::vec2(handle, 0.);
    let p2 = b - egui::vec2(handle, 0.);
    std::array::from_fn(|i| {
        let t = i as f32 / 40.;
        let u = 1. - t;
        (a.to_vec2() * (u * u * u)
            + p1.to_vec2() * (3. * u * u * t)
            + p2.to_vec2() * (3. * u * t * t)
            + b.to_vec2() * (t * t * t))
            .to_pos2()
    })
}

#[test]
fn wire_cache_10000_incremental() {
    let mut cache = super::WireSampleCache::default();
    for (pass, expected) in [10_000, 0, 100].into_iter().enumerate() {
        let before = cache.generated;
        let started = Instant::now();
        for i in 0..10_000 {
            let [a, mut b] = wire_fixture(i);
            if pass == 2 && i % 100 == 0 {
                b.y += 0.5;
            }
            let mut scratch = None;
            let points = cache.get(super::wire_control_points(a, b), &mut scratch);
            for (actual, expected) in points.iter().zip(legacy_wire_samples(a, b)) {
                assert_eq!(actual.x.to_bits(), expected.x.to_bits());
                assert_eq!(actual.y.to_bits(), expected.y.to_bits());
            }
        }
        cache.finish_frame();
        let generated = cache.generated - before;
        assert_eq!(generated, expected);
        assert_eq!(cache.entries.len(), 10_000);
        println!(
            "wire_cache_10000 pass={pass} generated={generated} including_oracle_ms={:.3}",
            started.elapsed().as_secs_f64() * 1000.
        );
    }
    cache.finish_frame();
    assert!(cache.entries.is_empty());
}

#[test]
fn wire_cache_bounded_and_culling_conservative() {
    let mut cache = super::WireSampleCache::default();
    for i in 0..super::MAX_WIRE_SAMPLE_CACHE + 10 {
        let a = egui::pos2(i as f32, 0.);
        let b = a + egui::vec2(-100., 10.);
        let mut scratch = None;
        let controls = super::wire_control_points(a, b);
        assert_eq!(
            *cache.get(controls, &mut scratch),
            legacy_wire_samples(a, b)
        );
    }
    assert_eq!(cache.entries.len(), super::MAX_WIRE_SAMPLE_CACHE);
    let clip = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(800., 600.));
    for (a, b) in [
        (egui::pos2(-700., 40.), egui::pos2(-100., 100.)),
        (egui::pos2(1200., 30.), egui::pos2(900., 50.)),
    ] {
        assert!(!super::wire_control_bounds(super::wire_control_points(a, b)).intersects(clip));
    }
    for (a, b) in [
        (egui::pos2(-900., 100.), egui::pos2(900., 300.)),
        (egui::pos2(900., 100.), egui::pos2(-900., 300.)),
        (egui::pos2(810., 100.), egui::pos2(820., 100.)),
        (egui::pos2(40., 40.), egui::pos2(40., 40.)),
    ] {
        let bounds = super::wire_control_bounds(super::wire_control_points(a, b));
        assert!(bounds.intersects(clip));
        assert!(
            legacy_wire_samples(a, b)
                .iter()
                .all(|p| bounds.contains(*p))
        );
    }
}

/// Exact 10,000-edge canvas fixture, including native egui tessellation.
#[test]
#[ignore = "manual 10,000-edge canvas CPU benchmark"]
fn benchmark_canvas_wires_10000() {
    let graph = grid(10_100, 101);
    assert_eq!(
        graph.nodes.iter().map(|n| n.inputs.len()).sum::<usize>(),
        10_000
    );
    let mut evaluation = Evaluation::default();
    for node in &graph.nodes {
        evaluation.outputs.insert(node.id, Ok(Tree::default()));
    }
    report_canvas_pan("10k-empty-wires-pan", graph.clone(), Some(&evaluation), 0.3);
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut project = Project::new("10k-empty-wires-stationary", graph);
    project.zoom = 0.3;
    let mut elapsed = Vec::new();
    for frame in 0..90 {
        let started = Instant::now();
        let output = canvas_frame(&ctx, &mut canvas, &mut project, Some(&evaluation));
        black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
        if frame >= 10 {
            elapsed.push(started.elapsed().as_secs_f64() * 1000.);
        }
    }
    elapsed.sort_unstable_by(f64::total_cmp);
    println!(
        "10k-empty-wires-stationary p50_ms={:.3} p95_ms={:.3} generated={} cached={}",
        elapsed[elapsed.len() / 2],
        elapsed[(elapsed.len() * 95).div_ceil(100) - 1],
        canvas.wire_samples.generated,
        canvas.wire_samples.entries.len()
    );

    // Isolate sampling cost from egui drawing and graph traversal.
    let mut cache = super::WireSampleCache::default();
    let mut baseline = Vec::new();
    let mut cached = Vec::new();
    for _ in 0..30 {
        let started = Instant::now();
        for i in 0..10_000 {
            let [a, b] = wire_fixture(i);
            black_box(legacy_wire_samples(black_box(a), black_box(b)));
        }
        baseline.push(started.elapsed().as_secs_f64() * 1000.);
        let started = Instant::now();
        for i in 0..10_000 {
            let [a, b] = wire_fixture(i);
            let mut scratch = None;
            black_box(cache.get(super::wire_control_points(a, b), &mut scratch));
        }
        cache.finish_frame();
        cached.push(started.elapsed().as_secs_f64() * 1000.);
    }
    baseline.sort_unstable_by(f64::total_cmp);
    cached.sort_unstable_by(f64::total_cmp);
    println!(
        "10k-sample-only legacy_p50_ms={:.3} cached_p50_ms={:.3}",
        baseline[baseline.len() / 2],
        cached[cached.len() / 2]
    );
}
