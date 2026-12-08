//! Analytic, component-level regression cases for the Intersect adapters.
//! These are independent numeric oracles, not recorded Rhino/GH executions.
use nodes::curve_geometry::CurveGeometry;
use nodes::gh_curve_surface;
use nodes::gh_params_mesh;
use nodes::kernel_bridge as kb;
use nodes::model::{Curve, DataType, Mesh, NodeKind as K, Value};
use nodes::nurbs_nodes;
use std::f64::consts::TAU;
use std::sync::Arc;

fn go() -> bool {
    false
}

fn curve(points: &[[f64; 3]]) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: None,
    }))
}

fn exact_curve(geometry: CurveGeometry) -> Value {
    Value::Curve(Arc::new(Curve {
        points: Vec::new(),
        closed: true,
        geometry: Some(geometry),
    }))
}

fn repeated_visit_curves() -> (Value, Value) {
    let a = curve(&[[-1., 0., 0.], [1., 0., 0.]]);
    let b = curve(&[
        [0., -1., 0.],
        [0., 1., 0.],
        [1., 1., 0.],
        [1., -1., 0.],
        [0., -1., 0.],
        [0., 1., 0.],
    ]);
    (a, b)
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

fn points(values: &[Value]) -> Vec<[f64; 3]> {
    values
        .iter()
        .map(|v| match v {
            Value::Point(p) => *p,
            _ => panic!("expected point: {v:?}"),
        })
        .collect()
}

fn numbers(values: &[Value]) -> Vec<f64> {
    values.iter().map(|v| v.number().unwrap()).collect()
}

#[test]
fn ccx_parameters_keep_point_order_and_orientation() {
    let a = curve(&[[-2., 0., 0.], [2., 0., 0.]]);
    let b = curve(&[[0., -1., 0.], [0., 3., 0.]]);
    let args = [&a, &b];
    let p = nurbs_nodes::run(K::ExactCurveCurve, &args, &go).unwrap();
    assert_eq!(points(&p).len(), 1);
    for x in points(&p)[0] {
        near(x, 0.);
    }
    for (kind, expected) in [
        (K::ExactCurveCurveParamA, 0.5),
        (K::ExactCurveCurveParamB, 0.25),
        (K::ExactCurveCurveEventKind, 0.),
    ] {
        let out = nurbs_nodes::run(kind, &args, &go).unwrap();
        assert_eq!(out.len(), p.len());
        near(numbers(&out)[0], expected);
    }
    let reversed = curve(&[[0., 3., 0.], [0., -1., 0.]]);
    let out = nurbs_nodes::run(K::ExactCurveCurveParamB, &[&a, &reversed], &go).unwrap();
    near(numbers(&out)[0], 0.75);
}

#[test]
fn ccx_multiple_candidates_and_empty_are_not_scalarized() {
    let a = curve(&[[-2., -1., 0.], [0., 1., 0.], [2., -1., 0.]]);
    let b = curve(&[[-3., 0., 0.], [3., 0., 0.]]);
    let args = [&a, &b];
    let hits = points(&nurbs_nodes::run(K::ExactCurveCurve, &args, &go).unwrap());
    let ta = numbers(&nurbs_nodes::run(K::ExactCurveCurveParamA, &args, &go).unwrap());
    let tb = numbers(&nurbs_nodes::run(K::ExactCurveCurveParamB, &args, &go).unwrap());
    assert_eq!(hits.len(), 2);
    assert_eq!(ta.len(), hits.len());
    assert_eq!(tb.len(), hits.len());
    near(ta[0], 0.25);
    near(ta[1], 0.75);
    near(tb[0], 1. / 3.);
    near(tb[1], 2. / 3.);
    let Value::Curve(a_curve) = &a else {
        unreachable!()
    };
    let Value::Curve(b_curve) = &b else {
        unreachable!()
    };
    let ga = nodes::curve_nodes::geometry(a_curve).unwrap();
    let gb = nodes::curve_nodes::geometry(b_curve).unwrap();
    for ((p, ta), tb) in hits.iter().zip(ta).zip(tb) {
        for ((x, y), z) in p.iter().zip(ga.point(ta).unwrap()).zip(gb.point(tb).unwrap()) {
            near(*x, y);
            near(*x, z);
        }
    }
    let miss = curve(&[[-3., 5., 0.], [3., 5., 0.]]);
    for k in [
        K::ExactCurveCurve,
        K::ExactCurveCurveParamA,
        K::ExactCurveCurveParamB,
        K::ExactCurveCurveEventKind,
    ] {
        assert!(nurbs_nodes::run(k, &[&a, &miss], &go).unwrap().is_empty());
        assert!(nurbs_nodes::run(k, &[&a, &Value::Number(0.)], &go).is_err());
        assert!(nurbs_nodes::run(k, &args, &|| true).is_err());
    }
}

#[test]
fn ccx_rejects_known_overlap_but_accepts_isolated_parallel_endpoint() {
    let a = curve(&[[0., 0., 0.], [2., 0., 0.]]);
    let b = curve(&[[1., 0., 0.], [3., 0., 0.]]);
    let touch = curve(&[[2., 0., 0.], [4., 0., 0.]]);
    for k in [
        K::ExactCurveCurve,
        K::ExactCurveCurveParamA,
        K::ExactCurveCurveParamB,
        K::ExactCurveCurveEventKind,
    ] {
        assert!(
            nurbs_nodes::run(k, &[&a, &b], &go)
                .unwrap_err()
                .contains("重複")
        );
        assert!(
            nurbs_nodes::run(k, &[&a, &a], &go)
                .unwrap_err()
                .contains("重複")
        );
    }
    let hits = nurbs_nodes::run(K::ExactCurveCurve, &[&a, &touch], &go).unwrap();
    assert_eq!(points(&hits).len(), 1);
    near(points(&hits)[0][0], 2.);
    let types = nurbs_nodes::run(K::ExactCurveCurveEventKind, &[&a, &touch], &go).unwrap();
    assert_eq!(types, vec![Value::Number(1.)]);

    // A positive overlap inside a multi-span polyline is also not a point event.
    let polyline = curve(&[[0., 0., 0.], [2., 0., 0.], [2., 2., 0.]]);
    let segment = curve(&[[1., 0., 0.], [3., 0., 0.]]);
    for k in [
        K::ExactCurveCurve,
        K::ExactCurveCurveParamA,
        K::ExactCurveCurveParamB,
        K::ExactCurveCurveEventKind,
    ] {
        assert!(
            nurbs_nodes::run(k, &[&polyline, &segment], &go)
                .unwrap_err()
                .contains("重複")
        );
    }
}

#[test]
fn ccx_repeated_visit_parameters_fail_closed() {
    let (a, b) = repeated_visit_curves();
    let args = [&a, &b];
    let hits = points(&nurbs_nodes::run(K::ExactCurveCurve, &args, &go).unwrap());
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().any(|p| p[0].abs() < 1e-6 && p[1].abs() < 1e-6));
    assert!(hits.iter().any(|p| (p[0] - 1.).abs() < 1e-6 && p[1].abs() < 1e-6));
    for k in [
        K::ExactCurveCurveParamA,
        K::ExactCurveCurveParamB,
        K::ExactCurveCurveEventKind,
    ] {
        let error = nurbs_nodes::run(k, &args, &go).unwrap_err();
        assert!(error.contains("複数"), "{error}");
    }
}

#[test]
#[ignore = "known kernel gap: point-only CCX deduplicates distinct parameter events at one position"]
fn pending_ccx_preserves_repeated_spatial_visits_as_distinct_events() {
    let (a, b) = repeated_visit_curves();
    let hits = points(&nurbs_nodes::run(K::ExactCurveCurve, &[&a, &b], &go).unwrap());
    assert_eq!(hits.len(), 3);
    assert_eq!(
        hits.iter()
            .filter(|p| p[0].abs() < 1e-6 && p[1].abs() < 1e-6)
            .count(),
        2
    );
}

#[test]
fn ccx_closed_curve_seam_is_canonical_and_tangent_is_only_a_candidate() {
    let circle = exact_curve(
        CurveGeometry::arc([0., 0., 0.], [1., 0., 0.], [0., 1., 0.], 0., TAU).unwrap(),
    );
    let secant = curve(&[[-2., 0., 0.], [2., 0., 0.]]);
    let args = [&secant, &circle];
    let hits = points(&nurbs_nodes::run(K::ExactCurveCurve, &args, &go).unwrap());
    let parameters = numbers(&nurbs_nodes::run(K::ExactCurveCurveParamB, &args, &go).unwrap());
    assert_eq!(hits.len(), 2);
    assert_eq!(parameters.len(), hits.len());
    for (p, t) in hits.iter().zip(parameters) {
        if p[0] > 0. {
            near(t, 0.);
        } else {
            near(t, 0.5);
        }
    }

    let tangent = curve(&[[-2., 1., 0.], [2., 1., 0.]]);
    let tangent_args = [&tangent, &circle];
    let tangent_hits =
        points(&nurbs_nodes::run(K::ExactCurveCurve, &tangent_args, &go).unwrap());
    assert_eq!(tangent_hits.len(), 1);
    near(tangent_hits[0][0], 0.);
    near(tangent_hits[0][1], 1.);
    assert_eq!(
        numbers(&nurbs_nodes::run(
            K::ExactCurveCurveEventKind,
            &tangent_args,
            &go
        ).unwrap()),
        vec![1.]
    );
}

#[test]
fn axis_plane_touch_endpoint_overlap_and_miss() {
    let axis = Value::Number(2.);
    let position = Value::Number(0.);
    let run = |c: &Value| {
        gh_curve_surface::run_item(K::CurvePlaneIntersect, &[c, &axis, &position], &go)
    };
    for sign in [-1., 1.] {
        let c = curve(&[[-1., 0., sign], [0., 0., 0.], [1., 0., sign]]);
        assert_eq!(points(&run(&c).unwrap()), vec![[0., 0., 0.]]);
        let endpoint = curve(&[[0., 0., 0.], [1., 0., sign]]);
        assert_eq!(points(&run(&endpoint).unwrap()), vec![[0., 0., 0.]]);
    }
    let overlap = curve(&[[0., 0., 0.], [1., 0., 0.]]);
    assert!(run(&overlap).unwrap_err().contains("重複"));
    let miss = curve(&[[0., 0., 1.], [1., 0., 1.]]);
    assert!(run(&miss).unwrap().is_empty());
    let multiple = curve(&[[0., 0., -1.], [2., 0., 1.], [4., 0., -1.]]);
    assert_eq!(
        points(&run(&multiple).unwrap()),
        vec![[1., 0., 0.], [3., 0., 0.]]
    );
}

#[test]
fn arbitrary_plane_frame_parameters_and_uv() {
    // X=3, with local U pointing along +Y and V along +Z.
    let c = curve(&[[1., 6., 9.], [5., 6., 9.]]);
    let origin = Value::Point([3., 2., 4.]);
    let x = Value::Point([0., 2., 0.]);
    let y = Value::Point([0., 1., 3.]);
    let args = [&c, &origin, &x, &y];
    let p = points(
        &gh_curve_surface::run_item(K::CurvePlaneFramePoints, &args, &go).unwrap(),
    );
    assert_eq!(p.len(), 1);
    for (a, b) in p[0].into_iter().zip([3., 6., 9.]) {
        near(a, b);
    }
    let uv = points(&gh_curve_surface::run_item(K::CurvePlaneFrameUv, &args, &go).unwrap());
    assert_eq!(uv.len(), 1);
    for (a, b) in uv[0].into_iter().zip([4., 5., 0.]) {
        near(a, b);
    }
    let t = numbers(&gh_curve_surface::run_item(K::CurvePlaneFrameParams, &args, &go).unwrap());
    assert_eq!(t.len(), 1);
    near(t[0], 0.5);
    for kind in [
        K::CurvePlaneFramePoints,
        K::CurvePlaneFrameParams,
        K::CurvePlaneFrameUv,
    ] {
        assert!(gh_curve_surface::run_item(kind, &[&c, &origin, &x, &x], &go).is_err());
        assert!(
            gh_curve_surface::run_item(
                kind,
                &[&c, &origin, &Value::Point([f64::NAN, 0., 0.]), &y],
                &go
            )
            .is_err()
        );
        let overlap = curve(&[[3., 0., 0.], [3., 1., 0.]]);
        assert!(
            gh_curve_surface::run_item(kind, &[&overlap, &origin, &x, &y], &go)
                .unwrap_err()
                .contains("重複")
        );
    }
}

fn two_triangles() -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0., 0., 2.],
            [2., 0., 2.],
            [0., 2., 2.],
        ],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
    }))
}

#[test]
fn mesh_ray_first_and_hit_preserve_all_hit_node() {
    let mesh = two_triangles();
    let origin = Value::Point([0.25, 0.25, -1.]);
    for scale in [1e-9, 1., 1e9] {
        let d = Value::Point([0., 0., scale]);
        let args = [&mesh, &origin, &d];
        let all = points(&gh_params_mesh::run_item(K::MeshRayHits, &args, &go).unwrap());
        let first = points(&gh_params_mesh::run_item(K::MeshRayFirst, &args, &go).unwrap());
        assert_eq!(all.len(), 2);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0], all[0]);
        near(first[0][2], 0.);
        near(all[1][2], 2.);
        assert_eq!(
            gh_params_mesh::run_item(K::MeshRayHit, &args, &go).unwrap(),
            vec![Value::Number(1.)]
        );
    }
    let back = Value::Point([0., 0., -1.]);
    assert!(
        gh_params_mesh::run_item(K::MeshRayFirst, &[&mesh, &origin, &back], &go)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        gh_params_mesh::run_item(K::MeshRayHit, &[&mesh, &origin, &back], &go).unwrap(),
        vec![Value::Number(0.)]
    );
    let surface_origin = Value::Point([0.25, 0.25, 0.]);
    assert_eq!(
        gh_params_mesh::run_item(
            K::MeshRayFirst,
            &[&mesh, &surface_origin, &back],
            &go
        )
        .unwrap(),
        vec![surface_origin]
    );
    let bad = Value::Mesh(Arc::new(Mesh {
        vertices: vec![[f64::NAN, 0., 0.], [2., 0., 0.], [0., 2., 0.]],
        triangles: vec![[0, 1, 2]],
    }));
    for kind in [K::MeshRayHits, K::MeshRayFirst, K::MeshRayHit] {
        assert!(
            gh_params_mesh::run_item(kind, &[&mesh, &origin, &Value::Point([0.; 3])], &go)
                .is_err()
        );
        assert!(gh_params_mesh::run_item(kind, &[&bad, &origin, &back], &go).is_err());
        assert!(gh_params_mesh::run_item(kind, &[&mesh, &origin, &back], &|| true).is_err());
    }
}

#[test]
fn brep_plane_preview_section_and_unsupported_contacts() {
    let body = Value::Brep(Arc::new(kb::box_solid(2., 2., 2., &go).unwrap()));
    let normal = Value::Point([0., 0., 3.]);
    let run = |z: f64| {
        gh_params_mesh::run_item(
            K::BrepPlaneSectionApprox,
            &[&body, &Value::Point([0., 0., z]), &normal],
            &go,
        )
    };
    let z = 0.3712345;
    let section = run(z).unwrap();
    assert!(!section.is_empty());
    for c in section {
        let Value::Curve(c) = c else {
            panic!("expected section curve")
        };
        for p in &c.points {
            near(p[2], z);
        }
    }
    assert!(run(3.).unwrap().is_empty());
    assert!(run(0.).unwrap_err().contains("未対応"));
    assert!(
        nurbs_nodes::run(K::ExactBrepBrep, &[&body, &body], &go)
            .unwrap_err()
            .contains("重複")
    );
}

#[test]
fn companion_nodes_are_registered_with_stable_input_contracts() {
    let cases = [
        (K::ExactCurveCurveParamA, DataType::Number, &["a", "b"][..]),
        (K::ExactCurveCurveParamB, DataType::Number, &["a", "b"][..]),
        (
            K::ExactCurveCurveEventKind,
            DataType::Number,
            &["a", "b"][..],
        ),
        (
            K::CurvePlaneFramePoints,
            DataType::Point,
            &["curve", "origin", "x_axis", "y_axis"][..],
        ),
        (
            K::CurvePlaneFrameParams,
            DataType::Number,
            &["curve", "origin", "x_axis", "y_axis"][..],
        ),
        (
            K::CurvePlaneFrameUv,
            DataType::Point,
            &["curve", "origin", "x_axis", "y_axis"][..],
        ),
        (
            K::MeshRayFirst,
            DataType::Point,
            &["mesh", "origin", "direction"][..],
        ),
        (
            K::MeshRayHit,
            DataType::Number,
            &["mesh", "origin", "direction"][..],
        ),
        (
            K::BrepPlaneSectionApprox,
            DataType::Curve,
            &["brep", "origin", "normal"][..],
        ),
    ];
    for (kind, output, keys) in cases {
        assert_eq!(K::all().iter().filter(|&&k| k == kind).count(), 1);
        assert_eq!(kind.spec().output, output);
        assert_eq!(
            kind.spec().inputs.iter().map(|i| i.key).collect::<Vec<_>>(),
            keys
        );
    }
}
