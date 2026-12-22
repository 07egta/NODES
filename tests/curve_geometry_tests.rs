//! Mathematical expectations and graph regressions. CI must compile and execute these.
use nodes::curve_geometry::{self as cg, CurveGeometry, NurbsCurve};
use nodes::curve_nodes;
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeKind, Tree, Value};
use nodes::persistence;
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};
fn close(a: f64, b: f64, t: f64) {
    assert!((a - b).abs() <= t, "{a} != {b}, tol {t}");
}
fn near(a: [f64; 3], b: [f64; 3], t: f64) {
    assert!(cg::norm(cg::sub(a, b)) <= t, "{a:?} != {b:?}");
}
fn val(g: CurveGeometry) -> Value {
    Value::Curve(Arc::new(Curve {
        closed: g.closed().unwrap(),
        points: g.preview(32, &|| false).unwrap(),
        geometry: Some(g),
    }))
}
fn line(a: [f64; 3], b: [f64; 3]) -> Value {
    val(CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![a, b], false).unwrap(),
    ))
}
fn number(v: &Value) -> f64 {
    v.number().unwrap()
}
fn first(t: &Tree) -> &Value {
    t.branches.values().flatten().next().unwrap()
}
fn points(v: &[Value]) -> Vec<[f64; 3]> {
    v.iter()
        .map(|v| {
            if let Value::Point(p) = v {
                *p
            } else {
                panic!("point expected")
            }
        })
        .collect()
}

#[test]
fn adaptive_reduction_preserves_rational_arc_and_reversed_trim() {
    let arc = CurveGeometry::arc([0.; 3], [17., 0., 0.], [0., 17., 0.], 0., PI / 2.).unwrap();
    let mut n = arc.as_nurbs().unwrap().clone();
    for u in [0.0625, 0.25, 0.25, 0.37, 0.5, 0.63, 0.75, 0.9375] {
        n = n.insert_knot(u).unwrap();
    }
    let input = CurveGeometry::nurbs(n).subcurve(0.92, 0.12).unwrap();
    let (result, bound) = input.reduce_knots(1e-8, &|| false).unwrap();
    let out = result.as_nurbs().unwrap();
    assert_eq!(input.domain(), result.domain());
    assert_eq!(out.degree(), 2);
    assert_eq!(out.control_points().len(), 3);
    assert!(bound <= 1e-8);
    for i in 0..=2048 {
        let t = i as f64 / 2048.;
        near(
            input.point(t).unwrap(),
            result.point(t).unwrap(),
            bound + 1e-12,
        );
        close(cg::norm(result.point(t).unwrap()), 17., 1e-10);
    }
}

#[test]
fn a_narrow_peak_between_display_samples_survives_reduction() {
    let m = 0.314159265;
    let w = 2.0_f64.powi(-40);
    let points = vec![
        [0.; 3],
        [m - w, 0., 0.],
        [m, 1., 0.],
        [m + w, 0., 0.],
        [1., 0., 0.],
    ];
    let knots = vec![0., 0., m - w, m, m + w, 1., 1.];
    let n = NurbsCurve::new(1, points, vec![1.; 5], knots)
        .unwrap()
        .insert_knot(0.8)
        .unwrap();
    let g = CurveGeometry::nurbs(n);
    let (out, bound) = g.reduce_knots(0.001, &|| false).unwrap();
    assert_eq!(out.as_nurbs().unwrap().control_points().len(), 5);
    assert!(bound <= 0.001);
    near(out.point(m).unwrap(), [m, 1., 0.], bound + 1e-14);
    near(out.point(m + w).unwrap(), [m + w, 0., 0.], bound + 1e-14);
}

#[test]
fn loose_tolerance_never_collapses_a_closed_contour_into_a_point() {
    let c = CurveGeometry::nurbs(
        NurbsCurve::polyline(
            vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            true,
        )
        .unwrap(),
    );
    let (out, bound) = c.reduce_knots(100., &|| false).unwrap();
    assert!(out.closed().unwrap());
    assert!(out.as_nurbs().unwrap().control_points().len() >= 4);
    assert!(out.length_value(&|| false).unwrap() > 1.);
    assert!(bound <= 100.);
}

#[test]
fn adaptive_curve_node_round_trips_and_drives_control_extraction() {
    let mut graph = Graph::default();
    let center = graph.add(NodeKind::Point, [0.; 2]).unwrap();
    let arc = graph.add(NodeKind::CurveArc, [200., 0.]).unwrap();
    graph.connect(center, arc, "center").unwrap();
    graph
        .node_mut(arc)
        .unwrap()
        .params
        .insert("sweep".into(), 90.);
    let insert = graph.add(NodeKind::CurveInsertKnot, [400., 0.]).unwrap();
    graph.connect(arc, insert, "curve").unwrap();
    let reduce = graph.add(NodeKind::CurveReduceKnots, [600., 0.]).unwrap();
    graph.connect(insert, reduce, "curve").unwrap();
    let controls = graph.add(NodeKind::CurveControls, [800., 0.]).unwrap();
    graph.connect(reduce, controls, "curve").unwrap();
    let bytes =
        serde_json::to_vec(&persistence::Project::new("公差で曲線を単純化", graph)).unwrap();
    let mut graph = persistence::decode_project(&bytes).unwrap().graph;
    let mut evaluator = Evaluator::default();
    for (tolerance, count) in [(1e-7, 3), (0., 4), (0.01, 3)] {
        graph
            .node_mut(reduce)
            .unwrap()
            .params
            .insert("tolerance".into(), tolerance);
        let evaluation = evaluator.evaluate(&graph, &|| false);
        let values = &evaluation.outputs[&controls].as_ref().unwrap().branches[&vec![0]];
        assert_eq!(values.len(), count);
    }
}

#[test]
fn adaptive_reduction_cancels_and_rejects_invalid_or_periodic_input() {
    let points = (0..512).map(|i| [i as f64, 0., 0.]).collect::<Vec<_>>();
    let g = CurveGeometry::nurbs(NurbsCurve::uniform(points.clone(), 3, false).unwrap());
    for tolerance in [-0.1, f64::NAN, f64::INFINITY] {
        assert!(g.reduce_knots(tolerance, &|| false).is_err());
    }
    let calls = std::cell::Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() == 7
    };
    assert!(g.reduce_knots(0.01, &cancel).unwrap_err().contains("停止"));
    let periodic = CurveGeometry::nurbs(NurbsCurve::uniform(points, 3, true).unwrap());
    assert!(
        periodic
            .reduce_knots(0.01, &|| false)
            .unwrap_err()
            .contains("非周期")
    );
}
#[test]
fn rational_quarter_circle_has_exact_locus_and_analytic_curvature() {
    let n = NurbsCurve::new(
        2,
        vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        vec![1., 0.5_f64.sqrt(), 1.],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let g = CurveGeometry::nurbs(n);
    near(
        g.point(0.5).unwrap(),
        [0.5_f64.sqrt(), 0.5_f64.sqrt(), 0.],
        1e-13,
    );
    for i in 0..=100 {
        let t = i as f64 / 100.;
        let p = g.point(t).unwrap();
        close(cg::norm(p), 1., 2e-14);
        close(cg::dot(p, g.tangent(t).unwrap()), 0., 2e-13);
        close(g.curvature(t).unwrap(), 1., 1e-12);
    }
    close(g.length_table(&|| false).unwrap().total(), PI / 2., 1e-9);
}
#[test]
fn rational_tangent_is_stable_for_a_tiny_translated_span() {
    let delta = 2.0_f64.powi(-30);
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    for x in [0., 65_536.] {
        let curve = CurveGeometry::nurbs(
            NurbsCurve::new(
                1,
                vec![[x, 0., 0.], [x + delta, delta, 0.]],
                vec![1., 0.5],
                vec![0., 0., 1., 1.],
            )
            .unwrap(),
        );
        near(curve.tangent(0.5).unwrap(), [diagonal, diagonal, 0.], 1e-12);
        near(
            curve.reversed().tangent(0.5).unwrap(),
            [-diagonal, -diagonal, 0.],
            1e-12,
        );
        assert!(curve.tangent(f64::NAN).is_err());
    }
}

#[test]
fn tangent_keeps_the_native_right_side_at_a_trimmed_knot() {
    let curve =
        NurbsCurve::polyline(vec![[0., 0., 0.], [1., 0., 0.], [1., 2., 0.]], false).unwrap();
    let trimmed = CurveGeometry::nurbs(curve).subcurve(0., 0.5).unwrap();
    assert_eq!(trimmed.tangent(1.).unwrap(), [0., 1., 0.]);
    assert_eq!(trimmed.reversed().tangent(0.).unwrap(), [0., -1., 0.]);
}

#[test]
fn de_boor_knot_insertion_preserves_points_and_derivatives() {
    let g = CurveGeometry::arc([1., 2., 3.], [4., 0., 0.], [0., 4., 0.], 0., PI / 2.).unwrap();
    let old = g.as_nurbs().unwrap();
    let new = old.insert_knot(0.37).unwrap();
    assert_eq!(new.knots().len(), old.knots().len() + 1);
    for i in 0..=100 {
        let t = i as f64 / 100.;
        for (a, b) in old
            .derivatives(t)
            .unwrap()
            .into_iter()
            .zip(new.derivatives(t).unwrap())
        {
            near(a, b, 2e-11);
        }
    }
}
#[test]
fn periodic_uniform_curve_has_continuous_seam() {
    let n = NurbsCurve::uniform(
        vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        3,
        true,
    )
    .unwrap();
    let g = CurveGeometry::nurbs(n);
    assert!(g.periodic());
    assert!(g.closed().unwrap());
    near(g.point(0.).unwrap(), g.point(1.).unwrap(), 1e-12);
    near(
        g.derivatives(0.).unwrap()[1],
        g.derivatives(1.).unwrap()[1],
        1e-12,
    );
    near(
        g.derivatives(0.).unwrap()[2],
        g.derivatives(1.).unwrap()[2],
        1e-12,
    );
}
#[test]
fn interpolation_passes_through_chord_parameter_points() {
    let p = [[0., 0., 0.], [1., 2., 0.], [3., 4., 1.], [5., 0., 2.]];
    let n = NurbsCurve::interpolate(&p, 3, &|| false).unwrap();
    let total: f64 = p.windows(2).map(|w| cg::norm(cg::sub(w[1], w[0]))).sum();
    let mut length = 0.;
    for i in 0..p.len() {
        if i > 0 {
            length += cg::norm(cg::sub(p[i], p[i - 1]));
        }
        near(n.point(length / total).unwrap(), p[i], 1e-10);
    }
}
#[test]
fn parameter_is_not_arc_length() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::bezier(vec![[0., 0., 0.], [1., 0., 0.], [9., 0., 0.]]).unwrap(),
    );
    near(g.point(0.5).unwrap(), [2.75, 0., 0.], 1e-12);
    let tab = g.length_table(&|| false).unwrap();
    close(tab.total(), 9., 1e-10);
    let t = tab.parameter(&g, 4.5, &|| false).unwrap();
    assert!((t - 0.5).abs() > 0.1);
    near(g.point(t).unwrap(), [4.5, 0., 0.], 1e-10);
}
#[test]
fn helix_length_and_tangent_are_analytic() {
    let r = 3.;
    let h = 7.;
    let turns = 2.;
    let g =
        CurveGeometry::helix([0.; 3], [r, 0., 0.], [0., r, 0.], [0., 0., h], turns, 0.).unwrap();
    close(
        g.length_table(&|| false).unwrap().total(),
        (TAU * r * turns).hypot(h),
        1e-9,
    );
    near(g.point(0.25).unwrap(), [-r, 0., h * 0.25], 1e-12);
    let rev = g.reversed();
    near(rev.point(0.2).unwrap(), g.point(0.8).unwrap(), 1e-12);
    near(
        rev.tangent(0.2).unwrap(),
        cg::scale(g.tangent(0.8).unwrap(), -1.),
        1e-12,
    );
}
#[test]
fn three_points_circle_and_arc_and_degenerate_input() {
    let g = CurveGeometry::through_three([2., 0., 3.], [0., 2., 3.], [-2., 0., 3.], false).unwrap();
    near(g.point(0.).unwrap(), [2., 0., 3.], 1e-12);
    near(g.point(0.5).unwrap(), [0., 2., 3.], 1e-12);
    near(g.point(1.).unwrap(), [-2., 0., 3.], 1e-12);
    close(g.length_table(&|| false).unwrap().total(), 2. * PI, 1e-8);
    assert!(CurveGeometry::through_three([0.; 3], [1., 0., 0.], [2., 0., 0.], false).is_err());
    assert!(
        NurbsCurve::new(
            2,
            vec![[0.; 3]; 3],
            vec![1., 0., 1.],
            vec![0., 0., 0., 1., 1., 1.]
        )
        .is_err()
    );
    assert!(
        NurbsCurve::new(
            2,
            vec![[0.; 3]; 3],
            vec![1.; 3],
            vec![0., 0., 1., 0., 1., 1.]
        )
        .is_err()
    );
    assert!(g.point(-0.01).is_err());
    assert!(g.subcurve(0.2, 0.2).is_err());
    assert!(g.length_table(&|| true).is_err());
}
#[test]
fn intersections_include_endpoint_skew_and_parallel_cases() {
    let a = line([0., 0., 0.], [2., 0., 0.]);
    let b = line([1., -1., 0.], [1., 1., 0.]);
    let tol = Value::Number(1e-7);
    let run = |b: &Value| curve_nodes::run_item(NodeKind::CurveLineLine, &[&a, b, &tol], &|| false);
    near(points(&run(&b).unwrap())[0], [1., 0., 0.], 1e-12);
    assert!(run(&line([1., -1., 1.], [1., 1., 1.])).unwrap().is_empty());
    assert!(run(&line([0., 1., 0.], [2., 1., 0.])).is_err());
    assert!(run(&line([1., 0., 0.], [3., 0., 0.])).is_err());
    near(
        points(&run(&line([2., 0., 0.], [2., 1., 0.])).unwrap())[0],
        [2., 0., 0.],
        1e-12,
    );
    let o = Value::Point([1., 0., 0.]);
    let normal = Value::Point([1., 0., 0.]);
    near(
        points(
            &curve_nodes::run_item(NodeKind::CurveLinePlane, &[&a, &o, &normal, &tol], &|| {
                false
            })
            .unwrap(),
        )[0],
        [1., 0., 0.],
        1e-12,
    );
}
#[test]
fn closest_parameter_and_exact_subcurve() {
    let g = CurveGeometry::circle([0.; 3], [0., 0., 1.], 10.).unwrap();
    let t = g.closest_parameter([0., 15., 0.], &|| false).unwrap();
    near(g.point(t).unwrap(), [0., 10., 0.], 1e-6);
    let s = g.subcurve(0.2, 0.8).unwrap();
    for i in 0..=10 {
        let t = i as f64 / 10.;
        near(s.point(t).unwrap(), g.point(0.2 + 0.6 * t).unwrap(), 1e-12);
    }
}
#[test]
fn graph_circle_resolution_independent_and_affine_retains_precision() {
    let mut graph = Graph::default();
    let c = graph.add(NodeKind::Circle, [0.; 2]).unwrap();
    let l = graph.add(NodeKind::CurveLength, [0.; 2]).unwrap();
    let m = graph.add(NodeKind::Move, [0.; 2]).unwrap();
    let w = graph.add(NodeKind::Wave, [0.; 2]).unwrap();
    graph.connect(c, l, "curve").unwrap();
    graph.connect(c, m, "geometry").unwrap();
    graph.connect(c, w, "geometry").unwrap();
    graph
        .node_mut(c)
        .unwrap()
        .params
        .insert("segments".into(), 8.);
    graph.node_mut(m).unwrap().params.insert("x".into(), 10.);
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    close(
        number(first(ev.outputs[&l].as_ref().unwrap())),
        30. * TAU,
        1e-6,
    );
    if let Value::Curve(c) = first(ev.outputs[&m].as_ref().unwrap()) {
        assert_eq!(c.points.len(), 8);
        near(
            c.geometry.as_ref().unwrap().point(0.).unwrap(),
            [40., 0., 0.],
            1e-12,
        );
    } else {
        panic!("curve expected");
    }
    if let Value::Curve(c) = first(ev.outputs[&w].as_ref().unwrap()) {
        assert!(c.geometry.is_none());
    } else {
        panic!("curve expected");
    }
}
#[test]
fn tree_branches_preserved_and_examples_round_trip() {
    let mut graph = Graph::default();
    let c = graph.add(NodeKind::Circle, [0.; 2]).unwrap();
    let range = graph.add(NodeKind::Range, [0.; 2]).unwrap();
    graph
        .node_mut(range)
        .unwrap()
        .params
        .insert("start".into(), 10.);
    graph
        .node_mut(range)
        .unwrap()
        .params
        .insert("end".into(), 20.);
    graph
        .node_mut(range)
        .unwrap()
        .params
        .insert("count".into(), 2.);
    graph.connect(range, c, "radius").unwrap();
    let graft = graph.add(NodeKind::Graft, [0.; 2]).unwrap();
    let input = NodeKind::Graft.spec().inputs[0].key;
    graph.connect(c, graft, input).unwrap();
    let divide = graph.add(NodeKind::CurveDivide, [0.; 2]).unwrap();
    graph.connect(graft, divide, "curve").unwrap();
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    let branches = &ev.outputs[&divide].as_ref().unwrap().branches;
    assert_eq!(branches.len(), 2);
    for values in branches.values() {
        assert_eq!(values.len(), 10);
    }
    for file in [
        "11-circle-divisions.morph",
        "12-helix-frames.morph",
        "13-furniture-profile.morph",
        "14-offset-preview.morph",
        "15-line-intersection.morph",
        "16-trim-loft.morph",
    ] {
        let original = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/curves")
            .join(file);
        let project = persistence::load(&original).unwrap_or_else(|e| panic!("{file}: {e}"));
        let ev = Evaluator::default().evaluate(&project.graph, &|| false);
        assert!(!ev.outputs.is_empty());
        for (id, result) in &ev.outputs {
            assert!(result.is_ok(), "{file} node {id}: {result:?}");
        }
        let path =
            std::env::temp_dir().join(format!("morphlet-curve-{}-{file}", std::process::id()));
        persistence::save(&path, &project).unwrap();
        let loaded = persistence::load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(loaded, project);
        let again = Evaluator::default().evaluate(&loaded.graph, &|| false);
        assert_eq!(again.outputs, ev.outputs);
    }
}

#[test]
fn arc_with_a_huge_start_angle_keeps_its_small_sweep() {
    // start is far beyond one turn; the 1 mrad sweep must still be 1 mrad long.
    let start = TAU * 1_000_000. + 1.;
    let sweep = 1e-3;
    let g = CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], start, sweep).unwrap();
    let a = g.point(0.).unwrap();
    let b = g.point(1.).unwrap();
    close(cg::norm(cg::sub(b, a)), 2. * (sweep / 2.).sin(), 1e-12);
    close(cg::norm(a), 1., 1e-12);
    close(cg::norm(b), 1., 1e-12);
    // The same arc written with the reduced start angle is the same curve.
    let reduced = start.rem_euclid(TAU);
    let h = CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], reduced, sweep).unwrap();
    near(g.point(0.5).unwrap(), h.point(0.5).unwrap(), 1e-15);
    // Negative large start and negative sweep.
    let n = CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], -start, -sweep).unwrap();
    close(
        cg::norm(cg::sub(n.point(1.).unwrap(), n.point(0.).unwrap())),
        2. * (sweep / 2.).sin(),
        1e-12,
    );
}

#[test]
fn arc_start_inside_one_turn_is_unchanged() {
    let g = CurveGeometry::arc([1., 2., 3.], [4., 0., 0.], [0., 4., 0.], 0.75, 2.).unwrap();
    near(
        g.point(0.).unwrap(),
        [1. + 4. * 0.75f64.cos(), 2. + 4. * 0.75f64.sin(), 3.],
        1e-15,
    );
}

/// Regression tests moved from polyline_empty_sibling_graph.rs.
mod polyline_empty_sibling_graph {
    use nodes::engine::Evaluator;
    use nodes::model::Value;
    use nodes::persistence;

    #[test]
    fn saved_polyline_keeps_an_empty_branch_without_dropping_its_valid_sibling() {
        let mut document =
            persistence::decode_project(include_bytes!("fixtures/polyline-empty-sibling.morph"))
                .unwrap();
        let mut evaluator = Evaluator::default();
        let mut run = |p: &persistence::Project| {
            let reopened = persistence::decode_project(&serde_json::to_vec(p).unwrap()).unwrap();
            evaluator.evaluate(&reopened.graph, &|| false)
        };
        let output = run(&document);
        let tree = output.outputs[&5].as_ref().unwrap();
        assert_eq!(tree.branches.len(), 2);
        assert!(tree.branches[&vec![0, 0]].is_empty());
        let [Value::Curve(curve)] = tree.branches[&vec![1, 0]].as_slice() else {
            panic!("expected one exact polyline in the valid branch");
        };
        assert!(curve.geometry.is_some());
        assert!(!curve.closed);
        assert_eq!(curve.points, [[10., 0., 0.], [20., 0., 0.]]);

        document
            .graph
            .node_mut(0)
            .unwrap()
            .params
            .insert("count".into(), 1.);
        let singleton = run(&document);
        let error = singleton.outputs[&5].as_ref().unwrap_err();
        assert!(
            error.contains("枝 {0;0}") && error.contains("曲線には"),
            "{error}"
        );
    }
}

#[test]
fn helix_torsion_matches_closed_form_and_planar_curve_has_none() {
    // r(theta) = (a cos theta, a sin theta, b theta) has torsion b / (a^2 + b^2).
    let (a, h, turns) = (3., 7., 2.);
    let g =
        CurveGeometry::helix([0.; 3], [a, 0., 0.], [0., a, 0.], [0., 0., h], turns, 0.).unwrap();
    let b = h / (TAU * turns);
    for t in [0.1, 0.37, 0.9] {
        close(g.torsion(t).unwrap(), b / (a * a + b * b), 1e-10);
    }
    let flat = CurveGeometry::helix([0.; 3], [a, 0., 0.], [0., a, 0.], [0.; 3], turns, 0.).unwrap();
    close(flat.torsion(0.5).unwrap(), 0., 1e-12);
}

mod exact_torsion {
    use nodes::curve_geometry::{CurveGeometry, NurbsCurve};

    #[test]
    fn torsion_stays_in_the_actual_span_of_a_knot() {
        let c = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0., 1., 0.], [0., 0., 0.], [1., 0., 0.], [1., 0., 1.]],
                vec![1.; 4],
                vec![0., 0., 0., 0.5, 1., 1., 1.],
            )
            .unwrap(),
        );
        eprintln!("torsion at C1 knot: {:?}", c.torsion(0.5));
        assert!(c.torsion(0.5).is_err());
        for t in [0.0, 0.499_999, 0.500_001, 1.0] {
            assert_eq!(c.torsion(t).unwrap(), 0.0);
        }
        // The same knot is a valid one-sided endpoint of each trimmed curve.
        for (from, to) in [(0., 0.5), (0.5, 1.), (0.5, 0.), (1., 0.5)] {
            let piece = c.subcurve(from, to).unwrap();
            assert_eq!(piece.torsion(0.).unwrap(), 0.);
            assert_eq!(piece.torsion(1.).unwrap(), 0.);
        }
    }

    #[test]
    fn inserting_a_knot_does_not_make_a_smooth_spatial_cubic_lose_torsion() {
        // x=t, y=t², z=t³. (r'×r'')·r'''=12, |r'×r''|²=36t⁴+36t²+4.
        let control = vec![
            [0., 0., 0.],
            [1. / 3., 0., 0.],
            [2. / 3., 1. / 3., 0.],
            [1., 1., 1.],
        ];
        let n = NurbsCurve::bezier(control).unwrap();
        let c = CurveGeometry::nurbs(n.insert_knot(0.5).unwrap());
        let r = c.reversed();
        for t in [0.0_f64, 0.35, 0.499_999, 0.5, 0.500_001, 1.0] {
            let want = 12. / (36. * t.powi(4) + 36. * t.powi(2) + 4.);
            assert!((c.torsion(t).unwrap() - want).abs() < 2e-13);
            assert!((r.torsion(1. - t).unwrap() - want).abs() < 2e-13);
        }
    }

    #[test]
    fn analytic_helix_torsion_and_straight_line_control() {
        let c = CurveGeometry::helix([0.; 3], [2., 0., 0.], [0., 2., 0.], [0., 0., 3.], 1., 0.)
            .unwrap();
        let b = 3. / std::f64::consts::TAU;
        let want = b / (4. + b * b);
        for t in [0., 0.37, 0.5, 1.] {
            assert!((c.torsion(t).unwrap() - want).abs() < 2e-14);
        }
        let line = CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [1., 0., 0.]]).unwrap());
        assert!(line.torsion(0.5).is_err());
    }
}

#[test]
fn normalized_torsion_checks_real_knot_even_when_native_round_trip_misses() {
    let native_knot = 0.21_f64;
    let t = native_knot / 3.;
    assert_ne!(3. * t, native_knot);
    assert_ne!(3. * t.next_up(), native_knot);
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            3,
            vec![
                [0.; 3],
                [1., 0., 0.],
                [2., 1., 0.],
                [3., 1., 1.],
                [4., 3., 4.],
            ],
            vec![1.; 5],
            vec![0., 0., 0., 0., native_knot, 3., 3., 3., 3.],
        )
        .unwrap(),
    );
    let before = curve.torsion(t - 1e-8).unwrap();
    let after = curve.torsion(t + 1e-8).unwrap();
    assert!((before - after).abs() > 1.);
    assert!(curve.torsion(t.next_up()).unwrap().is_finite());
    assert!(curve.torsion(t).unwrap_err().contains("3階まで"));
    let reversed = curve.reversed();
    let reverse_t = (native_knot - 3.) / -3.;
    assert!(reversed.torsion(reverse_t).unwrap_err().contains("3階まで"));

    // Inserting a knot into a smooth cubic preserves its analytic jet.
    let smooth = NurbsCurve::new(
        3,
        vec![[0.; 3], [1. / 3., 0., 0.], [2. / 3., 1. / 3., 0.], [1.; 3]],
        vec![1.; 4],
        vec![0., 0., 0., 0., 3., 3., 3., 3.],
    )
    .unwrap();
    let reference = CurveGeometry::nurbs(smooth.clone());
    let refined = CurveGeometry::nurbs(smooth.insert_knot(native_knot).unwrap());
    assert!((refined.torsion(t).unwrap() - reference.torsion(t).unwrap()).abs() < 1e-9);
}

#[test]
fn torsion_refuses_ambiguous_normalized_knots_and_preserves_exact_trim_endpoint() {
    let k = 0.21_f64;
    let near = k.next_up();
    assert_ne!(k, near);
    let t = (k + 10.) / 20.;
    assert_eq!(t, (near + 10.) / 20.);
    let ambiguous = CurveGeometry::nurbs(
        NurbsCurve::new(
            3,
            vec![
                [0.; 3],
                [1., 0., 0.],
                [2., 1., 0.],
                [3., 1., 1.],
                [4., 3., 4.],
                [5., 5., 6.],
            ],
            vec![1.; 6],
            vec![-10., -10., -10., -10., k, near, 10., 10., 10., 10.],
        )
        .unwrap(),
    );
    assert!(
        ambiguous
            .torsion(t)
            .unwrap_err()
            .contains("一意に定義できません")
    );

    let base = NurbsCurve::new(
        3,
        vec![
            [0.; 3],
            [1., 0., 0.],
            [2., 1., 0.],
            [3., 1., 1.],
            [4., 3., 4.],
        ],
        vec![1.; 5],
        vec![0., 0., 0., 0., k, 3., 3., 3., 3.],
    )
    .unwrap();
    let before_knot = CurveGeometry::nurbs_on_interval(base.clone(), [0.15, k]).unwrap();
    let almost_end = 1.0_f64.next_down();
    assert_eq!((1. - almost_end) * 0.15 + almost_end * k, k);
    let inward_before = before_knot.torsion(1.).unwrap();
    assert_eq!(before_knot.torsion(almost_end).unwrap(), inward_before);
    let reverse_almost_start = 0.0_f64.next_up();
    let reversed = before_knot.reversed();
    assert_eq!(
        (1. - reverse_almost_start) * k + reverse_almost_start * 0.15,
        k
    );
    assert_eq!(
        reversed.torsion(reverse_almost_start).unwrap(),
        reversed.torsion(0.).unwrap()
    );

    let from_knot = CurveGeometry::nurbs_on_interval(base, [k, 3.]).unwrap();
    let inward = from_knot.torsion(0.).unwrap();
    assert!(inward.is_finite());
    assert!((inward - from_knot.reversed().torsion(1.).unwrap()).abs() < 1e-12);
}

#[test]
fn cubic_torsion_preserves_rounded_smooth_insertions_without_hiding_small_breaks() {
    let controls = vec![[0.; 3], [1. / 3., 0., 0.], [2. / 3., 1. / 3., 0.], [1.; 3]];
    for (a, b) in [
        (0., 3.),
        (-10., 10.),
        (-16., -9.),
        (127., 128.),
        (-0.125, 0.0625),
        (1e7, 1e7 + 63.),
    ] {
        let base = NurbsCurve::new(
            3,
            controls.clone(),
            vec![1.; 4],
            [a; 4].into_iter().chain([b; 4]).collect(),
        )
        .unwrap();
        for j in 1..256 {
            let t = f64::from(j) / 257.;
            let k = (1. - t) * a + t * b;
            let u = (k - a) / (b - a);
            let inserted = base.insert_knot(k).unwrap();
            let curve = CurveGeometry::nurbs(inserted.clone());
            // x=u, y=u², z=u³. Narrow spans amplify control rounding.
            let expected = 12. / (36. * u.powi(4) + 36. * u.powi(2) + 4.);
            for (c, q) in [(curve.clone(), u), (curve.reversed(), (k - b) / (a - b))] {
                assert!((c.torsion(q).unwrap() - expected).abs() < 1e-11);
            }

            // A distinct stored net with a small but real break must not be
            // accepted via the smooth-insertion fallback.
            if a == 0. {
                for delta in [-1e-10, 1e-10] {
                    let mut altered = inserted.control_points();
                    altered[2][1] += delta;
                    let broken = CurveGeometry::nurbs(
                        NurbsCurve::new(3, altered, vec![1.; 5], inserted.knots().to_vec())
                            .unwrap(),
                    );
                    assert!(broken.torsion(u).unwrap_err().contains("3階まで"));
                }
            }
        }
    }
}

#[test]
fn cubic_torsion_witness_does_not_invent_curvature_or_speed() {
    let dir = [1., 3., 7.];
    let straight =
        NurbsCurve::bezier((0..=3).map(|i| dir.map(|v| v * f64::from(i))).collect()).unwrap();
    for j in [15, 103] {
        let t = f64::from(j) / 257.;
        assert!(CurveGeometry::nurbs(straight.clone()).torsion(t).is_err());
        let refined = CurveGeometry::nurbs(straight.insert_knot(t).unwrap());
        for (c, parameter) in [(refined.clone(), t), (refined.reversed(), 1. - t)] {
            assert!(c.torsion(parameter).unwrap_err().contains("曲率"));
        }
    }

    let stationary = NurbsCurve::bezier(vec![
        [3., -1., 0.],
        [-1., 1., 0.],
        [-1., -1., 0.],
        [3., 1., 0.],
    ])
    .unwrap();
    assert!(
        CurveGeometry::nurbs(stationary.insert_knot(0.5).unwrap())
            .torsion(0.5)
            .is_err()
    );
}

#[test]
fn cubic_torsion_witness_retains_resolved_small_curvature_in_both_directions() {
    let delta = 1e-6_f64;
    let t = 15_f64 / 257.;
    let curve = NurbsCurve::bezier(vec![
        [0.; 3],
        [1. / 3., 0., 0.],
        [2. / 3., delta / 3., 0.],
        [1., delta, delta],
    ])
    .unwrap();
    let refined = CurveGeometry::nurbs(curve.insert_knot(t).unwrap());
    // For C(t)=(t, delta*t^2, delta*t^3), cancel delta^2 in the torsion formula.
    let expected = 12. / (36. * delta.powi(2) * t.powi(4) + 36. * t.powi(2) + 4.);
    for (c, parameter) in [(refined.clone(), t), (refined.reversed(), 1. - t)] {
        assert!((c.torsion(parameter).unwrap() - expected).abs() < 2e-10);
    }
}

// Regression: sampled curve-plane contacts are reported once on each side and without duplicates.
mod curve_plane_contacts {
    use nodes::engine::Evaluator;
    use nodes::gh_curve_surface::run_item;
    use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Tree, Value};
    use nodes::persistence::{Project, decode_project};
    use std::sync::Arc;

    fn node(graph: &mut Graph, kind: K) -> NodeId {
        graph.add(kind, [0.; 2]).unwrap()
    }

    fn points(values: &[Value]) -> Vec<[f64; 3]> {
        values
            .iter()
            .map(|v| match v {
                Value::Point(p) => *p,
                _ => panic!("unexpected {v:?}"),
            })
            .collect()
    }

    fn contact(path: &[[f64; 3]], closed: bool) -> Vec<[f64; 3]> {
        let c = Value::Curve(Arc::new(Curve {
            points: path.to_vec(),
            closed,
            geometry: None,
        }));
        let args = [&c, &Value::Number(0.), &Value::Number(0.)];
        points(&run_item(K::CurvePlaneIntersect, &args, &|| false).unwrap())
    }

    #[test]
    fn contacts_are_ordered_and_not_side_dependent() {
        let p = [0., 1., 0.];
        for sign in [-1., 1.] {
            let a = [sign, 0., 0.];
            let b = [sign, 2., 0.];
            assert_eq!(contact(&[a, p, b], false), [p]);
            assert_eq!(contact(&[a, p], false), [p]);
            assert_eq!(contact(&[p, a], false), [p]);
            assert_eq!(contact(&[p, a, b], true), [p]);
            // Same spatial point can be visited again at another curve parameter.
            assert_eq!(contact(&[a, p, b, p], false), [p, p]);
        }

        assert_eq!(
            contact(&[[-2., 0., 0.], [2., 6., 0.], [-2., 8., 0.]], false),
            [[0., 3., 0.], [0., 7., 0.]]
        );
        let q = [0., 2., 0.];
        assert_eq!(contact(&[[-1., 0., 0.], p, q, [1., 3., 0.]], false), [p, q]);
        assert!(contact(&[p, q], false).is_empty());
    }

    #[test]
    fn saved_graph_returns_one_point_for_either_tangent_side() {
        for sign in [-1., 1.] {
            let mut graph = Graph::default();
            let ids = [sign, 0., sign].map(|x| {
                let id = node(&mut graph, K::Point);
                graph.node_mut(id).unwrap().params.insert("x".into(), x);
                id
            });
            for (id, y) in ids.into_iter().zip([0., 1., 2.]) {
                graph.node_mut(id).unwrap().params.insert("y".into(), y);
            }
            let merge = node(&mut graph, K::MergeTree);
            graph.connect(ids[0], merge, "a").unwrap();
            graph.connect(ids[1], merge, "b").unwrap();
            let merged = node(&mut graph, K::MergeTree);
            graph.connect(merge, merged, "a").unwrap();
            graph.connect(ids[2], merged, "b").unwrap();
            let curve = node(&mut graph, K::CurvePolyline);
            graph.connect(merged, curve, "points").unwrap();
            let hit = node(&mut graph, K::CurvePlaneIntersect);
            graph
                .node_mut(hit)
                .unwrap()
                .params
                .insert("axis".into(), 0.);
            graph.connect(curve, hit, "curve").unwrap();
            let project = Project::new("Curve plane tangent QA", graph);
            let stored = serde_json::to_vec(&project).unwrap();
            let graph = decode_project(&stored).unwrap().graph;
            let result = Evaluator::default().evaluate(&graph, &|| false);
            let point_tree: &Tree = result.outputs[&hit].as_ref().unwrap();
            assert_eq!(point_tree.branches.len(), 1);
            assert_eq!(points(&point_tree.branches[&vec![0]]), [[0., 1., 0.]]);
        }
    }
}

/// Regression tests moved from curve_extend_end_tangents.rs.
mod curve_extend_end_tangents {
    use nodes::engine::Evaluator;
    use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
    use nodes::persistence::{Project, decode_project};
    use std::sync::Arc;

    fn add_node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
        let id = g.add(kind, [0.; 2]).unwrap();
        for &(key, value) in params {
            g.node_mut(id).unwrap().params.insert(key.into(), value);
        }
        id
    }

    fn validate(p: [f64; 3], expected: [f64; 3]) {
        for (axis, (value, want)) in p.into_iter().zip(expected).enumerate() {
            assert!(
                (value - want).abs() < 1e-10,
                "axis {axis}: {value} != {want}"
            );
        }
    }

    #[test]
    fn saved_quarter_arc_extends_tangent_at_both_ends_in_either_direction() {
        let mut g = Graph::default();
        let center = add_node(&mut g, K::Point, &[]);
        let arc = add_node(
            &mut g,
            K::CurveArc,
            &[("radius", 20.), ("start", 0.), ("sweep", 90.)],
        );
        g.connect(center, arc, "center").unwrap();
        let reverse = add_node(&mut g, K::CurveReverse, &[]);
        g.connect(arc, reverse, "curve").unwrap();
        let mut targets = Vec::new();
        for (src, ext, expected) in [
            (arc, [10., 10.], [[20., -10., 0.], [-10., 20., 0.]]),
            (reverse, [10., 10.], [[-10., 20., 0.], [20., -10., 0.]]),
            (arc, [0., 10.], [[20., 0., 0.], [-10., 20., 0.]]),
        ] {
            let extend = add_node(
                &mut g,
                K::CurveExtend,
                &[("start", ext[0]), ("end", ext[1])],
            );
            g.connect(src, extend, "curve").unwrap();
            let start = add_node(&mut g, K::CurveStart, &[]);
            let end = add_node(&mut g, K::CurveEnd, &[]);
            g.connect(extend, start, "curve").unwrap();
            g.connect(extend, end, "curve").unwrap();
            targets.push((src, ext, [start, end], expected));
        }
        let data = serde_json::to_vec(&Project::new("Arc tangent extension QA", g)).unwrap();
        let graph = decode_project(&data).unwrap().graph;
        let r = Evaluator::default().evaluate(&graph, &|| false);
        for (_, _, ids, expected) in targets {
            for (id, wanted) in ids.into_iter().zip(expected) {
                let pts = &r.outputs[&id].as_ref().unwrap().branches[&vec![0]];
                let [Value::Point(actual)] = pts.as_slice() else {
                    panic!("expected one endpoint");
                };
                validate(*actual, wanted);
            }
        }
    }

    #[test]
    fn plain_bent_polyline_extends_along_its_first_and_last_edges() {
        let input = Value::Curve(Arc::new(Curve {
            points: vec![[0., 0., 0.], [10., 0., 0.], [10., 5., 0.]],
            closed: false,
            geometry: None,
        }));
        let values = nodes::gh_curve_surface::run_item(
            K::CurveExtend,
            &[&input, &Value::Number(2.), &Value::Number(3.)],
            &|| false,
        )
        .unwrap();
        let [Value::Curve(curve)] = values.as_slice() else {
            panic!("expected one curve");
        };
        assert!(!curve.closed);
        assert_eq!(
            curve.points,
            [
                [-2., 0., 0.],
                [0., 0., 0.],
                [10., 0., 0.],
                [10., 5., 0.],
                [10., 8., 0.]
            ]
        );
    }
}

/// Regression tests moved from curve_tween_identity.rs.
mod curve_tween_identity {
    use nodes::engine::Evaluator;
    use nodes::model::{Curve, Graph, NodeId, NodeKind as K, Value};
    use nodes::persistence::{Project, decode_project};
    use std::f64::consts::{SQRT_2, TAU};
    use std::sync::Arc;

    fn add_node(g: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
        let id = g.add(kind, [0.; 2]).unwrap();
        for &(key, value) in params {
            g.node_mut(id).unwrap().params.insert(key.into(), value);
        }
        id
    }

    fn length_node(g: &mut Graph, source: NodeId) -> NodeId {
        let id = add_node(g, K::CurveLength, &[]);
        g.connect(source, id, "curve").unwrap();
        id
    }

    #[test]
    fn saved_tween_factors_zero_and_one_keep_exact_source_circles() {
        let mut g = Graph::default();
        let a = add_node(&mut g, K::Circle, &[("radius", 20.), ("segments", 64.)]);
        let b = add_node(&mut g, K::Circle, &[("radius", 40.), ("segments", 48.)]);
        let lengths = [length_node(&mut g, a), length_node(&mut g, b)];
        let mut cases = Vec::new();
        for factor in [0., 0.5, 1.] {
            let target = add_node(
                &mut g,
                K::CurveTween,
                &[("factor", factor), ("samples", 4.)],
            );
            g.connect(a, target, "a").unwrap();
            g.connect(b, target, "b").unwrap();
            let length = length_node(&mut g, target);
            cases.push((factor, target, length));
        }
        let data = serde_json::to_vec(&Project::new("CurveTween exact endpoints", g)).unwrap();
        let graph = decode_project(&data).unwrap().graph;
        let r = Evaluator::default().evaluate(&graph, &|| false);
        let get = |id| &r.outputs[&id].as_ref().unwrap().branches[&vec![0]][0];
        for (factor, target, length) in cases {
            let (expected, source) = match factor {
                0. => (20. * TAU, Some((a, lengths[0]))),
                1. => (40. * TAU, Some((b, lengths[1]))),
                _ => (4. * 30. * SQRT_2, None),
            };
            let measured = get(length).number().unwrap();
            assert!(
                (measured - expected).abs() < 1e-8,
                "{measured} != {expected}"
            );
            let Value::Curve(actual) = get(target) else {
                panic!("expected one curve");
            };
            if let Some((src, source_length)) = source {
                assert_eq!(measured, get(source_length).number().unwrap());
                let Value::Curve(original) = get(src) else {
                    panic!("expected source curve");
                };
                assert!(Arc::ptr_eq(actual, original));
            } else {
                assert_eq!(actual.points.len(), 4);
            }
            assert!(actual.closed);
        }
    }

    #[test]
    fn open_closed_incompatibility_is_checked_even_at_blend_boundaries() {
        let shape = |closed| {
            Value::Curve(Arc::new(Curve {
                points: vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]],
                closed,
                geometry: None,
            }))
        };
        let open = shape(false);
        let closed = shape(true);
        for factor in [0., 0.5, 1.] {
            let err = nodes::gh_curve_surface::run_item(
                K::CurveTween,
                &[&open, &closed, &Value::Number(factor), &Value::Number(4.)],
                &|| false,
            )
            .unwrap_err();
            assert!(err.contains("両方とも"));
        }
    }
}

// Hostile-input regressions: degenerate, tiny, huge and non-finite inputs must
// return Ok or Err and never panic or hang.
#[test]
fn hostile_inputs_never_panic_bh_geom() {
    use nodes::subd::Cage;
    let no = &|| false;
    let nan = f64::NAN;
    let inf = f64::INFINITY;
    let tau = std::f64::consts::TAU;

    // Tiny radius arcs used to be rejected because cross(x, y) underflowed to zero.
    let tiny = CurveGeometry::arc([0.; 3], [1e-170, 0., 0.], [0., 1e-170, 0.], 0., 1.).unwrap();
    // Adaptive quadrature: a relative error near 3e-13 is expected, not round-off only.
    close(tiny.length_value(no).unwrap(), 1e-170, 1e-182);
    let _ = CurveGeometry::arc([0.; 3], [1e-310, 0., 0.], [0., 1e-310, 0.], 0., 1.)
        .map(|c| c.point(0.5));
    let _ =
        CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], 0., 1e-300).map(|c| c.point(0.5));
    let _ = CurveGeometry::arc([0.; 3], [1., 0., 0.], [1., 1e-9, 0.], 0., 1.).map(|c| c.point(1.));
    assert!(CurveGeometry::arc([0.; 3], [1., 0., 0.], [2., 0., 0.], 0., 1.).is_err());
    assert!(CurveGeometry::arc([0.; 3], [0.; 3], [0., 1., 0.], 0., 1.).is_err());
    let _ = CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], 1e300, PI_HALF())
        .map(|c| c.point(1.));
    let _ = CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], -1e300, tau)
        .map(|c| c.preview(64, no));
    let _ = CurveGeometry::arc([1e9; 3], [1., 0., 0.], [0., 1., 0.], 0., 1e-9)
        .map(|c| c.length_table(no));
    let _ = CurveGeometry::arc([0.; 3], [1., 0., 0.], [0., 1., 0.], 0., f64::NAN);

    // Huge coordinates used to overflow the area product and reject valid triangles.
    let huge =
        CurveGeometry::through_three([0.; 3], [1e160, 0., 0.], [0., 1e160, 0.], false).unwrap();
    near(huge.point(0.).unwrap(), [0.; 3], 1e146);
    near(huge.point(1.).unwrap(), [0., 1e160, 0.], 1e146);
    let _ = CurveGeometry::through_three([0.; 3], [1e100, 0., 0.], [0., 1e100, 0.], true)
        .map(|c| c.length_value(no));
    // The arc must run a -> b -> c at every scale, on whichever side b lies.
    for r in [1e-160, 1., 1e160] {
        for deg in [[40_f64, 100.], [100., 40.], [170., 300.], [300., 170.]] {
            let at = |d: f64| [r * d.to_radians().cos(), r * d.to_radians().sin(), 0.];
            let (b, c) = (at(deg[0]), at(deg[1]));
            let arc = CurveGeometry::through_three(at(0.), b, c, false).unwrap();
            near(arc.point(0.).unwrap(), at(0.), 1e-11 * r);
            near(arc.point(1.).unwrap(), c, 1e-11 * r);
            let miss = (0..=4096)
                .map(|i| cg::norm(cg::sub(arc.point(i as f64 / 4096.).unwrap(), b)) / r)
                .fold(f64::INFINITY, f64::min);
            assert!(miss < 2e-3, "r={r:e} {deg:?}: passes {miss:e} from b");
        }
    }
    let tiny3 =
        CurveGeometry::through_three([0.; 3], [1e-170, 0., 0.], [0., 1e-170, 0.], true).unwrap();
    assert!(tiny3.length_value(no).unwrap() > 0.);
    assert!(CurveGeometry::through_three([0.; 3], [1., 0., 0.], [2., 0., 0.], false).is_err());
    assert!(CurveGeometry::through_three([0.; 3], [0.; 3], [1., 0., 0.], false).is_err());
    let _ = CurveGeometry::through_three([nan, 0., 0.], [1., 0., 0.], [0., 1., 0.], false);
    let _ = CurveGeometry::through_three([0.; 3], [inf, 0., 0.], [0., 1., 0.], false);

    // Circles and helices at extreme scale and parameters.
    for r in [1e-310, 1e-170, 1e150, 1e300] {
        let _ = CurveGeometry::circle([0.; 3], [0., 0., 1.], r).map(|c| c.length_table(no));
    }
    let _ = CurveGeometry::circle([0.; 3], [1e-300, 0., 0.], 1.).map(|c| c.point(0.25));
    let _ = CurveGeometry::helix([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.], 100., -1.)
        .map(|c| c.preview(512, no));
    let _ = CurveGeometry::helix(
        [0.; 3],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        1e-300,
        0.,
    )
    .map(|c| c.length_value(no));
    let _ = CurveGeometry::helix([0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.], 2., 0.)
        .map(|c| c.point(nan));
    let _ = CurveGeometry::helix(
        [0.; 3],
        [1e-150, 0., 0.],
        [0., 1e-150, 0.],
        [0., 0., 1.],
        5.,
        100.,
    )
    .map(|c| c.length_table(no));

    // NURBS constructors and evaluation with hostile values.
    assert!(NurbsCurve::bezier(vec![]).is_err());
    let _ = NurbsCurve::polyline(vec![[0.; 3]; 4], true);
    let _ = NurbsCurve::polyline(vec![[0.; 3]], false);
    let _ = NurbsCurve::interpolate(&[[0.; 3], [0.; 3], [0.; 3], [1., 0., 0.]], 3, no);
    let _ = NurbsCurve::uniform(vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]], 2, true);
    let _ = NurbsCurve::new(
        1,
        vec![[0.; 3], [1., 0., 0.]],
        vec![1e300, 1e-300],
        vec![0., 0., 1., 1.],
    );
    let _ = NurbsCurve::new(
        1,
        vec![[0.; 3], [1., 0., 0.]],
        vec![1., 1.],
        vec![0., 0., 0., 0.],
    );
    let line = CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [1., 0., 0.]]).unwrap());
    assert!(line.point(nan).is_err());
    assert!(line.point(inf).is_err());
    assert!(line.preview(0, no).is_err());
    assert!(line.preview(usize::MAX, no).is_err());
    let _ = line.preview(4096, &|| true);
    assert!(line.subcurve(0.5, 0.5).is_err());
    assert!(line.subcurve(nan, 0.5).is_err());
    let _ = line.unit_domain();
    let _ = line.closest_parameter([nan, 0., 0.], no);
    let _ = line.closest_parameter([inf, 0., 0.], no);
    let _ = CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [1e-300, 0., 0.]]).unwrap())
        .length_table(no);
    let _ = CurveGeometry::nurbs(NurbsCurve::bezier(vec![[0.; 3], [1e300, 0., 0.]]).unwrap())
        .length_table(no);
    let _ = NurbsCurve::bezier(vec![[0.; 3], [1., 0., 0.]])
        .unwrap()
        .insert_knot(nan);
    let _ = line.affine(|_| [nan, 0., 0.]);

    // SubD primitives and edits.
    let _ = Cage::box_cage(1e300, 1., 1., no);
    let _ = Cage::box_cage(nan, 1., 1., no);
    let _ = Cage::cylinder_cage(1., 1., 4, 4, -0.9499, no);
    let _ = Cage::cylinder_cage(1., 1., 4, 4, 10., no);
    let _ = Cage::plane_cage(1., 1., 1, 1, no).and_then(|c| c.subdivide(no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.extrude_face(1, 0., no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.extrude_face(1, nan, no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.extrude_face(99, 1., no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.extrude_face(0, 1e300, no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.crease(&[], no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.crease(&[9999], no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.semi_sharp_crease(&[0], nan, no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.semi_sharp_crease(&[0], inf, no));
    let _ = Cage::quadball_cage(1e-8, 2, no).and_then(|c| c.to_brep(true, no));
    let _ = Cage::box_cage(1., 1., 1., no).and_then(|c| c.refine_faces(&[7], no));
}

#[allow(non_snake_case)]
fn PI_HALF() -> f64 {
    std::f64::consts::FRAC_PI_2
}

#[test]
fn curve_split_at_crossings_preserves_exact_rational_spans() {
    let source = val(CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [10., 0., 0.]],
            vec![1., 0.5],
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    ));
    let cutter = val(CurveGeometry::nurbs(
        NurbsCurve::polyline(
            vec![[2., -1., 0.], [2., 1., 0.], [7., 1., 0.], [7., -1., 0.]],
            false,
        )
        .unwrap(),
    ));
    let run = |a: &Value, b: &Value| {
        nodes::gh_curve_surface::run_item(
            NodeKind::CurveSplitAtCurve,
            &[a, b, &Value::Number(1e-6)],
            &|| false,
        )
    };
    let out = run(&source, &cutter).unwrap();
    assert_eq!(out.len(), 3);
    for (piece, endpoints) in out.iter().zip([[0., 2.], [2., 7.], [7., 10.]]) {
        let Value::Curve(c) = piece else {
            panic!("expected curve")
        };
        let g = c.geometry.as_ref().unwrap();
        near(g.point(0.).unwrap(), [endpoints[0], 0., 0.], 1e-8);
        near(g.point(1.).unwrap(), [endpoints[1], 0., 0.], 1e-8);
        assert_eq!(g.as_nurbs().unwrap().degree(), 1);
    }
    // Every cutter segment revisits the same intersection; count it once.
    let repeated = val(CurveGeometry::nurbs(
        NurbsCurve::polyline(
            (0..2050)
                .map(|i| [5., if i % 2 == 0 { -1. } else { 1. }, 0.])
                .collect(),
            false,
        )
        .unwrap(),
    ));
    let pieces = run(&source, &repeated).unwrap();
    assert_eq!(pieces.len(), 2);
    let Value::Curve(first) = &pieces[0] else {
        panic!("expected curve")
    };
    near(
        first.geometry.as_ref().unwrap().point(1.).unwrap(),
        [5., 0., 0.],
        1e-8,
    );
    let no_hit = line([5., -1., 0.01], [5., 1., 0.01]);
    assert_eq!(run(&source, &no_hit).unwrap(), vec![source.clone()]);
    assert!(run(&source, &line([1., 0., 0.], [9., 0., 0.])).is_err());
    assert_eq!(
        run(&source, &line([0., -1., 0.], [0., 1., 0.])).unwrap(),
        vec![source.clone()]
    );
    assert!(
        nodes::gh_curve_surface::run_item(
            NodeKind::CurveSplitAtCurve,
            &[&source, &cutter, &Value::Number(1e-6)],
            &|| true,
        )
        .is_err()
    );
}

#[test]
fn arbitrary_plane_projection_keeps_exact_curve_parameter_and_orientation() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            vec![1., 0.5_f64.sqrt(), 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap(),
    )
    .reversed();
    let source = val(g.clone());
    let o = Value::Point([0., 0., 0.]);
    let x = Value::Point([1., 0., 1.]);
    let y = Value::Point([0., 1., 0.]);
    let run = |c: &Value, y: &Value| {
        nodes::gh_curve_surface::run_item(NodeKind::CurveProjectToPlane, &[c, &o, &x, y], &|| false)
    };
    let out = run(&source, &y).unwrap();
    let Value::Curve(c) = &out[0] else {
        panic!("expected curve")
    };
    let projected = c.geometry.as_ref().unwrap();
    assert_eq!(projected.as_nurbs().unwrap().degree(), 2);
    for i in 0..=20 {
        let t = f64::from(i) / 20.;
        let p = g.point(t).unwrap();
        near(
            projected.point(t).unwrap(),
            [p[0] / 2., p[1], p[0] / 2.],
            1e-12,
        );
    }
    assert!(run(&source, &x).is_err());
    assert!(run(&line([0., 0., 0.], [1., 0., -1.]), &y).is_err());
}

#[test]
fn curve_extreme_rational_circle_and_reversed_direction() {
    let g = CurveGeometry::circle([10., -3., 2.], [0., 0., 1.], 4.).unwrap();
    let direction = Value::Point([1., 2., 0.]);
    let expected = [10. + 4. / 5_f64.sqrt(), -3. + 8. / 5_f64.sqrt(), 2.];
    for g in [g.clone(), g.reversed()] {
        let source = val(g);
        let max = nodes::gh_curve_surface::run_item(
            NodeKind::CurveExtremeInDirection,
            &[&source, &direction, &Value::Number(0.)],
            &|| false,
        )
        .unwrap();
        near(points(&max)[0], expected, 1e-9);
        let min = nodes::gh_curve_surface::run_item(
            NodeKind::CurveExtremeInDirection,
            &[&source, &direction, &Value::Number(1.)],
            &|| false,
        )
        .unwrap();
        near(
            points(&min)[0],
            [20. - expected[0], -6. - expected[1], 2.],
            1e-9,
        );
    }
}

#[test]
fn curve_side_sign_follows_curve_and_plane_orientation() {
    let a = line([0., 0., 0.], [10., 0., 10.]);
    let b = line([10., 0., 10.], [0., 0., 0.]);
    let origin = Value::Point([0., 0., 0.]);
    let x = Value::Point([1., 0., 1.]);
    let y = Value::Point([0., 1., 0.]);
    let run = |curve: &Value, p, x: &Value, y: &Value| {
        nodes::gh_curve_surface::run_item(
            NodeKind::CurveSideInPlane,
            &[curve, &Value::Point(p), &origin, x, y],
            &|| false,
        )
    };
    assert_eq!(number(&run(&a, [5., 2., 5.], &x, &y).unwrap()[0]), -1.);
    assert_eq!(number(&run(&b, [5., 2., 5.], &x, &y).unwrap()[0]), 1.);
    assert_eq!(number(&run(&a, [5., 2., 5.], &y, &x).unwrap()[0]), 1.);
    assert_eq!(number(&run(&a, [5., 0., 5.], &x, &y).unwrap()[0]), 0.);
    assert!(run(&a, [5., 2., 6.], &x, &y).is_err());
    assert!(run(&a, [-1., 0., -1.], &x, &y).is_err());
}

#[test]
fn parameter_fillet_has_exact_radius_and_keeps_other_line_segments() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::polyline(vec![[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]], false).unwrap(),
    );
    let run = |source: &Value, r| {
        nodes::gh_curve_surface::run_item(
            NodeKind::CurveFilletAtParameter,
            &[source, &Value::Number(0.5), &Value::Number(r)],
            &|| false,
        )
    };
    let out = run(&val(g.clone()), 2.).unwrap();
    let Value::Curve(c) = &out[0] else {
        panic!("expected curve")
    };
    let rounded = c.geometry.as_ref().unwrap();
    assert_eq!(rounded.as_nurbs().unwrap().degree(), 2);
    near(rounded.point(0.).unwrap(), [0., 0., 0.], 1e-10);
    near(rounded.point(1.).unwrap(), [10., 10., 0.], 1e-10);
    near(rounded.point(1. / 3.).unwrap(), [8., 0., 0.], 1e-9);
    near(rounded.point(2. / 3.).unwrap(), [10., 2., 0.], 1e-9);
    for i in 1..20 {
        let t = 1. / 3. + f64::from(i) / 60.;
        close(
            cg::norm(cg::sub(rounded.point(t).unwrap(), [8., 2., 0.])),
            2.,
            1e-9,
        );
        close(rounded.curvature(t).unwrap(), 0.5, 1e-8);
    }
    close(rounded.length_value(&|| false).unwrap(), 16. + PI, 1e-8);
    let rev = run(&val(g.reversed()), 2.).unwrap();
    let Value::Curve(c) = &rev[0] else {
        panic!("expected curve")
    };
    let reversed = c.geometry.as_ref().unwrap();
    for i in 0..=20 {
        let t = f64::from(i) / 20.;
        near(
            rounded.point(t).unwrap(),
            reversed.point(1. - t).unwrap(),
            1e-9,
        );
    }
    assert!(run(&val(g), 10.).is_err());
    assert!(run(&line([0., 0., 0.], [10., 0., 0.]), 2.).is_err());
}

#[test]
fn curve_splits_at_its_crossings_with_another_curve() {
    use nodes::gh_curve_surface::run_item;
    let line = |points: Vec<[f64; 3]>| {
        Value::Curve(Arc::new(Curve {
            points,
            closed: false,
            geometry: None,
        }))
    };
    let base = line(vec![[0., 0., 0.], [10., 0., 0.]]);
    let crossing = line(vec![[5., -5., 0.], [5., 5., 0.]]);
    let tol = Value::Number(0.001);
    let pieces = run_item(
        NodeKind::CurveSplitByCurve,
        &[&base, &crossing, &tol],
        &|| false,
    )
    .unwrap();
    assert_eq!(pieces.len(), 2);
    let ends = |v: &Value| match v {
        Value::Curve(c) => (c.points[0], *c.points.last().unwrap()),
        other => panic!("expected a curve, got {other:?}"),
    };
    let (a0, a1) = ends(&pieces[0]);
    let (b0, b1) = ends(&pieces[1]);
    close(a0[0], 0., 1e-9);
    close(a1[0], 5., 1e-9);
    close(b0[0], 5., 1e-9);
    close(b1[0], 10., 1e-9);

    // Clear of the other curve: nothing to split, so the curve comes back whole.
    let away = line(vec![[5., 2., 0.], [5., 5., 0.]]);
    let whole = run_item(NodeKind::CurveSplitByCurve, &[&base, &away, &tol], &|| {
        false
    })
    .unwrap();
    assert_eq!(whole, vec![base.clone()]);

    // Within the tolerance counts as a crossing.
    let near = line(vec![[5., 0.5, 0.], [5., 5., 0.]]);
    let near_tol = Value::Number(1.0);
    let split = run_item(
        NodeKind::CurveSplitByCurve,
        &[&base, &near, &near_tol],
        &|| false,
    )
    .unwrap();
    assert_eq!(split.len(), 2);
}

fn split_pieces(curves: &[Value]) -> Result<Vec<CurveGeometry>, String> {
    let out = nodes::gh_curve_surface::run_list(NodeKind::CurveSplitMutual, &[curves], &|| false)?;
    Ok(out
        .iter()
        .map(|v| {
            let Value::Curve(c) = v else {
                panic!("expected curve")
            };
            c.geometry.clone().unwrap()
        })
        .collect())
}

fn assert_on_unit_circle(g: &CurveGeometry) {
    for i in 0..=200 {
        let p = g.point(f64::from(i) / 200.).unwrap();
        assert!(
            (p[0].hypot(p[1]) - 1.).abs() <= 1e-10 && p[2].abs() <= 1e-10,
            "{p:?}"
        );
    }
}

#[test]
fn mutual_split_cuts_rational_circle_and_line_exactly() {
    let circle = val(CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 1.).unwrap());
    // Both cuts are away from the seam, so one circle piece wraps through it.
    for (a, b) in [
        ([-2., 0.5, 0.], [2., 0.5, 0.]),
        ([0.3, -2., 0.], [0.3, 2., 0.]),
    ] {
        let parts = split_pieces(&[circle.clone(), line(a, b)]).unwrap();
        assert_eq!(parts.len(), 5);
        let arcs = &parts[..2];
        let mut length = 0.;
        for arc in arcs {
            assert_on_unit_circle(arc);
            length += arc.length_value(&|| false).unwrap();
        }
        assert!(
            (length - 2. * std::f64::consts::PI).abs() < 1e-7,
            "{length}"
        );
        // The pieces meet each other exactly at the two intersections.
        near(
            arcs[0].point(1.).unwrap(),
            arcs[1].point(0.).unwrap(),
            1e-10,
        );
        near(
            arcs[1].point(1.).unwrap(),
            arcs[0].point(0.).unwrap(),
            1e-10,
        );
        // The line pieces stay on the line and meet the circle.
        for part in &parts[2..4] {
            let p = part.point(1.).unwrap();
            assert!((p[0].hypot(p[1]) - 1.).abs() < 1e-8, "{p:?}");
        }
        near(parts[2].point(0.).unwrap(), a, 1e-10);
        near(parts[4].point(1.).unwrap(), b, 1e-10);
    }
}

#[test]
fn mutual_split_reports_tangency_and_overlap() {
    let circle = val(CurveGeometry::circle([0., 0., 0.], [0., 0., 1.], 1.).unwrap());
    let tangent = line([-2., 1., 0.], [2., 1., 0.]);
    let parts = split_pieces(&[tangent, circle]).unwrap();
    assert_eq!(parts.len(), 3);
    near(parts[0].point(1.).unwrap(), [0., 1., 0.], 1e-5);
    assert_on_unit_circle(&parts[2]);

    let error = split_pieces(&[
        line([0., 0., 0.], [10., 0., 0.]),
        line([5., 0., 0.], [15., 0., 0.]),
    ])
    .unwrap_err();
    assert!(error.contains("重なる区間"), "{error}");

    let apart = [
        line([0., 0., 0.], [1., 0., 0.]),
        line([0., 1., 0.], [1., 1., 0.]),
    ];
    assert_eq!(split_pieces(&apart).unwrap().len(), 2);
}

#[test]
fn oblique_projection_moves_control_points_exactly() {
    let g = CurveGeometry::circle([0., 0., 5.], [1., 0., 1.], 2.).unwrap();
    let source = val(g.clone());
    let o = Value::Point([0., 0., 1.]);
    let x = Value::Point([1., 0., 1.]);
    let y = Value::Point([0., 1., 1.]);
    let run = |d: [f64; 3]| {
        nodes::gh_curve_surface::run_item(
            NodeKind::CurveProjectAlong,
            &[&source, &o, &x, &y, &Value::Point(d)],
            &|| false,
        )
    };
    let out = run([1., 2., 4.]).unwrap();
    let Value::Curve(c) = &out[0] else {
        panic!("expected curve")
    };
    let projected = c.geometry.as_ref().unwrap();
    for i in 0..=40 {
        let t = f64::from(i) / 40.;
        let p = g.point(t).unwrap();
        let s = (p[2] - 1.) / 4.;
        near(
            projected.point(t).unwrap(),
            [p[0] - s, p[1] - 2. * s, 1.],
            1e-12,
        );
    }
    assert!(run([1., 1., 0.]).is_err());
    assert!(run([0., 0., 0.]).is_err());
    assert!(run([f64::NAN, 0., 1.]).is_err());
}
