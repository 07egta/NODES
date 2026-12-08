//! Independent expected-position fixtures for explicit canvas menu operations.
use super::{GraphCanvas, NodeId, NodeKind, Project, SelectionLayout};
use nodes::model::Graph;

fn position(p: &Project, id: NodeId) -> [f32; 2] {
    p.graph.node(id).unwrap().position
}

fn assert_position_only(before: &Project, after: &Project) {
    let mut restored = after.clone();
    for node in &mut restored.graph.nodes {
        node.position = position(before, node.id);
    }
    assert_eq!(&restored, before);
    assert!(after.graph.validate().is_ok());
}

#[test]
fn six_alignment_commands_use_live_movable_bounds_at_every_zoom() {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [10., 20.]).unwrap();
    let dot = graph.add(NodeKind::Reroute, [300., 200.]).unwrap();
    let locked = graph.add(NodeKind::Number, [-900., -700.]).unwrap();
    let other = graph.add(NodeKind::Number, [800., 400.]).unwrap();
    graph.connect(number, dot, "value").unwrap();
    let mut canvas = GraphCanvas::default();
    canvas.selected.insert(locked);
    canvas.set_selected_layout_lock(&graph, true);
    canvas.selected.extend([number, dot, NodeId::MAX]);
    // Number is 218 x 98, Reroute 34 x 26; literal world-coordinate oracles.
    let cases = [
        (0, 0, [10., 20.], [10., 200.]),
        (0, 1, [109., 20.], [201., 200.]),
        (0, 2, [116., 20.], [300., 200.]),
        (1, 0, [10., 20.], [300., 20.]),
        (1, 1, [10., 92.], [300., 128.]),
        (1, 2, [10., 128.], [300., 200.]),
    ];
    for zoom in [0.25, 1., 2.] {
        let mut before = Project::new("alignment", graph.clone());
        before.zoom = zoom;
        before.pan = [321., -77.];
        for (axis, edge, a, b) in cases {
            let mut p = before.clone();
            canvas.apply_selection_layout(&mut p, SelectionLayout::Align { axis, edge });
            assert_eq!(position(&p, number), a);
            assert_eq!(position(&p, dot), b);
            assert_eq!(position(&p, locked), [-900., -700.]);
            assert_eq!(position(&p, other), [800., 400.]);
            assert_eq!(canvas.layout_counts(&p.graph), (2, 1, 1));
            assert_position_only(&before, &p);
        }
    }
}

#[test]
fn distribution_uses_equal_edge_gaps_and_excludes_locked_selection() {
    for axis in 0..2 {
        let mut graph = Graph::default();
        let point = |along, across| {
            if axis == 0 {
                [along, across]
            } else {
                [across, along]
            }
        };
        let a = graph.add(NodeKind::Number, point(-400., 10.)).unwrap();
        let b = graph.add(NodeKind::Reroute, point(0., 20.)).unwrap();
        let c = graph.add(NodeKind::Number, point(500., 30.)).unwrap();
        let locked = graph.add(NodeKind::Number, point(-800., 40.)).unwrap();
        let mut canvas = GraphCanvas::default();
        canvas.selected.insert(locked);
        canvas.set_selected_layout_lock(&graph, true);
        canvas.selected.extend([a, b, c]);
        for zoom in [0.25, 1., 2.] {
            let mut before = Project::new("distribution", graph.clone());
            before.zoom = zoom;
            let mut p = before.clone();
            canvas.apply_selection_layout(&mut p, SelectionLayout::Distribute { axis });
            assert_eq!(position(&p, a), point(-400., 10.));
            assert_eq!(
                position(&p, b),
                point(if axis == 0 { 142. } else { 86. }, 20.)
            );
            assert_eq!(position(&p, c), point(500., 30.));
            assert_eq!(position(&p, locked), point(-800., 40.));
            assert_position_only(&before, &p);
        }
    }
}

#[test]
fn mixed_grid_has_exact_lattice_positions_without_changing_camera_or_wires() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [-13., 13.]).unwrap();
    let b = graph.add(NodeKind::Reroute, [200., 100.]).unwrap();
    let c = graph.add(NodeKind::Number, [350., 200.]).unwrap();
    let locked = graph.add(NodeKind::Number, [-800., -800.]).unwrap();
    let other = graph.add(NodeKind::Number, [600., 600.]).unwrap();
    graph.connect(a, b, "value").unwrap();
    let mut canvas = GraphCanvas::default();
    canvas.selected.insert(locked);
    canvas.set_selected_layout_lock(&graph, true);
    canvas.selected.extend([a, b, c, NodeId::MAX]);
    for zoom in [0.25, 1., 2.] {
        let mut before = Project::new("grid", graph.clone());
        before.pan = [-13., 207.];
        before.zoom = zoom;
        let mut p = before.clone();
        canvas.apply_selection_layout(&mut p, SelectionLayout::Grid);
        // 24-unit grid, max card 218 x 98 => cell pitch 264 x 144.
        assert_eq!(position(&p, a), [-24., 24.]);
        assert_eq!(position(&p, b), [240., 24.]);
        assert_eq!(position(&p, c), [-24., 168.]);
        assert_eq!(position(&p, locked), [-800., -800.]);
        assert_eq!(position(&p, other), [600., 600.]);
        assert_position_only(&before, &p);
        let once = p.clone();
        canvas.apply_selection_layout(&mut p, SelectionLayout::Grid);
        assert_eq!(p, once);
    }
}

#[test]
fn boundary_grid_shifts_as_one_lattice_and_is_stable_under_storage_order() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [1e6, 1e6]).unwrap();
    let b = graph.add(NodeKind::Reroute, [1e6, 1e6]).unwrap();
    let c = graph.add(NodeKind::Number, [1e6, 1e6]).unwrap();
    let mut canvas = GraphCanvas::default();
    canvas.selected.extend([a, b, c]);
    for reverse in [false, true] {
        if reverse {
            graph.nodes.reverse();
        }
        let mut p = Project::new("boundary grid", graph.clone());
        canvas.apply_selection_layout(&mut p, SelectionLayout::Grid);
        assert_eq!(position(&p, a), [999_720., 999_840.]);
        assert_eq!(position(&p, b), [999_984., 999_840.]);
        assert_eq!(position(&p, c), [999_720., 999_984.]);
        assert!(p.graph.validate().is_ok());
    }
}

#[test]
fn insufficient_movable_cards_and_whole_graph_lock_are_no_ops() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [11., 17.]).unwrap();
    let b = graph.add(NodeKind::Reroute, [200., 300.]).unwrap();
    let mut canvas = GraphCanvas::default();
    canvas.selected.insert(a);
    canvas.set_selected_layout_lock(&graph, true);
    canvas.selected.extend([b, NodeId::MAX]);
    let mut p = Project::new("locked selection", graph);
    let before = p.clone();
    for command in [
        SelectionLayout::Align { axis: 0, edge: 2 },
        SelectionLayout::Distribute { axis: 1 },
        SelectionLayout::Grid,
    ] {
        canvas.apply_selection_layout(&mut p, command);
        assert_eq!(p, before);
    }
    canvas.auto_arrange(&mut p);
    assert_eq!(p, before);
    assert_eq!(canvas.layout_counts(&p.graph), (1, 1, 1));
    canvas.set_selected_layout_lock(&p.graph, false);
    assert_eq!(canvas.layout_counts(&p.graph), (2, 0, 0));
    canvas.apply_selection_layout(&mut p, SelectionLayout::Grid);
    assert_ne!(p, before);
}

#[test]
fn grid_uses_existing_history_and_snapshot_replacement_clears_session_locks() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [11., 17.]).unwrap();
    let b = graph.add(NodeKind::Reroute, [200., 300.]).unwrap();
    let locked = graph.add(NodeKind::Number, [-10., -20.]).unwrap();
    let mut canvas = GraphCanvas::default();
    canvas.selected.insert(locked);
    canvas.set_selected_layout_lock(&graph, true);
    canvas.selected.extend([a, b]);
    let mut p = Project::new("grid history", graph);
    let mut history = nodes::persistence::History::default();
    let before = p.clone();
    history.checkpoint(&p);
    canvas.apply_selection_layout(&mut p, SelectionLayout::Grid);
    let after = p.clone();
    assert_ne!(before, after);
    assert_eq!(position(&p, locked), [-10., -20.]);
    assert!(history.undo(&mut p));
    canvas.restore_graph(&p.graph);
    assert_eq!(p, before);
    assert_eq!(canvas.layout_counts(&p.graph), (3, 0, 0));
    assert!(history.redo(&mut p));
    canvas.restore_graph(&p.graph);
    assert_eq!(p, after);
}
