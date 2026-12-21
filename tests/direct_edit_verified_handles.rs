use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::direct_edit::{PointDragRequest, Stamp, prepare_point_drag, prepare_profile_extrusion};
use nodes::engine::Evaluator;
use nodes::kernel_bridge as kb;
use nodes::model::{Curve, Graph, NodeId, NodeKind, Value};
use nodes::persistence::{History, Project, decode_project, encode_normal_copy};
use std::sync::Arc;

const STAMP: Stamp = Stamp {
    session: 17,
    revision: 20,
};

fn never() -> bool {
    false
}

fn point_graph() -> (Graph, NodeId, NodeId) {
    let mut graph = Graph::default();
    let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    graph.connect(number, point, "x").unwrap();
    (graph, number, point)
}

#[test]
fn point_drag_changes_only_requested_axes_and_roundtrips_history() {
    let (graph, number, point) = point_graph();
    let mut project = Project::new("verified drag", graph);
    let original = project.clone();
    let request = PointDragRequest {
        target: point,
        observed: [1., 0., 0.],
        requested: [4., -3., 0.],
    };
    let mut evaluator = Evaluator::default();
    let preview = prepare_point_drag(STAMP, &project.graph, request, &mut evaluator, &never)
        .unwrap()
        .unwrap();
    assert_eq!(preview.before(), [1., 0., 0.]);
    assert_eq!(preview.after(), [4., -3., 0.]);
    assert_eq!(
        preview.destinations(),
        &[(number, "value".to_owned()), (point, "y".to_owned())]
    );
    assert_eq!(project.graph, original.graph);
    let mut expected = original.graph.clone();
    expected
        .node_mut(number)
        .unwrap()
        .params
        .insert("value".into(), 4.);
    expected
        .node_mut(point)
        .unwrap()
        .params
        .insert("y".into(), -3.);
    assert_eq!(preview.candidate(), &expected);

    let mut history = History::default();
    assert!(preview.accept(STAMP, &mut project.graph, &never).unwrap());
    history.checkpoint_owned(original.clone());
    assert_eq!(project.graph, expected);
    assert!(history.undo(&mut project));
    assert_eq!(project.graph, original.graph);
    assert!(history.redo(&mut project));
    assert_eq!(project.graph, expected);
    let reloaded = decode_project(&encode_normal_copy(&project).unwrap()).unwrap();
    assert_eq!(reloaded.graph, expected);
    let output = evaluator.evaluate(&reloaded.graph, &never);
    assert_eq!(
        output.outputs[&point].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Point([4., -3., 0.])]
    );
}

#[test]
fn point_drag_refuses_stale_pick_and_nonfinite_or_out_of_range_request() {
    let (graph, _, point) = point_graph();
    let before = graph.clone();
    let mut evaluator = Evaluator::default();
    for (observed, requested) in [
        ([0., 0., 0.], [5., 0., 0.]),
        ([1., 0., 0.], [f64::NAN, 0., 0.]),
        ([1., 0., 0.], [100_001., 0., 0.]),
    ] {
        let request = PointDragRequest {
            target: point,
            observed,
            requested,
        };
        assert!(prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never).is_err());
        assert_eq!(graph, before);
    }
}

#[test]
fn point_drag_rejects_shared_changed_axis_but_preserves_untouched_wire() {
    let (mut graph, number, point) = point_graph();
    let other = graph.add(NodeKind::Point, [200., 0.]).unwrap();
    graph.connect(number, other, "x").unwrap();
    let before = graph.clone();
    let mut evaluator = Evaluator::default();
    let request = PointDragRequest {
        target: point,
        observed: [1., 0., 0.],
        requested: [2., 3., 0.],
    };
    assert!(prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never).is_err());
    assert_eq!(graph, before);
    let request = PointDragRequest {
        requested: [1., 3., 0.],
        ..request
    };
    let preview = prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never)
        .unwrap()
        .unwrap();
    assert_eq!(preview.destinations(), &[(point, "y".to_owned())]);
    assert!(preview.accept(STAMP, &mut graph, &never).unwrap());
    let output = evaluator.evaluate(&graph, &never);
    assert_eq!(
        output.outputs[&other].as_ref().unwrap().branches[&vec![0]],
        vec![Value::Point([1., 0., 0.])]
    );
    assert_eq!(graph.node(point).unwrap().inputs["x"], number);
}

#[test]
fn point_drag_never_guesses_one_item_from_a_list() {
    let mut graph = Graph::default();
    let series = graph.add(NodeKind::Series, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    graph.connect(series, point, "x").unwrap();
    let before = graph.clone();
    let mut evaluator = Evaluator::default();
    let request = PointDragRequest {
        target: point,
        observed: [0., 0., 0.],
        requested: [0., 3., 0.],
    };
    assert!(prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never).is_err());
    assert_eq!(graph, before);
}

#[test]
fn point_drag_noop_cancel_stale_revision_and_graph_change_are_nonmutating() {
    let (mut graph, _, point) = point_graph();
    let before = graph.clone();
    let mut evaluator = Evaluator::default();
    let request = PointDragRequest {
        target: point,
        observed: [1., 0., 0.],
        requested: [1., -0., 0.],
    };
    assert!(
        prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never)
            .unwrap()
            .is_none()
    );
    let request = PointDragRequest {
        requested: [2., 0., 0.],
        ..request
    };
    assert!(prepare_point_drag(STAMP, &graph, request, &mut evaluator, &|| true).is_err());
    let preview = prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never)
        .unwrap()
        .unwrap();
    let stale = Stamp {
        revision: STAMP.revision + 1,
        ..STAMP
    };
    assert!(preview.accept(stale, &mut graph, &never).is_err());
    assert_eq!(graph, before);
    let preview = prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never)
        .unwrap()
        .unwrap();
    graph.node_mut(point).unwrap().params.insert("z".into(), 4.);
    let changed = graph.clone();
    assert!(preview.accept(STAMP, &mut graph, &never).is_err());
    assert_eq!(graph, changed);
    let request = PointDragRequest {
        observed: [1., 0., 4.],
        requested: [2., 0., 4.],
        ..request
    };
    let preview = prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never)
        .unwrap()
        .unwrap();
    assert!(preview.accept(STAMP, &mut graph, &|| true).is_err());
    assert_eq!(graph, changed);
}

fn rectangle(closed: bool) -> Value {
    let nurbs = NurbsCurve::polyline(
        vec![[0., 0., 0.], [3., 0., 0.], [3., 2., 0.], [0., 2., 0.]],
        closed,
    )
    .unwrap();
    let geometry = CurveGeometry::nurbs(nurbs);
    Value::Curve(Arc::new(kb::curve_value(geometry, &never).unwrap()))
}

#[test]
fn profile_extrusion_preserves_source_and_has_analytic_volume() {
    let source = rectangle(true);
    let before = source.clone();
    for height in [4.0_f64, -4.] {
        let preview = prepare_profile_extrusion(STAMP, &source, height, &never).unwrap();
        assert_eq!(preview.source(), &before);
        let Value::Brep(body) = preview.result() else {
            panic!("expected native B-rep");
        };
        assert!(body.native_is_closed());
        assert!(!body.body().is_mesh());
        assert_eq!(body.face_count(), 6);
        let volume = solidcraft_kernel::measure_volume(body.body())
            .unwrap()
            .abs();
        assert!((volume - 24.).abs() < 1e-6, "{volume}");
        let (min_z, max_z) = body
            .preview()
            .vertices
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), point| {
                (lo.min(point[2]), hi.max(point[2]))
            });
        assert!((min_z - height.min(0.)).abs() < 1e-6);
        assert!((max_z - height.max(0.)).abs() < 1e-6);
        let result = preview.accept(STAMP, &never).unwrap();
        assert!(matches!(result, Value::Brep(_)));
        assert_eq!(source, before);
    }
}

#[test]
fn invalid_extrusion_and_stale_or_cancelled_accept_leave_profile_intact() {
    let source = rectangle(true);
    let before = source.clone();
    for height in [0., f64::INFINITY, f64::NAN] {
        assert!(prepare_profile_extrusion(STAMP, &source, height, &never).is_err());
    }
    assert!(prepare_profile_extrusion(STAMP, &rectangle(false), 4., &never).is_err());
    assert!(prepare_profile_extrusion(STAMP, &Value::Point([0.; 3]), 4., &never).is_err());
    assert!(prepare_profile_extrusion(STAMP, &source, 4., &|| true).is_err());
    let preview = prepare_profile_extrusion(STAMP, &source, 4., &never).unwrap();
    let stale = Stamp {
        session: STAMP.session + 1,
        ..STAMP
    };
    assert!(preview.accept(stale, &never).is_err());
    let preview = prepare_profile_extrusion(STAMP, &source, 4., &never).unwrap();
    assert!(preview.accept(STAMP, &|| true).is_err());
    assert_eq!(source, before);
}

#[test]
fn computed_changed_axis_and_nonplanar_or_sampled_profiles_are_refused() {
    let mut graph = Graph::default();
    let sum = graph.add(NodeKind::Add, [0., 0.]).unwrap();
    let point = graph.add(NodeKind::Point, [100., 0.]).unwrap();
    graph.connect(sum, point, "x").unwrap();
    let original = graph.clone();
    let request = PointDragRequest {
        target: point,
        observed: [10., 0., 0.],
        requested: [11., 0., 0.],
    };
    let mut evaluator = Evaluator::default();
    assert!(prepare_point_drag(STAMP, &graph, request, &mut evaluator, &never).is_err());
    assert_eq!(graph, original);

    let points = vec![[0., 0., 0.], [3., 0., 0.], [3., 2., 1.], [0., 2., 0.]];
    let nurbs = NurbsCurve::polyline(points, true).unwrap();
    let nonplanar = Value::Curve(Arc::new(
        kb::curve_value(CurveGeometry::nurbs(nurbs), &never).unwrap(),
    ));
    let legacy = Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [3., 0., 0.], [3., 2., 0.], [0., 2., 0.]],
        closed: true,
        geometry: None,
    }));
    for source in [nonplanar, legacy] {
        let before = source.clone();
        assert!(prepare_profile_extrusion(STAMP, &source, 4., &never).is_err());
        assert_eq!(source, before);
    }
}
