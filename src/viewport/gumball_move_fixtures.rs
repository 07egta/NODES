// Dedicated movement-only fixtures; included by the existing Gumball test module.
// Expected world coordinates are analytic, not calculated using the Move implementation.

fn evaluated_point(graph: &Graph, id: NodeId) -> V3 {
    let evaluation = nodes::engine::Evaluator::default().evaluate(graph, &|| false);
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    let Value::Point(p) = &tree.branches.values().next().unwrap()[0] else {
        panic!("expected evaluated point");
    };
    *p
}

#[test]
fn move_fixture_numeric_preview_matches_evaluated_xyz_and_local_planes() {
    let cases = [
        (Constraint::X, [0.; 3], [5., 99., 99.], [15., -20., 30.]),
        (Constraint::X, [0.; 3], [-5., 99., 99.], [5., -20., 30.]),
        (Constraint::Y, [0.; 3], [99., 7., 99.], [10., -13., 30.]),
        (Constraint::Y, [0.; 3], [99., -7., 99.], [10., -27., 30.]),
        (Constraint::Z, [0.; 3], [99., 99., 9.], [10., -20., 39.]),
        (Constraint::Z, [0.; 3], [99., 99., -9.], [10., -20., 21.]),
        (Constraint::Xy, [0.; 3], [5., -7., 99.], [15., -27., 30.]),
        (Constraint::Yz, [0.; 3], [99., -7., 9.], [10., -27., 39.]),
        (Constraint::Zx, [0.; 3], [5., 99., -9.], [15., -20., 21.]),
        (Constraint::X, [0., 0., 90.], [5., 99., 99.], [10., -15., 30.]),
        (Constraint::Y, [0., 0., 90.], [99., 7., 99.], [3., -20., 30.]),
        (Constraint::Z, [90., 0., 0.], [99., 99., 9.], [10., -29., 30.]),
    ];
    for (constraint, angles, amount, expected) in cases {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let node = graph.node_mut(id).unwrap();
        for (key, value) in [("x", 10.), ("y", -20.), ("z", 30.)] {
            node.params.insert(key.into(), value);
        }
        let out = graph.add(NodeKind::Output, [250., 0.]).unwrap();
        let other = graph.add(NodeKind::Output, [250., 200.]).unwrap();
        graph.connect(id, out, "geometry").unwrap();
        graph.connect(id, other, "geometry").unwrap();
        let before = graph.clone();
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let tree = evaluation.outputs[&out].as_ref().unwrap();
        let mut g = Gumball {
            enabled: true,
            ..Default::default()
        };
        g.sync(Some((Key { id: out, revision: 1 }, &graph, tree)));
        g.constraint = constraint;
        g.local = angles != [0.; 3];
        g.angles = angles;
        g.custom_pivot = true;
        g.pivot = [-17., 100., 2.];
        g.amount = amount;
        let sample = g.target.as_ref().unwrap().wires[0][0];
        let preview = point(g.operation().unwrap(), sample);
        near(sample, [10., -20., 30.]);
        near(preview, expected);
        assert_eq!(graph, before);
        assert!(g.take_commit().is_none());

        g.apply_draft();
        let commit = g.take_commit().unwrap();
        assert!(matches!(commit.steps.as_slice(), [Step::Move(_)]));
        assert_eq!(commit.apply(&mut graph).unwrap(), Some(out));
        near(evaluated_point(&graph, out), expected);
        near(evaluated_point(&graph, out), preview);
        near(evaluated_point(&graph, other), [10., -20., 30.]);
        assert_eq!(graph.node(id), before.node(id));
        assert_eq!(graph.nodes.len(), before.nodes.len() + 1);
        assert_eq!(g.amount, [0.; 3]);
        assert!(g.take_commit().is_none());
    }
}

#[test]
fn move_fixture_signed_axis_drags_preview_and_commit_once() {
    for (axis, constraint) in [Constraint::X, Constraint::Y, Constraint::Z]
        .into_iter()
        .enumerate()
    {
        for sign in [-1., 1.] {
            let mut f = GestureFixture::new();
            f.view.gumball.constraint = constraint;
            f.frame(vec![]);
            let screen = f.screen.unwrap();
            let start = screen.origin + screen.handle(constraint);
            let end = start + screen.axes[axis] * (0.5 * sign);
            let before = f.graph.clone();
            let id = f.items[0].node_id;
            near(evaluated_point(&f.graph, id), [0.; 3]);
            f.frame(vec![egui::Event::PointerMoved(start)]);
            f.button(start, true);
            assert!(f.view.gumball.capture);
            f.frame(vec![egui::Event::PointerMoved(end)]);
            let op = f.view.gumball.operation().unwrap();
            let preview = point(op, [0.; 3]);
            let mut expected = [0.; 3];
            expected[axis] = screen.length * 0.5 * f64::from(sign);
            // egui screen coordinates are f32, unlike world coordinates.
            for i in 0..3 {
                assert!((preview[i] - expected[i]).abs() < screen.length * 1e-4);
            }
            assert_eq!(f.graph, before);
            assert!(f.view.gumball.take_commit().is_none());
            f.button(end, false);
            let commit = f.view.gumball.take_commit().unwrap();
            let new_id = commit.apply(&mut f.graph).unwrap().unwrap();
            near(evaluated_point(&f.graph, new_id), preview);
            near(evaluated_point(&f.graph, id), [0.; 3]);
            assert_eq!(f.graph.nodes.len(), before.nodes.len() + 1);
            assert!(f.view.gumball.take_commit().is_none());
        }
    }
}

#[test]
fn move_fixture_cancel_numeric_and_reject_invalid_or_noop() {
    let mut f = GestureFixture::new();
    let before = f.graph.clone();
    f.view.gumball.amount = [7., 0., 0.];
    f.view.gumball.cancel();
    assert_eq!(f.view.gumball.amount, [0.; 3]);
    assert!(f.view.gumball.take_commit().is_none());
    for value in [f64::NAN, f64::INFINITY, 100001.] {
        f.view.gumball.amount = [value, 0., 0.];
        f.view.gumball.apply_draft();
        assert!(f.view.gumball.error.is_some());
        assert!(f.view.gumball.take_commit().is_none());
        f.view.gumball.cancel();
    }
    f.view.gumball.apply_draft();
    let commit = f.view.gumball.take_commit().unwrap();
    assert_eq!(commit.apply(&mut f.graph).unwrap(), None);
    assert_eq!(f.graph, before);
}

#[test]
fn move_fixture_multiple_selection_disables_candidate_and_discards_pending() {
    use std::collections::BTreeSet;

    let mut f = GestureFixture::new();
    let first = f.items[0].node_id;
    let second = f.graph.add(NodeKind::Point, [250., 0.]).unwrap();
    let before = f.graph.clone();
    let mut selected = BTreeSet::from([first]);
    assert_eq!(single_selected(&selected), Some(first));
    f.view.gumball.amount = [3., 0., 0.];
    f.view.gumball.apply_draft();
    assert!(f.view.gumball.pending.is_some());

    selected.insert(second);
    assert_eq!(single_selected(&selected), None);
    // Same candidate rule as the app host: multi-selection has no Gumball target.
    f.view.gumball.sync(None);
    assert!(f.view.gumball.operation().is_none());
    assert!(f.view.gumball.take_commit().is_none());
    assert_eq!(f.graph, before);

    selected.remove(&first);
    assert_eq!(single_selected(&selected), Some(second));
    assert_ne!(single_selected(&selected), Some(first));
    selected.clear();
    assert_eq!(single_selected(&selected), None);
}

#[test]
fn move_fixture_selection_change_during_drag_cancels_release() {
    use std::collections::BTreeSet;

    let mut f = GestureFixture::new();
    let first = f.items[0].node_id;
    let second = f.graph.add(NodeKind::Point, [250., 0.]).unwrap();
    let before = f.graph.clone();
    let (screen, start) = f.press_handle();
    let end = start + screen.axes[0] * 0.5;
    f.frame(vec![egui::Event::PointerMoved(end)]);
    assert!(f.view.gumball.amount[0] > 0.);
    let selected = BTreeSet::from([first, second]);
    assert_eq!(single_selected(&selected), None);
    f.view.gumball.sync(None);
    f.button(end, false);
    assert!(f.view.gumball.take_commit().is_none());
    assert!(!f.view.gumball.capture);
    assert_eq!(f.graph, before);
}

#[test]
fn move_fixture_escape_cancels_active_drag_and_release() {
    let mut f = GestureFixture::new();
    let before = f.graph.clone();
    let (screen, start) = f.press_handle();
    let end = start + screen.axes[0] * 0.5;
    f.frame(vec![egui::Event::PointerMoved(end)]);
    assert!(f.view.gumball.amount[0] > 0.);
    f.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert!(f.view.gumball.drag.is_none());
    assert_eq!(f.view.gumball.amount, [0.; 3]);
    f.button(end, false);
    assert!(f.view.gumball.take_commit().is_none());
    assert!(!f.view.gumball.capture);
    assert_eq!(f.graph, before);
}
