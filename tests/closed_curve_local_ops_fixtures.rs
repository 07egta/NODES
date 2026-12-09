//! Independent closed-curve editing fixtures; no production changes.
//!
//! Current contracts: normalized Subcurve/Shatter use the native traversal
//! parameter, while CurveSeam and TrimEnds use arc length. The original seam
//! remains a Shatter partition boundary. A directed wrapped interval is not
//! representable by Subcurve's existing two endpoints alone.
//!
//! Future explicit forward-wrap case on the radius-2 XY circle: 0.75 -> 0.25
//! must go (0,-2) -> (2,0) -> (0,2), with length 2*pi and +X tangent
//! at its start. The current reverse interval goes through (-2,0) instead.
//! Two cyclic cuts at 0.25 and 0.75 would return two half circles; the
//! current seam-anchored Shatter intentionally returns three pieces.
//! Do not silently reinterpret decreasing intervals or change existing ports.
//!
//! The two ignored tests specify stricter exact smooth-curve goals, not
//! current promised behavior. Run separately when the editing owner is ready:
//! cargo test --locked --test closed_curve_local_ops_fixtures -- --ignored

use nodes::curve_geometry::CurveGeometry;
use nodes::curve_nodes;
use nodes::gh_curve_surface;
use nodes::model::{Curve, NodeKind as K, Value};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

type P = [f64; 3];

const R: f64 = 2.;
const TOL: f64 = 1e-9;
const LENGTH_TOL: f64 = 1e-8;

fn near(a: P, b: P) {
    for (actual, expected) in a.into_iter().zip(b) {
        assert!((actual - expected).abs() <= TOL, "{a:?} != {b:?}");
    }
}

fn length(g: &CurveGeometry, expected: f64) {
    let actual = g.length_table(&|| false).unwrap().total();
    assert!(
        (actual - expected).abs() <= LENGTH_TOL,
        "{actual} != {expected}"
    );
}

fn circle() -> Value {
    let g = CurveGeometry::arc([0., 0., 0.], [R, 0., 0.], [0., R, 0.], 0., TAU).unwrap();
    Value::Curve(Arc::new(Curve {
        closed: true,
        points: g.preview(32, &|| false).unwrap(),
        geometry: Some(g),
    }))
}

fn rect() -> Value {
    Value::Curve(Arc::new(Curve {
        points: vec![[0., 0., 0.], [4., 0., 0.], [4., 2., 0.], [0., 2., 0.]],
        closed: true,
        geometry: None,
    }))
}

fn curve(v: &Value) -> &Arc<Curve> {
    match v {
        Value::Curve(c) => c,
        _ => panic!("curve expected"),
    }
}

fn geom(v: &Value) -> CurveGeometry {
    curve_nodes::geometry(curve(v)).unwrap()
}

fn one(mut values: Vec<Value>) -> Value {
    assert_eq!(values.len(), 1);
    values.pop().unwrap()
}

fn reverse(v: &Value) -> Value {
    one(curve_nodes::run_item(K::CurveReverse, &[v], &|| false).unwrap())
}

fn seam(v: &Value, t: f64) -> Value {
    one(gh_curve_surface::run_item(K::CurveSeam, &[v, &Value::Number(t)], &|| false).unwrap())
}

fn trim_ends(v: &Value, start: f64, end: f64) -> Value {
    one(gh_curve_surface::run_item(
        K::CurveTrimEnds,
        &[v, &Value::Number(start), &Value::Number(end)],
        &|| false,
    )
    .unwrap())
}

fn path(v: &Value, expected: &[P], closed: bool) {
    let c = curve(v);
    assert_eq!(c.closed, closed);
    assert_eq!(c.points.len(), expected.len());
    for (&p, &q) in c.points.iter().zip(expected) {
        near(p, q);
    }
}

#[test]
fn closed_rectangle_plane_split_rejoins_across_original_seam_in_both_directions() {
    let input = rect();
    for (v, reversed) in [(input.clone(), false), (reverse(&input), true)] {
        let pieces = gh_curve_surface::run_item(
            K::CurveSplitByPlane,
            &[&v, &Value::Number(0.), &Value::Number(1.)],
            &|| false,
        )
        .unwrap();
        assert_eq!(pieces.len(), 2);
        let mut long = vec![[1., 0., 0.], [4., 0., 0.], [4., 2., 0.], [1., 2., 0.]];
        let mut short = vec![[1., 2., 0.], [0., 2., 0.], [0., 0., 0.], [1., 0., 0.]];
        if reversed {
            long.reverse();
            short.reverse();
        }
        path(&pieces[0], &long, false);
        path(&pieces[1], &short, false);
        let a = geom(&pieces[0]);
        let b = geom(&pieces[1]);
        length(&a, 8.);
        length(&b, 4.);
        near(a.point(1.).unwrap(), b.point(0.).unwrap());
        near(b.point(1.).unwrap(), a.point(0.).unwrap());
    }
}

#[test]
fn rectangle_seam_moves_by_arc_length_and_keeps_oriented_boundary() {
    let input = rect();
    let moved = seam(&input, 0.25);
    path(
        &moved,
        &[
            [3., 0., 0.],
            [4., 0., 0.],
            [4., 2., 0.],
            [0., 2., 0.],
            [0., 0., 0.],
        ],
        true,
    );
    let rev = seam(&reverse(&input), 0.25);
    path(
        &rev,
        &[
            [1., 2., 0.],
            [4., 2., 0.],
            [4., 0., 0.],
            [0., 0., 0.],
            [0., 2., 0.],
        ],
        true,
    );
    for v in [&moved, &rev] {
        let g = geom(v);
        length(&g, 12.);
        assert!(g.closed().unwrap());
        near(g.point(0.).unwrap(), g.point(1.).unwrap());
        near(g.tangent(0.).unwrap(), [1., 0., 0.]);
        near(g.tangent(1.).unwrap(), [1., 0., 0.]);
    }
    // A second move to a vertex keeps all corners and no duplicate seam.
    path(
        &seam(&input, 0.5),
        &[[4., 2., 0.], [0., 2., 0.], [0., 0., 0.], [4., 0., 0.]],
        true,
    );
}

#[test]
fn rectangle_trim_ends_preserves_orientation_and_length() {
    let input = rect();
    let a = trim_ends(&input, 1., 2.);
    let b = trim_ends(&reverse(&input), 1., 2.);
    for v in [&a, &b] {
        assert!(!curve(v).closed);
        length(&geom(v), 9.);
    }
    path(
        &a,
        &[[1., 0., 0.], [4., 0., 0.], [4., 2., 0.], [0., 2., 0.]],
        false,
    );
    path(
        &b,
        &[
            [0., 1., 0.],
            [0., 2., 0.],
            [4., 2., 0.],
            [4., 0., 0.],
            [2., 0., 0.],
        ],
        false,
    );
    assert!(
        gh_curve_surface::run_item(
            K::CurveTrimEnds,
            &[&input, &Value::Number(6.), &Value::Number(6.)],
            &|| false,
        )
        .is_err()
    );
}

#[test]
fn exact_circle_seam_aliases_do_not_replace_the_curve() {
    let input = circle();
    for v in [input.clone(), reverse(&input)] {
        for t in [0., 1.] {
            let moved = seam(&v, t);
            assert!(Arc::ptr_eq(curve(&v), curve(&moved)));
            assert!(curve(&moved).closed);
            length(&geom(&moved), 4. * PI);
        }
    }
}

#[test]
fn closed_circle_shatter_is_seam_anchored_and_keeps_tangent_continuity() {
    let input = circle();
    let cuts = [
        Value::Number(0.75),
        Value::Number(0.25),
        Value::Number(0.25),
        Value::Number(0.),
        Value::Number(1.),
    ];
    let segments = [Value::Number(32.)];
    for (v, sign) in [(input.clone(), 1.), (reverse(&input), -1.)] {
        let pieces = curve_nodes::run_list(
            K::CurveShatter,
            &[std::slice::from_ref(&v), &cuts, &segments],
            &|| false,
        )
        .unwrap();
        assert_eq!(pieces.len(), 3);
        let endpoints = [
            [R, 0., 0.],
            [0., sign * R, 0.],
            [0., -sign * R, 0.],
            [R, 0., 0.],
        ];
        let tangents = [[0., sign, 0.], [-1., 0., 0.], [1., 0., 0.], [0., sign, 0.]];
        for (i, p) in pieces.iter().enumerate() {
            let g = geom(p);
            assert!(!curve(p).closed);
            near(g.point(0.).unwrap(), endpoints[i]);
            near(g.point(1.).unwrap(), endpoints[i + 1]);
            near(g.tangent(0.).unwrap(), tangents[i]);
            near(g.tangent(1.).unwrap(), tangents[i + 1]);
            length(&g, [PI, 2. * PI, PI][i]);
        }
        near(geom(&pieces[1]).point(0.5).unwrap(), [-R, 0., 0.]);
    }
}

#[test]
fn decreasing_subcurve_interval_is_reverse_not_forward_wrap() {
    let input = circle();
    for (v, sign) in [(input.clone(), 1.), (reverse(&input), -1.)] {
        let sub = one(curve_nodes::run_item(
            K::CurveSubcurve,
            &[
                &v,
                &Value::Number(0.75),
                &Value::Number(0.25),
                &Value::Number(32.),
            ],
            &|| false,
        )
        .unwrap());
        let g = geom(&sub);
        assert!(!curve(&sub).closed);
        near(g.point(0.).unwrap(), [0., -sign * R, 0.]);
        near(g.point(0.5).unwrap(), [-R, 0., 0.]);
        near(g.point(1.).unwrap(), [0., sign * R, 0.]);
        near(g.tangent(0.).unwrap(), [-1., 0., 0.]);
        near(g.tangent(1.).unwrap(), [1., 0., 0.]);
        length(&g, 2. * PI);
    }
}

#[test]
#[ignore = "future exact seam editing: current node explicitly permits polyline approximation"]
fn exact_circle_seam_preserves_locus_length_and_tangent() {
    let input = circle();
    for (v, sign) in [(input.clone(), 1.), (reverse(&input), -1.)] {
        let moved = seam(&v, 0.25);
        let g = geom(&moved);
        assert!(curve(&moved).closed && g.closed().unwrap());
        near(g.point(0.).unwrap(), [0., sign * R, 0.]);
        near(g.point(1.).unwrap(), [0., sign * R, 0.]);
        near(g.tangent(0.).unwrap(), [-1., 0., 0.]);
        near(g.tangent(1.).unwrap(), [-1., 0., 0.]);
        length(&g, 4. * PI);
        for i in 0..=32 {
            let [x, y, z] = g.point(f64::from(i) / 32.).unwrap();
            assert!((x.hypot(y) - R).abs() <= TOL);
            assert!(z.abs() <= TOL);
        }
    }
}

#[test]
#[ignore = "future exact closed TrimEnds: PRs 988/993 own editing changes"]
fn exact_closed_circle_trim_ends_retains_the_half_circle() {
    let input = circle();
    for (v, sign) in [(input.clone(), 1.), (reverse(&input), -1.)] {
        let trimmed = trim_ends(&v, PI, PI);
        let g = geom(&trimmed);
        assert!(!curve(&trimmed).closed && !g.closed().unwrap());
        near(g.point(0.).unwrap(), [0., sign * R, 0.]);
        near(g.point(1.).unwrap(), [0., -sign * R, 0.]);
        near(g.tangent(0.).unwrap(), [-1., 0., 0.]);
        near(g.tangent(1.).unwrap(), [1., 0., 0.]);
        length(&g, 2. * PI);
        for i in 0..=32 {
            let [x, y, z] = g.point(f64::from(i) / 32.).unwrap();
            assert!((x.hypot(y) - R).abs() <= TOL);
            assert!(z.abs() <= TOL && x <= TOL);
        }
    }
}
