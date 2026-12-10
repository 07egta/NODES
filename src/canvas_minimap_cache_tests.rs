use super::*;
use std::{hint::black_box, sync::Arc, time::Instant};

fn graph(count: usize) -> Graph {
    let mut graph = Graph::default();
    for i in 0..count {
        graph
            .add(
                NodeKind::Reroute,
                [(i % 100) as f32 * 90., (i / 100) as f32 * 90.],
            )
            .unwrap();
    }
    graph
}

fn frame(ctx: &egui::Context, canvas: &mut GraphCanvas, project: &mut Project) {
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, project, None, false);
            });
        },
    );
}

fn mesh(canvas: &GraphCanvas) -> Arc<egui::Mesh> {
    match &canvas.minimap.as_ref().unwrap().shape {
        Shape::Mesh(mesh) => mesh.clone(),
        _ => panic!("expected cached minimap mesh"),
    }
}

fn check(nodes: &[Node], cached: Option<&[MinimapNode]>) -> bool {
    let mut observation = MinimapNodeCheck::new(cached, nodes.len());
    for node in nodes {
        observation.observe(node);
    }
    observation.matches()
}

#[test]
fn minimap_cache_exact_observation_and_incomplete_walk() {
    let mut graph = graph(1_000);
    let cached: Vec<_> = graph.nodes.iter().map(MinimapNode::from).collect();
    assert!(check(&graph.nodes, Some(&cached)));
    assert!(!check(&graph.nodes, None));

    let mut partial = MinimapNodeCheck::new(Some(&cached), graph.nodes.len());
    for node in &graph.nodes[..999] {
        partial.observe(node);
    }
    assert!(!partial.matches());

    let mut excess = MinimapNodeCheck::new(Some(&cached), graph.nodes.len());
    for node in &graph.nodes {
        excess.observe(node);
    }
    excess.observe(&graph.nodes[0]);
    assert!(!excess.matches());

    graph.nodes[999].position[0] += 12.;
    assert!(!check(&graph.nodes, Some(&cached)));
    graph.nodes[999].position = cached[999].position;
    graph.nodes.swap(0, 999);
    assert!(!check(&graph.nodes, Some(&cached)));
    graph.nodes.swap(0, 999);
    graph.nodes[999].kind = NodeKind::Number;
    assert!(!check(&graph.nodes, Some(&cached)));
    graph.nodes[999].kind = cached[999].kind;
    graph.nodes.pop();
    assert!(!check(&graph.nodes, Some(&cached)));
}

#[test]
fn minimap_cache_frames_reuse_and_invalidate_without_stale_nodes() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut project = Project::new("minimap cache", graph(12));
    frame(&ctx, &mut canvas, &mut project);
    let first = mesh(&canvas);

    project.pan = [34., -55.];
    project.zoom = 0.75;
    frame(&ctx, &mut canvas, &mut project);
    assert!(Arc::ptr_eq(&first, &mesh(&canvas)));

    let id = project.graph.add(NodeKind::Number, [-900., 100.]).unwrap();
    frame(&ctx, &mut canvas, &mut project);
    let added = mesh(&canvas);
    assert!(!Arc::ptr_eq(&first, &added));
    assert_eq!(canvas.minimap.as_ref().unwrap().nodes.len(), 13);

    project.graph.node_mut(id).unwrap().position = [-2_000., 200.];
    frame(&ctx, &mut canvas, &mut project);
    let moved = mesh(&canvas);
    assert!(!Arc::ptr_eq(&added, &moved));
    assert_eq!(canvas.minimap.as_ref().unwrap().bounds.min.x, -2_000.);

    canvas.select_only(id);
    frame(&ctx, &mut canvas, &mut project);
    let selected = mesh(&canvas);
    assert!(!Arc::ptr_eq(&moved, &selected));

    project.graph.remove(id);
    canvas.selected.clear();
    frame(&ctx, &mut canvas, &mut project);
    let removed = mesh(&canvas);
    assert!(!Arc::ptr_eq(&selected, &removed));
    assert_eq!(canvas.minimap.as_ref().unwrap().nodes.len(), 12);

    // Same IDs and count, but a different graph and extent.
    let mut replacement = graph(12);
    replacement.nodes[11].position = [9_000., 20.];
    project.graph = replacement;
    frame(&ctx, &mut canvas, &mut project);
    let switched = mesh(&canvas);
    assert!(!Arc::ptr_eq(&removed, &switched));
    assert_eq!(canvas.minimap.as_ref().unwrap().bounds.max.x, 9_034.);

    // While hidden there is no observation; reopening must check actual nodes.
    canvas.hide_minimap = true;
    project.graph.nodes[0].position = [-8_000., 0.];
    frame(&ctx, &mut canvas, &mut project);
    canvas.hide_minimap = false;
    frame(&ctx, &mut canvas, &mut project);
    let reopened = mesh(&canvas);
    assert!(!Arc::ptr_eq(&switched, &reopened));
    assert_eq!(canvas.minimap.as_ref().unwrap().bounds.min.x, -8_000.);

    canvas.restore_graph(&project.graph);
    assert!(canvas.minimap.is_none());
    frame(&ctx, &mut canvas, &mut project);
    assert!(!Arc::ptr_eq(&reopened, &mesh(&canvas)));
}

#[test]
fn minimap_cache_distinguishes_dark_palettes() {
    let ctx = egui::Context::default();
    let mut canvas = GraphCanvas::default();
    let mut project = Project::new("minimap palette", graph(12));
    let previous = theme::mode();
    theme::set_mode(theme::Mode::Melt);
    frame(&ctx, &mut canvas, &mut project);
    let melt = mesh(&canvas);
    theme::set_mode(theme::Mode::Dark);
    frame(&ctx, &mut canvas, &mut project);
    let dark = mesh(&canvas);
    theme::set_mode(previous);
    assert!(!Arc::ptr_eq(&melt, &dark));
}

/// Reproduce the old separate equality traversal versus the actual fused
/// observation in the already-required ordered walk. Both measure CPU-only
/// validation plus the same fanout-like node read, not GPU frame rendering.
/// cargo test --release --locked --bin NODES benchmark_minimap_validation -- --ignored --nocapture
#[test]
#[ignore = "manual release minimap validation benchmark"]
fn benchmark_minimap_validation() {
    for count in [100, 1_000, 10_000] {
        let graph = graph(count);
        let nodes = graph.nodes.as_slice();
        let cached: Vec<_> = nodes.iter().map(MinimapNode::from).collect();
        let old = || {
            let mut links = 0;
            for node in black_box(nodes) {
                links += black_box(node.inputs.len());
            }
            let same =
                black_box(nodes)
                    .iter()
                    .map(MinimapNode::from)
                    .eq(black_box(cached.as_slice()).iter().copied());
            black_box((links, same))
        };
        let fused = || {
            let mut links = 0;
            let mut observation =
                MinimapNodeCheck::new(Some(black_box(cached.as_slice())), nodes.len());
            for node in black_box(nodes) {
                observation.observe(node);
                links += black_box(node.inputs.len());
            }
            black_box((links, observation.matches()))
        };
        assert_eq!(old(), fused());
        for _ in 0..100 {
            old();
            fused();
        }
        let mut before = Vec::new();
        let mut after = Vec::new();
        let iterations = 200;
        for sample in 0..21 {
            let mut measure = |baseline| {
                let start = Instant::now();
                for _ in 0..iterations {
                    if baseline {
                        old();
                    } else {
                        fused();
                    }
                }
                let us = start.elapsed().as_secs_f64() * 1e6 / f64::from(iterations);
                if baseline {
                    before.push(us);
                } else {
                    after.push(us);
                }
            };
            measure(sample % 2 == 0);
            measure(sample % 2 != 0);
        }
        before.sort_unstable_by(f64::total_cmp);
        after.sort_unstable_by(f64::total_cmp);
        println!(
            "minimap nodes={count} baseline_p50_us={:.3} fused_p50_us={:.3} baseline_extra_node_visits={count} fused_extra_node_visits=0",
            before[10], after[10]
        );
    }
}
