use nodes::model::{Graph, NodeKind};
use nodes::persistence::{History, Project, decode_project, encode_normal_copy};
use nodes::sketch_nodes::{
    parse, run,
    session::{SketchSession, SketchSolveState},
};
use solidcraft_geom::Vec2;
use solidcraft_sketch::{ConstraintKind, Sketch, conflicting_dimensions};

const RECT: &str = include_str!("fixtures/sketch_1053/rectangle.txt");
const PLATE: &str = include_str!("fixtures/sketch_1053/plate.txt");
const CAPSULE: &str = include_str!("fixtures/sketch_1053/capsule.txt");

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
}

fn point(sk: &Sketch, id: &str) -> Vec2 {
    sk.point(sk.resolve_point(id).unwrap()).unwrap()
}

fn radius(sk: &Sketch, id: &str) -> f64 {
    sk.radius(sk.curve_index(id).unwrap()).unwrap()
}

fn check_plate(sk: &Sketch, r: f64) {
    near(point(sk, "plate.p2").x, 60.0);
    near(point(sk, "plate.p2").y, 40.0);
    let center = point(sk, "bore.center");
    near(center.x, 20.0);
    near(center.y, 15.0);
    near(center.dist(point(sk, "guide.center")), 0.0);
    near(radius(sk, "bore"), r);
    near(radius(sk, "guide"), 6.0);
}

#[test]
fn typed_cad_and_text_node_share_the_solver() {
    let mut typed = SketchSession::from_sketch(parse(RECT).unwrap());
    let mut text = SketchSession::from_text(RECT).unwrap();
    let a = typed.solve();
    let b = text.solve();
    assert_eq!(a.state(), SketchSolveState::FullyConstrained);
    assert_eq!(b.state(), a.state());
    assert_eq!(a.dof(), Some(0));
    assert_eq!(typed.sketch(), text.sketch());
    let id = typed
        .sketch()
        .constraints
        .iter()
        .find(|c| matches!(c.kind, ConstraintKind::Length { .. }))
        .unwrap()
        .id
        .clone();
    let before = typed.clone();
    let attempt = typed.edit_dimensions(&[(&id, 20.0)]).unwrap();
    assert_eq!(attempt.state(), SketchSolveState::FullyConstrained);
    let edited = typed.into_sketch();
    near(point(&edited, "r.p2").x, 20.0);
    near(point(&edited, "r.p2").y, 8.0);
    near(point(before.sketch(), "r.p2").x, 12.0);
}

#[test]
fn plate_radius_edit_preserves_center_and_concentricity() {
    let mut session = SketchSession::from_text(PLATE).unwrap();
    assert_eq!(session.solve().state(), SketchSolveState::FullyConstrained);
    check_plate(session.sketch(), 4.0);
    let bore = session.sketch().curve_index("bore").unwrap();
    let id = session
        .sketch()
        .constraints
        .iter()
        .find(|k| matches!(k.kind, ConstraintKind::Radius { c, .. } if c == bore))
        .unwrap()
        .id
        .clone();
    let edit = session.edit_dimensions(&[(&id, 5.0)]).unwrap();
    assert_eq!(edit.state(), SketchSolveState::FullyConstrained);
    assert!(edit.report.max_residual <= 1e-6);
    check_plate(session.sketch(), 5.0);
    let output = run(PLATE, 1, &|| false).unwrap();
    assert_eq!(output.branches[&vec![0]].len(), 5);
}

#[test]
fn mechanical_capsule_has_closed_tangent_ends_and_equal_radii() {
    let mut session = SketchSession::from_text(CAPSULE).unwrap();
    let attempt = session.solve();
    assert!(attempt.committed, "{:?}", attempt.report);
    assert!(attempt.report.max_residual <= 1e-6);
    let sk = session.sketch();
    near(point(sk, "left.center").dist(Vec2::ZERO), 0.0);
    near(point(sk, "right.center").dist(Vec2::new(30.0, 0.0)), 0.0);
    near(radius(sk, "left"), 5.0);
    near(radius(sk, "right"), 5.0);
    for (id, x, y) in [
        ("bottom.start", 0.0, -5.0),
        ("bottom.end", 30.0, -5.0),
        ("top.start", 30.0, 5.0),
        ("top.end", 0.0, 5.0),
    ] {
        near(point(sk, id).dist(Vec2::new(x, y)), 0.0);
    }
    assert_eq!(
        sk.resolve_point("bottom.end"),
        sk.resolve_point("right.start")
    );
    assert_eq!(sk.resolve_point("top.end"), sk.resolve_point("left.start"));
    let output = run(CAPSULE, 1, &|| false).unwrap();
    assert_eq!(output.branches[&vec![0]].len(), 4);
}

#[test]
fn typed_geometry_orthogonality_angle_and_equal_length() {
    let mut sk = Sketch::new();
    let a = sk.add_point(Vec2::new(10.0, 0.0), Some("a")).unwrap();
    let b = sk.add_point(Vec2::new(0.0, 10.0), Some("b")).unwrap();
    let x = sk.add_line_pts(0, a, Some("x")).unwrap();
    let y = sk.add_line_pts(0, b, Some("y")).unwrap();
    for kind in [
        ConstraintKind::Horizontal { l: x },
        ConstraintKind::Perpendicular { a: x, b: y },
        ConstraintKind::Equal { a: x, b: y },
        ConstraintKind::Length { l: x, value: 10.0 },
        ConstraintKind::Angle {
            a: x,
            b: y,
            value: std::f64::consts::FRAC_PI_2,
            flip: false,
        },
    ] {
        sk.add_constraint(kind, None).unwrap();
    }
    let mut session = SketchSession::from_sketch(sk);
    let result = session.solve();
    assert!(result.committed, "{:?}", result.report);
    let sk = session.sketch();
    near(point(sk, "a").dist(Vec2::new(10.0, 0.0)), 0.0);
    near(point(sk, "b").dist(Vec2::new(0.0, 10.0)), 0.0);
    near(point(sk, "a").dist(Vec2::ZERO), 10.0);
    near(point(sk, "b").dist(Vec2::ZERO), 10.0);
}

#[test]
fn underconstraint_redundancy_and_conflict_are_not_the_same() {
    let mut session =
        SketchSession::from_text("point b 10 0\nline l origin b\nlength l 10\nlength l 10")
            .unwrap();
    let result = session.solve();
    assert_eq!(result.state(), SketchSolveState::UnderConstrained);
    assert_eq!(result.dof(), Some(1));
    assert!(!result.report.redundant.is_empty());
    assert!(result.conflicts.is_empty());
    let before = session.sketch().clone();
    let id = before.constraints[1].id.clone();
    let failed = session.edit_dimensions(&[(&id, 13.0)]).unwrap();
    assert_eq!(failed.state(), SketchSolveState::ConflictingDimensions);
    assert_eq!(failed.dof(), None);
    assert_eq!(failed.conflicts.len(), 1);
    assert_eq!(failed.conflicts[0].first_id, before.constraints[0].id);
    assert_eq!(failed.conflicts[0].second_id, id);
    assert_eq!(session.sketch(), &before);
    let message = session.failure_message(&failed);
    assert!(message.contains("矛盾"));
    assert!(message.contains("3 行目"));
    assert!(message.contains("4 行目"));
}

#[test]
fn reversed_point_pairs_and_reference_dimensions() {
    let mut sk = parse("point p 3 4\ndistance origin p 5\ndistance p origin 8").unwrap();
    let conflicts = conflicting_dimensions(&sk);
    assert_eq!(conflicts.len(), 1);
    near(conflicts[0].first_value, 5.0);
    near(conflicts[0].second_value, 8.0);
    sk.constraints[1].driven = true;
    assert!(conflicting_dimensions(&sk).is_empty());
    sk.constraints[1].driven = false;
    sk.constraints[1].param = Some("live_dimension".into());
    assert!(conflicting_dimensions(&sk).is_empty());
    sk.constraints[1].param = None;
    sk.constraints[1].kind.set_value(5.0 + 1e-7);
    assert!(conflicting_dimensions(&sk).is_empty());

    // A different, numerically unresolved problem is not a certified duplicate target.
    let mut session = SketchSession::from_text("point p 3 4\nfix p\ndistance origin p 10").unwrap();
    assert_eq!(session.solve().state(), SketchSolveState::Unresolved);
}

#[test]
fn existing_project_codec_and_history_preserve_sketch_source_and_geometry() {
    let mut graph = Graph::default();
    let id = graph.add(NodeKind::ExactSketch, [0.0, 0.0]).unwrap();
    graph.node_mut(id).unwrap().script = PLATE.to_owned();
    let mut project = Project::new("1053 plate", graph);
    let original = encode_normal_copy(&project).unwrap();
    let loaded = decode_project(&original).unwrap();
    assert_eq!(loaded, project);
    let source = &loaded.graph.node(id).unwrap().script;
    let mut session = SketchSession::from_text(source).unwrap();
    assert!(session.solve().committed);
    check_plate(session.sketch(), 4.0);

    let mut history = History::default();
    history.checkpoint(&project);
    let edited = PLATE.replace("radius bore 4", "radius bore 5");
    project.graph.node_mut(id).unwrap().script = edited;
    let changed = decode_project(&encode_normal_copy(&project).unwrap()).unwrap();
    let mut session = SketchSession::from_text(&changed.graph.node(id).unwrap().script).unwrap();
    assert!(session.solve().committed);
    check_plate(session.sketch(), 5.0);
    assert!(history.undo(&mut project));
    assert_eq!(project, loaded);
    assert!(history.redo(&mut project));
    assert_eq!(project, changed);
}

#[test]
fn drag_preserves_distance_and_rejects_invalid_or_fixed_motion() {
    let mut session = SketchSession::from_text("point p 3 4\ndistance origin p 5").unwrap();
    assert_eq!(session.solve().state(), SketchSolveState::UnderConstrained);
    let target = Vec2::new(0.0, 5.0);
    let initial_error = point(session.sketch(), "p").dist(target);
    let mut previous_error = initial_error;
    for _ in 0..12 {
        let before = session.sketch().clone();
        if session.drag_point("p", target, 0.5).unwrap() {
            let p = point(session.sketch(), "p");
            assert!((p.dist(Vec2::ZERO) - 5.0).abs() <= solidcraft_sketch::CONSISTENT);
            assert!(p.dist(target) <= previous_error + 1e-9);
            previous_error = p.dist(target);
        } else {
            assert_eq!(session.sketch(), &before);
        }
        assert_eq!(point(session.sketch(), "origin"), Vec2::ZERO);
    }
    assert!(previous_error < initial_error);
    let before = session.sketch().clone();
    let invalid = Vec2::new(f64::NAN, 0.0);
    assert!(!session.drag_point("p", invalid, 0.5).unwrap());
    assert!(!session.drag_point("p", target, 0.0).unwrap());
    assert!(!session.drag_point("origin", target, 0.5).unwrap());
    assert!(session.drag_point("missing", target, 0.5).is_err());
    assert_eq!(session.sketch(), &before);
}

#[test]
fn invalid_dimension_batches_leave_the_accepted_model_intact() {
    let mut session = SketchSession::from_text(RECT).unwrap();
    assert!(session.solve().committed);
    let before = session.sketch().clone();
    let ids: Vec<_> = before
        .constraints
        .iter()
        .filter(|c| matches!(c.kind, ConstraintKind::Length { .. }))
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(ids.len(), 2);
    for bad in [f64::NAN, f64::INFINITY, -1.0] {
        let result = session.edit_dimensions(&[(ids[0], 20.0), (ids[1], bad)]);
        assert!(result.is_err());
        assert_eq!(session.sketch(), &before);
    }
    let duplicate = session.edit_dimensions(&[(ids[0], 20.0), (ids[0], 21.0)]);
    assert!(duplicate.is_err());
    assert_eq!(session.sketch(), &before);
    assert!(
        session
            .edit_dimensions(&[(ids[0], 20.0)])
            .unwrap()
            .committed
    );
    near(point(session.sketch(), "r.p2").x, 20.0);
}
