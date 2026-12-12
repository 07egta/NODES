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
