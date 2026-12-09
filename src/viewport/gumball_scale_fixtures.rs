// Scale-only fixtures. Expected coordinates are independent of Operation::plan.
fn scale_camera() -> Camera {
    Camera {
        right: [0.6, -0.8, 0.],
        up: [0.48, 0.36, -0.8],
        eye: [0.64, 0.48, 0.6],
        target: [0.; 3],
        scale: 0.25,
        center: Pos2::new(400., 300.),
        perspective: false,
        distance: 1000.,
    }
}

fn scale_painted_shapes(g: &Gumball, camera: Camera) -> Vec<egui::Shape> {
    let ctx = egui::Context::default();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.));
    ctx.run(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("scale_fixture"),
            ));
            g.paint(&painter, camera, rect);
        },
    )
    .shapes
    .into_iter()
    .map(|s| s.shape)
    .collect()
}

fn scale_has_point(shapes: &[egui::Shape], expected: Pos2) -> bool {
    shapes.iter().any(|shape| {
        matches!(shape, egui::Shape::Circle(c)
            if c.center.distance(expected) < 0.01
                && c.radius == 4.
                && c.stroke.color == Color32::from_rgb(235, 175, 75))
    })
}

fn scale_evaluated_point(graph: &Graph, id: NodeId) -> V3 {
    let evaluated = nodes::engine::Evaluator::default().evaluate(graph, &|| false);
    let tree = evaluated.outputs[&id].as_ref().unwrap();
    let Value::Point(p) = &tree.branches.values().next().unwrap()[0] else {
        panic!("expected evaluated point");
    };
    *p
}

fn scale_point_graph() -> (Graph, NodeId, NodeId, NodeId) {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let node = graph.node_mut(id).unwrap();
    for (key, value) in [("x", 13.), ("y", 24.), ("z", 35.)] {
        node.params.insert(key.into(), value);
    }
    let out = graph.add(NodeKind::Output, [250., 0.]).unwrap();
    let other = graph.add(NodeKind::Output, [250., 200.]).unwrap();
    graph.connect(id, out, "geometry").unwrap();
    graph.connect(id, other, "geometry").unwrap();
    (graph, id, out, other)
}

#[test]
fn scale_fixture_numeric_axes_planes_uniform_and_local_pivot() {
    let pivot = [10., 20., 30.];
    let original = [13., 24., 35.];
    let cases = [
        (Constraint::X, [2., 9., 9.], [0.; 3], [16., 24., 35.]),
        (Constraint::Y, [9., 0.5, 9.], [0.; 3], [13., 22., 35.]),
        (Constraint::Z, [9., 9., 3.], [0.; 3], [13., 24., 45.]),
        (Constraint::Xy, [2., 0.5, 9.], [0.; 3], [16., 22., 35.]),
        (Constraint::Yz, [9., 0.5, 3.], [0.; 3], [13., 22., 45.]),
        (Constraint::Zx, [2., 9., 3.], [0.; 3], [16., 24., 45.]),
        (Constraint::All, [2., 99., 0.01], [0.; 3], [16., 28., 40.]),
        (Constraint::X, [2., 1., 1.], [0., 0., 90.], [13., 28., 35.]),
        (Constraint::X, [0.01, 1., 1.], [0.; 3], [10.03, 24., 35.]),
        (Constraint::All, [100.; 3], [0., 0., 90.], [310., 420., 530.]),
    ];
    for (constraint, amount, angles, expected) in cases {
        let (mut graph, source, out, other) = scale_point_graph();
        let before = graph.clone();
        let tree = Tree::single(Value::Point(scale_evaluated_point(&graph, out)));
        let mut g = Gumball {
            enabled: true,
            mode: Mode::Scale,
            constraint,
            local: true,
            angles,
            ..Default::default()
        };
        g.sync(Some((Key { id: out, revision: 1 }, &graph, &tree)));
        g.custom_pivot = true;
        g.pivot = pivot;
        g.amount = amount;
        let operation = g.operation().unwrap();
        near(point(operation, original), expected);
        near(point(operation, pivot), pivot);
        let camera = scale_camera();
        let shapes = scale_painted_shapes(&g, camera);
        assert!(scale_has_point(&shapes, camera.project(expected)));
        assert_eq!(graph, before);
        assert!(g.take_commit().is_none());

        g.apply_draft();
        assert!(g.error.is_none());
        assert_eq!(g.amount, [1.; 3]);
        let commit = g.take_commit().expect("numeric scale must emit a commit");
        assert_eq!(commit.apply(&mut graph).unwrap(), Some(out));
        near(scale_evaluated_point(&graph, out), expected);
        near(scale_evaluated_point(&graph, other), original);
        assert_eq!(graph.node(source), before.node(source));
        assert_eq!(graph.node(other), before.node(other));
        assert!(g.take_commit().is_none());
    }
}

#[test]
fn scale_fixture_curve_and_mesh_preview_matches_evaluated_vertices() {
    for kind in [NodeKind::Circle, NodeKind::Box] {
        let mut graph = Graph::default();
        let id = graph.add(kind, [0.; 2]).unwrap();
        let before = graph.clone();
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let tree = evaluation.outputs[&id].as_ref().unwrap();
        let mut g = Gumball {
            enabled: true,
            mode: Mode::Scale,
            constraint: Constraint::Xy,
            ..Default::default()
        };
        g.sync(Some((Key { id, revision: 1 }, &graph, tree)));
        let target = g.target.as_ref().expect("supported preview geometry");
        let pivot = target.center();
        assert_eq!(g.operation().unwrap().pivot, pivot);
        let wires = target.wires.clone();
        assert!(!wires.is_empty());
        g.amount = [2., 0.5, 1.];
        let expected = |p: V3| {
            [
                pivot[0] + (p[0] - pivot[0]) * 2.,
                pivot[1] + (p[1] - pivot[1]) * 0.5,
                p[2],
            ]
        };
        let camera = scale_camera();
        let shapes = scale_painted_shapes(&g, camera);
        for [a, b] in wires {
            let a = camera.project(expected(a));
            let b = camera.project(expected(b));
            if a != b {
                assert!(shapes.iter().any(|shape| {
                    matches!(shape, egui::Shape::LineSegment { points, stroke }
                        if stroke.width == 1.
                            && stroke.color == Color32::from_rgb(235, 175, 75)
                            && points[0].distance(a) < 0.01
                            && points[1].distance(b) < 0.01)
                }));
            }
        }
        assert_eq!(graph, before);
        g.apply_draft();
        let new_id = g
            .take_commit()
            .unwrap()
            .apply(&mut graph)
            .unwrap()
            .unwrap();
        assert_ne!(id, new_id);
        assert_eq!(graph.node(id), before.node(id));
        let after = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let new_tree = after.outputs[&new_id].as_ref().unwrap();
        assert_eq!(tree.branches.keys().collect::<Vec<_>>(), new_tree.branches.keys().collect::<Vec<_>>());
        for (path, values) in &tree.branches {
            let new_values = &new_tree.branches[path];
            assert_eq!(values.len(), new_values.len());
            for (old, new) in values.iter().zip(new_values) {
                let (old_points, new_points) = match (old, new) {
                    (Value::Curve(a), Value::Curve(b)) => {
                        assert_eq!(a.closed, b.closed);
                        (&a.points, &b.points)
                    }
                    (Value::Mesh(a), Value::Mesh(b)) => {
                        assert_eq!(a.triangles, b.triangles);
                        (&a.vertices, &b.vertices)
                    }
                    _ => panic!("unexpected shape type"),
                };
                assert_eq!(old_points.len(), new_points.len());
                for (&a, &b) in old_points.iter().zip(new_points) {
                    near(b, expected(a));
                }
            }
        }
    }
}

#[test]
fn scale_fixture_screen_axes_planes_and_supported_limits() {
    let screen = Screen {
        origin: Pos2::ZERO,
        axes: [
            Vec2::new(60., 0.),
            Vec2::new(0., 60.),
            Vec2::new(36., 48.),
        ],
        length: 12.,
    };
    for (constraint, axis) in [(Constraint::X, 0), (Constraint::Y, 1), (Constraint::Z, 2)] {
        let mut expected = [1.; 3];
        expected[axis] = 1.5;
        near(
            screen.delta(screen.axes[axis] * 0.5, constraint, Mode::Scale).unwrap(),
            expected,
        );
        expected[axis] = 0.01;
        near(
            screen.delta(screen.axes[axis] * -2., constraint, Mode::Scale).unwrap(),
            expected,
        );
        expected[axis] = 100.;
        near(
            screen.delta(screen.axes[axis] * 200., constraint, Mode::Scale).unwrap(),
            expected,
        );
    }
    for (constraint, i, j) in [
        (Constraint::Xy, 0, 1),
        (Constraint::Yz, 1, 2),
        (Constraint::Zx, 2, 0),
    ] {
        let mut expected = [1.; 3];
        expected[i] = 2.;
        expected[j] = 0.5;
        near(
            screen.delta(screen.axes[i] - screen.axes[j] * 0.5, constraint, Mode::Scale).unwrap(),
            expected,
        );
    }
    let h = screen.handle(Constraint::All);
    for (drag, factor) in [(0.5, 1.5), (-2., 0.01), (200., 100.)] {
        near(screen.delta(h * drag, Constraint::All, Mode::Scale).unwrap(), [factor; 3]);
    }
}

#[test]
fn scale_fixture_invalid_identity_and_numeric_cancel_do_not_edit() {
    let (graph, _, out, _) = scale_point_graph();
    let before = graph.clone();
    let tree = Tree::single(Value::Point([13., 24., 35.]));
    let mut g = Gumball {
        enabled: true,
        mode: Mode::Scale,
        constraint: Constraint::All,
        ..Default::default()
    };
    g.sync(Some((Key { id: out, revision: 1 }, &graph, &tree)));
    g.custom_pivot = true;
    g.pivot = [10., 20., 30.];
    for invalid in [0., -1., 0.009, 100.01, f64::NAN, f64::INFINITY] {
        g.amount = [invalid, 1., 1.];
        g.apply_draft();
        assert!(g.error.is_some());
        assert!(g.take_commit().is_none());
    }
    g.amount = [2.; 3];
    let camera = scale_camera();
    let scaled = camera.project([16., 28., 40.]);
    assert!(scale_has_point(&scale_painted_shapes(&g, camera), scaled));
    g.cancel();
    assert_eq!(g.amount, [1.; 3]);
    assert!(g.take_commit().is_none());
    assert!(!scale_has_point(&scale_painted_shapes(&g, camera), scaled));
    let mut unchanged = graph.clone();
    g.apply_draft();
    assert_eq!(g.take_commit().unwrap().apply(&mut unchanged).unwrap(), None);
    assert_eq!(unchanged, before);
    assert_eq!(graph, before);
}

fn scale_gesture_fixture(constraint: Constraint) -> GestureFixture {
    let mut f = GestureFixture::new();
    let id = f.items[0].node_id;
    let p = [3., 4., 5.];
    let node = f.graph.node_mut(id).unwrap();
    for (key, value) in ["x", "y", "z"].into_iter().zip(p) {
        node.params.insert(key.into(), value);
    }
    f.items[0].tree = Tree::single(Value::Point(p));
    f.view.gumball.mode = Mode::Scale;
    f.view.gumball.constraint = constraint;
    f.view.gumball.sync(Some((
        Key { id, revision: 2 },
        &f.graph,
        &f.items[0].tree,
    )));
    f.view.gumball.custom_pivot = true;
    f.view.gumball.pivot = [0.; 3];
    f.frame(vec![]);
    f
}

#[test]
fn scale_fixture_pointer_release_uses_final_factor_once() {
    for constraint in [Constraint::X, Constraint::All] {
        let mut f = scale_gesture_fixture(constraint);
        let before = f.graph.clone();
        let screen = f.screen.unwrap();
        let handle = screen.handle(constraint);
        let start = screen.origin + handle;
        f.frame(vec![egui::Event::PointerMoved(start)]);
        f.button(start, true);
        assert!(f.view.gumball.capture);
        f.frame(vec![egui::Event::PointerMoved(start + handle * 0.5)]);
        assert_eq!(f.graph, before);
        assert!(f.view.gumball.take_commit().is_none());
        assert!((f.view.gumball.amount[0] - 1.5).abs() < 1e-5);
        f.button(start + handle * 0.75, false);
        assert!(!f.view.gumball.capture);
        assert_eq!(f.view.gumball.amount, [1.; 3]);
        let id = f.view.gumball.take_commit().unwrap().apply(&mut f.graph).unwrap().unwrap();
        let expected = if constraint == Constraint::X {
            [5.25, 4., 5.]
        } else {
            [5.25, 7., 8.75]
        };
        for (actual, expected) in scale_evaluated_point(&f.graph, id).into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-5);
        }
        assert!(f.view.gumball.take_commit().is_none());
        assert_eq!(f.graph.nodes.len(), before.nodes.len() + 1);
    }
}

#[test]
fn scale_fixture_pointer_cancel_escape_focus_or_stale() {
    for reason in 0..3 {
        let mut f = scale_gesture_fixture(Constraint::All);
        let before = f.graph.clone();
        let screen = f.screen.unwrap();
        let handle = screen.handle(Constraint::All);
        let start = screen.origin + handle;
        f.frame(vec![egui::Event::PointerMoved(start)]);
        f.button(start, true);
        assert!(f.view.gumball.capture);
        let end = start + handle * 0.5;
        f.frame(vec![egui::Event::PointerMoved(end)]);
        assert!(f.view.gumball.amount[0] > 1.);
        match reason {
            0 => f.frame(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]),
            1 => f.frame(vec![
                egui::Event::WindowFocused(false),
                egui::Event::WindowFocused(true),
            ]),
            _ => {
                f.view.gumball.sync(None);
                f.view.box_select_enabled = false;
            }
        }
        f.button(end, false);
        assert_eq!(f.view.gumball.amount, [1.; 3]);
        assert!(!f.view.gumball.capture);
        assert!(f.view.gumball.take_commit().is_none());
        assert_eq!(f.graph, before);
    }
}
