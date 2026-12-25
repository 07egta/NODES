//! Selection layout regressions and opt-in CPU timing on the native canvas.
use super::{GraphCanvas, NodeId, NodeKind, Project, node_size};
use nodes::model::Graph;
use std::{hint::black_box, time::Instant};

fn position(project: &Project, id: NodeId, axis: usize) -> f32 {
    project.graph.node(id).unwrap().position[axis]
}

fn axis_extent(project: &Project, id: NodeId, axis: usize) -> f32 {
    let size = node_size(project.graph.node(id).unwrap());
    if axis == 0 { size.x } else { size.y }
}

#[test]
fn alignment_preserves_shared_edge_at_coordinate_limit() {
    for axis in 0..=1 {
        let mut graph = Graph::default();
        let wide = graph.add(NodeKind::Number, [1e6, 1e6]).unwrap();
        let small = graph.add(NodeKind::Reroute, [999_990., 999_990.]).unwrap();
        let untouched = graph.add(NodeKind::Number, [-20., 30.]).unwrap();
        let mut project = Project::new("bounded alignment", graph);
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([wide, small, NodeId::MAX]);

        canvas.align_selected_edge(&mut project, axis, 2);

        let edge = |id| position(&project, id, axis) + axis_extent(&project, id, axis);
        assert!((edge(wide) - edge(small)).abs() <= 0.0625);
        assert_eq!(position(&project, small, axis), 1e6);
        assert_eq!(position(&project, wide, 1 - axis), 1e6);
        assert_eq!(project.graph.node(untouched).unwrap().position, [-20., 30.]);
        assert!(project.graph.validate().is_ok());
    }
}

#[test]
fn distribution_uses_actual_outer_bounds_and_equal_gaps() {
    let mut graph = Graph::default();
    let first = graph.add(NodeKind::Reroute, [-400., 10.]).unwrap();
    let middle = graph.add(NodeKind::Number, [0., 20.]).unwrap();
    let last = graph.add(NodeKind::Reroute, [100., 30.]).unwrap();
    let other = graph.add(NodeKind::Number, [17., 40.]).unwrap();
    let mut project = Project::new("outer bounds", graph);
    let mut canvas = GraphCanvas::default();
    canvas.selected.extend([first, middle, last, NodeId::MAX]);

    canvas.distribute_selected(&mut project, 0);

    // Original visible envelope: [-400, 218]. Widths: 34, 218, 34.
    // The two gaps must therefore each be 166, not 124.
    assert_eq!(position(&project, first, 0), -400.);
    assert_eq!(position(&project, middle, 0), -200.);
    assert_eq!(position(&project, last, 0), 184.);
    assert_eq!(position(&project, last, 1), 30.);
    assert_eq!(project.graph.node(other).unwrap().position, [17., 40.]);
    assert!(project.graph.validate().is_ok());
}

#[test]
fn overlapping_cards_near_limit_move_together_without_collapsing() {
    for axis in 0..=1 {
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, [999_990., 999_990.]).unwrap();
        let b = graph.add(NodeKind::Reroute, [999_990., 999_990.]).unwrap();
        let c = graph.add(NodeKind::Number, [999_990., 999_990.]).unwrap();
        let mut project = Project::new("bounded distribution", graph.clone());
        graph.nodes.reverse();
        let mut reversed = Project::new("reversed storage", graph);
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([a, b, c]);

        canvas.distribute_selected(&mut project, axis);
        canvas.distribute_selected(&mut reversed, axis);

        for (left, right) in [(a, b), (b, c)] {
            let gap = position(&project, right, axis)
                - position(&project, left, axis)
                - axis_extent(&project, left, axis);
            assert!(gap.abs() <= 0.0625, "axis={axis}, gap={gap}");
        }
        assert_eq!(position(&project, c, axis), 1e6);
        for id in [a, b, c] {
            assert_eq!(position(&project, id, axis), position(&reversed, id, axis));
            assert_eq!(position(&project, id, 1 - axis), 999_990.);
        }
        assert!(project.graph.validate().is_ok());
    }
}

fn dense_selection(count: usize) -> (GraphCanvas, Project) {
    let mut graph = Graph::default();
    graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let prototype = graph.nodes[0].clone();
    graph.nodes = (0..count)
        .map(|i| {
            let mut node = prototype.clone();
            node.id = i as NodeId;
            node.position = [(i % 100) as f32 * 300., (i / 100) as f32 * 165.];
            node
        })
        .collect();
    graph.next_id = count as NodeId;
    let mut canvas = GraphCanvas::default();
    canvas.selected.extend(graph.nodes.iter().map(|n| n.id));
    (canvas, Project::new("dense selection", graph))
}

#[test]
fn impossible_distribution_is_atomic_and_large_alignment_is_valid() {
    let (canvas, mut project) = dense_selection(12_000);
    let before = project.graph.nodes.clone();
    // 11,999 * 218 exceeds the 2,000,000-wide origin range.
    canvas.distribute_selected(&mut project, 0);
    assert_eq!(project.graph.nodes, before);

    canvas.align_selected_edge(&mut project, 0, 1);
    let expected = 14_850.;
    for node in &project.graph.nodes {
        assert_eq!(node.position[0], expected);
    }
    assert!(project.graph.validate().is_ok());
}

#[test]
fn insufficient_live_selection_and_invalid_axes_do_not_edit() {
    let (mut canvas, mut project) = dense_selection(3);
    canvas.selected.clear();
    canvas.selected.extend([0, NodeId::MAX - 1, NodeId::MAX]);
    let before = project.graph.nodes.clone();
    canvas.align_selected(&mut project, 0);
    canvas.align_selected_edge(&mut project, 1, 2);
    canvas.distribute_selected(&mut project, 0);
    canvas.distribute_selected(&mut project, 2);
    canvas.align_selected_edge(&mut project, 2, 0);
    canvas.align_selected_edge(&mut project, 0, 3);
    assert_eq!(project.graph.nodes, before);
}

#[test]
fn grid_snap_keeps_selected_nodes_on_valid_grid_at_both_limits() {
    let mut graph = Graph::default();
    let boundary = graph.add(NodeKind::Number, [1e6, -1e6]).unwrap();
    let ordinary = graph.add(NodeKind::Number, [13., -13.]).unwrap();
    let other = graph.add(NodeKind::Number, [11., 15.]).unwrap();
    let mut project = Project::new("grid limits", graph);
    let mut canvas = GraphCanvas::default();
    canvas.selected.extend([boundary, ordinary]);
    canvas.node_indices.update(&project.graph.nodes);

    canvas.snap_selected(&mut project);

    assert_eq!(
        project.graph.node(boundary).unwrap().position,
        [999_984., -999_984.]
    );
    assert_eq!(project.graph.node(ordinary).unwrap().position, [24., -24.]);
    assert_eq!(project.graph.node(other).unwrap().position, [11., 15.]);
    assert!(project.graph.validate().is_ok());
}

#[test]
fn layout_round_trips_through_existing_history() {
    let (mut canvas, mut project) = dense_selection(3);
    let mut history = nodes::persistence::History::default();
    let before = project.clone();
    history.checkpoint(&project);
    canvas.align_selected_edge(&mut project, 0, 2);
    let after = project.clone();
    assert_ne!(before, after);

    assert!(history.undo(&mut project));
    canvas.restore_graph(&project.graph);
    assert_eq!(project, before);
    assert_eq!(canvas.selected.len(), 3);
    assert!(history.redo(&mut project));
    canvas.restore_graph(&project.graph);
    assert_eq!(project, after);
    assert_eq!(canvas.selected.len(), 3);
}

#[test]
fn fitted_selection_renders_inside_native_canvas_at_simulated_dpi() {
    use eframe::egui;
    for scale in [1., 1.5, 2.] {
        let mut graph = Graph::default();
        let first = graph.add(NodeKind::Number, [40., 100.]).unwrap();
        let middle = graph.add(NodeKind::Reroute, [340., 150.]).unwrap();
        let last = graph.add(NodeKind::Number, [700., 200.]).unwrap();
        let mut project = Project::new("fit selection", graph);
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([first, middle, last]);
        canvas.align_selected_edge(&mut project, 1, 1);
        canvas.distribute_selected(&mut project, 0);
        canvas.fit_selection_requested = true;

        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 800.),
            )),
            ..Default::default()
        };
        let mut input = input;
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                canvas.show(ui, &mut project, None, false);
            });
        });
        assert!(!output.shapes.is_empty());
        assert!((output.pixels_per_point - scale).abs() < 0.001);
        assert!(!canvas.fit_selection_requested);
        assert_eq!(canvas.selected.len(), 3);
        let rect = canvas.last_rect.unwrap();
        for id in [first, middle, last] {
            let node = project.graph.node(id).unwrap();
            let card = egui::Rect::from_min_size(
                super::to_screen(node.position, rect, project.pan, project.zoom),
                node_size(node) * project.zoom,
            );
            assert!(
                rect.shrink(6.).contains_rect(card),
                "{card:?} outside {rect:?}"
            );
        }
    }
}

/// Run with cargo test --release --locked --bin NODES3D benchmark_selection_layout -- --ignored --nocapture
/// CPU command latency only, excluding project cloning, drawing, and Undo storage.
#[test]
#[ignore = "manual release benchmark for large canvas selection layout"]
fn benchmark_selection_layout() {
    for count in [1_000, 8_000] {
        let (canvas, baseline) = dense_selection(count);
        for distribute in [false, true] {
            let mut elapsed = Vec::new();
            for trial in 0..35 {
                let mut project = baseline.clone();
                let started = Instant::now();
                if distribute {
                    canvas.distribute_selected(&mut project, 0);
                } else {
                    canvas.align_selected_edge(&mut project, 0, 1);
                }
                black_box(&project.graph.nodes);
                if trial >= 5 {
                    elapsed.push(started.elapsed().as_secs_f64() * 1_000.);
                }
            }
            elapsed.sort_unstable_by(f64::total_cmp);
            let p50 = elapsed[elapsed.len() / 2];
            let p95 = elapsed[(elapsed.len() * 95).div_ceil(100) - 1];
            let action = if distribute { "distribute" } else { "align" };
            println!("{action} nodes={count} p50_ms={p50:.3} p95_ms={p95:.3}");
        }
    }
}

fn assert_exact_layout(before: &Project, actual: &Project, expected: &[(NodeId, [f32; 2])]) {
    let mut oracle = before.clone();
    for (id, position) in expected {
        oracle.graph.node_mut(*id).unwrap().position = *position;
    }
    assert_eq!(*actual, oracle);
    assert!(actual.graph.validate().is_ok());
}

#[test]
fn six_menu_alignments_preserve_internal_and_external_wires() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [10., 20.]).unwrap();
    let b = graph.add(NodeKind::Reroute, [300., 200.]).unwrap();
    let outside = graph.add(NodeKind::Add, [700., 400.]).unwrap();
    graph.connect(a, b, "value").unwrap();
    graph.connect(a, outside, "a").unwrap();
    let mut canvas = GraphCanvas::default();
    canvas.selected.extend([a, b]);
    let selection = canvas.selected.clone();
    // Literal visible card sizes: Number 218 x 98, Reroute 34 x 26.
    let cases = [
        (0, 0, [10., 20.], [10., 200.]),
        (0, 1, [109., 20.], [201., 200.]),
        (0, 2, [116., 20.], [300., 200.]),
        (1, 0, [10., 20.], [300., 20.]),
        (1, 1, [10., 92.], [300., 128.]),
        (1, 2, [10., 128.], [300., 200.]),
    ];
    for zoom in [0.25, 1., 2.] {
        let mut before = Project::new("connected alignment", graph.clone());
        before.zoom = zoom;
        before.pan = [83., -47.];
        for (axis, edge, pa, pb) in cases {
            let mut actual = before.clone();
            if edge == 0 {
                canvas.align_selected(&mut actual, axis);
            } else {
                canvas.align_selected_edge(&mut actual, axis, edge);
            }
            assert_exact_layout(&before, &actual, &[(a, pa), (b, pb)]);
            assert_eq!(canvas.selected, selection);
        }
    }
}

#[test]
fn both_equal_gap_menu_commands_change_only_selected_positions() {
    for axis in 0..=1 {
        let point = |along, across| {
            if axis == 0 {
                [along, across]
            } else {
                [across, along]
            }
        };
        let mut graph = Graph::default();
        let a = graph.add(NodeKind::Number, point(-400., 10.)).unwrap();
        let b = graph.add(NodeKind::Reroute, point(0., 20.)).unwrap();
        let c = graph.add(NodeKind::Number, point(500., 30.)).unwrap();
        let outside = graph.add(NodeKind::Add, point(700., 40.)).unwrap();
        graph.connect(a, b, "value").unwrap();
        graph.connect(a, outside, "a").unwrap();
        let mut canvas = GraphCanvas::default();
        canvas.selected.extend([a, b, c]);
        let selection = canvas.selected.clone();
        // Equal visible-edge gaps: 324 (X), 388 (Y).
        let middle = point(if axis == 0 { 142. } else { 86. }, 20.);
        for zoom in [0.25, 1., 2.] {
            let mut before = Project::new("connected equal gaps", graph.clone());
            before.zoom = zoom;
            before.pan = [83., -47.];
            let mut actual = before.clone();
            canvas.distribute_selected(&mut actual, axis);
            assert_exact_layout(&before, &actual, &[(b, middle)]);
            assert_eq!(canvas.selected, selection);
        }
    }
}

#[test]
fn empty_single_and_stale_selections_preserve_entire_project() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [10., 20.]).unwrap();
    let b = graph.add(NodeKind::Reroute, [300., 200.]).unwrap();
    graph.connect(a, b, "value").unwrap();
    let before = Project::new("no selection edit", graph);
    let mut canvas = GraphCanvas::default();
    for ids in [vec![], vec![a], vec![NodeId::MAX], vec![a, NodeId::MAX]] {
        canvas.selected = ids.into_iter().collect();
        let selection = canvas.selected.clone();
        for axis in 0..=1 {
            let mut actual = before.clone();
            canvas.align_selected(&mut actual, axis);
            assert_eq!(actual, before);
            for edge in 0..=2 {
                canvas.align_selected_edge(&mut actual, axis, edge);
                assert_eq!(actual, before);
            }
            canvas.distribute_selected(&mut actual, axis);
            assert_eq!(actual, before);
            assert_eq!(canvas.selected, selection);
        }
    }
    canvas.selected = [a, b].into_iter().collect();
    for axis in 0..=1 {
        let mut actual = before.clone();
        canvas.distribute_selected(&mut actual, axis);
        assert_eq!(actual, before);
    }
}
