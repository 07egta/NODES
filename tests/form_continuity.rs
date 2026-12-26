use nodes::{
    curve_geometry::{CurveGeometry, KnotSide, NurbsCurve},
    kernel_bridge as kb, kernel_ops as ko,
    model::{Curve, NodeKind as K, Value},
    nurbs_nodes,
    surface_kernel::{ExactSurface, NurbsSurface, PlaneSurface, Surface},
};
use std::cell::Cell;

fn go() -> bool {
    false
}
fn curve(g: CurveGeometry) -> Curve {
    kb::curve_value(g, &go).unwrap()
}
fn close(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} != {b} within {tol}");
}
fn same(a: [f64; 3], b: [f64; 3], tol: f64) {
    for (x, y) in a.into_iter().zip(b) {
        close(x, y, tol);
    }
}
fn supports() -> (Curve, Curve) {
    let a = CurveGeometry::arc([0., 20., 0.], [20., 0., 0.], [0., 20., 0.], -2.3, 0.7).unwrap();
    let b = CurveGeometry::arc([17., 18., 2.], [18., 0., 0.], [0., 18., 0.], -0.6, -0.9)
        .unwrap()
        .reversed();
    (curve(a), curve(b))
}

#[test]
fn asymmetric_contacts_hold_after_independent_midpoint_edits() {
    let (a, b) = supports();
    let delta = [-0.5, 2., 3.];
    for left in 0..=3 {
        for right in 0..=3 {
            let make = |d| ko::form_blend(&a, &b, [left, right], [0.73, 1.31], d, &go).unwrap();
            let old = make([0.; 3]);
            let new = make(delta);
            for c in [&old, &new] {
                assert!(ko::continuity(&a, c).unwrap()[0] >= left as f64);
                assert!(ko::continuity(c, &b).unwrap()[0] >= right as f64);
            }
            let midpoint = |c: &Curve| c.geometry.as_ref().unwrap().point(0.5).unwrap();
            let before = midpoint(&old);
            same(
                midpoint(&new),
                std::array::from_fn(|i| before[i] + delta[i]),
                2e-12,
            );
        }
    }
}

#[test]
fn cubic_contact_is_not_just_another_curvature_test() {
    let make = |p| curve(CurveGeometry::nurbs(NurbsCurve::bezier(p).unwrap()));
    let a = make(vec![[-2., 0., 0.], [0.; 3]]);
    // (x,y)=(t,t^3), where the curvature vanishes but dK/ds = (0,6).
    let b = make(vec![
        [0.; 3],
        [1. / 3., 0., 0.],
        [2. / 3., 0., 0.],
        [1., 1., 0.],
    ]);
    for k in 0..3 {
        close(ko::form_deviation(&a, &b, k).unwrap(), 0., 1e-12);
    }
    close(ko::form_deviation(&a, &b, 3).unwrap(), 6., 1e-12);
    assert_eq!(ko::continuity(&a, &b).unwrap()[0], 2.);
    let stationary = make(vec![[0.; 3], [0.; 3], [1., 0., 0.]]);
    close(ko::form_deviation(&a, &stationary, 0).unwrap(), 0., 0.);
    assert!(ko::form_deviation(&a, &stationary, 1).is_err());
}

#[test]
fn nonuniform_rational_end_matches_an_arc_without_changing_its_weights() {
    let knots = vec![8., 8., 8., 8., 8.2, 8.4, 9.7, 10., 10., 10., 10.];
    let weights = vec![1., 2., 0.75, 1., 1.5, 0.75, 1.25];
    let pts = (0..7)
        .map(|i| [i as f64 * 3., 0., (i % 2) as f64])
        .collect();
    let n = NurbsCurve::new(3, pts, weights, knots).unwrap();
    let a = curve(CurveGeometry::nurbs(n.clone()));
    let (_, b) = supports();
    for g in 0..=3 {
        let m = ko::match_curve(&a, &b, g, &go).unwrap();
        let e = m.geometry.as_ref().unwrap().as_nurbs().unwrap();
        assert_eq!(e.weights(), n.weights());
        assert_eq!(e.knots(), n.knots());
        assert_eq!(e.control_points()[..6 - g], n.control_points()[..6 - g]);
        for k in 0..=g {
            close(ko::form_deviation(&m, &b, k).unwrap(), 0., 1e-9);
        }
    }
}

fn panel() -> Surface {
    let p = vec![
        [0., 0., 1.],
        [0., 25., -1.],
        [0., 50., 3.],
        [30., 0., -3.],
        [30., 25., 9.],
        [30., 50., 0.],
        [60., 0., 0.],
        [60., 25., 5.],
        [60., 50., -2.],
    ];
    Surface::nurbs(
        NurbsSurface::new(
            3,
            3,
            2,
            2,
            vec![3., 3., 3., 7., 7., 7.],
            vec![-6., -6., -6., 2., 2., 2.],
            p,
            vec![1., 1.3, 0.8, 1., 1.2, 1.1, 0.9, 0.7, 1.2],
        )
        .unwrap(),
    )
}

fn flat_quadratic_patch(
    domain_u: [f64; 2],
    domain_v: [f64; 2],
    x0: f64,
    reverse_v: bool,
) -> Surface {
    let mut points = Vec::new();
    let mut weights = Vec::new();
    for i in 0..3 {
        for j in 0..3 {
            let u = i as f64 / 2.;
            let v = if reverse_v {
                1. - j as f64 / 2.
            } else {
                j as f64 / 2.
            };
            points.push([x0 + 40. * u, 40. * v, 0.]);
            weights.push(1.);
        }
    }
    Surface::nurbs(
        NurbsSurface::new(
            3,
            3,
            2,
            2,
            vec![
                domain_u[0],
                domain_u[0],
                domain_u[0],
                domain_u[1],
                domain_u[1],
                domain_u[1],
            ],
            vec![
                domain_v[0],
                domain_v[0],
                domain_v[0],
                domain_v[1],
                domain_v[1],
                domain_v[1],
            ],
            points,
            weights,
        )
        .unwrap(),
    )
}

fn section(s: &Surface, constant_u: bool, t: f64, end: bool) -> Vec<[f64; 3]> {
    let g = s.iso_geometry(constant_u, t).unwrap();
    if end {
        g.derivative_jet(1., 3, KnotSide::Left).unwrap()
    } else {
        g.derivative_jet(0., 3, KnotSide::Right).unwrap()
    }
}

#[test]
fn form_lock_preserves_each_requested_derivative_on_all_four_rational_edges() {
    let s = panel();
    let at = [0.41, 0.53];
    let d = [1., -0.5, 5.];
    let p = s.evaluate(at[0], at[1]).unwrap().point;
    for grade in 0..=3 {
        let moved = s.form_move(at, d, grade, 0.02, &go).unwrap();
        same(
            moved.evaluate(at[0], at[1]).unwrap().point,
            std::array::from_fn(|i| p[i] + d[i]),
            2e-11,
        );
        assert_eq!(moved.native_domain(), s.native_domain());
        let mut changed = false;
        for i in 0..=20 {
            for constant in [false, true] {
                for end in [false, true] {
                    let get = |x| section(x, constant, i as f64 / 20., end);
                    let (a, b) = (get(&s), get(&moved));
                    for k in 0..=grade {
                        same(a[k], b[k], [1e-10, 1e-9, 1e-7, 1e-5][k]);
                    }
                    if grade < 3 && (a[grade + 1][2] - b[grade + 1][2]).abs() > 1e-3 {
                        changed = true;
                    }
                }
            }
        }
        assert!(grade == 3 || changed);
    }
}

#[test]
fn local_surface_match_holds_both_boundaries_through_g3() {
    let make = |x, d| {
        Surface::from_plane(PlaneSurface::new([x, 0., 0.], [40., 0., 0.], [0., 40., 0.]).unwrap())
            .form_move([0.5, 0.5], [0., 0., d], 0, 0.05, &go)
            .unwrap()
    };
    let a = make(0., 2.);
    let b = make(40., -4.);
    for g in 0..=3 {
        let matched = a.form_match(&b, [1, 0], [g, 3], false, 1., &go).unwrap();
        let ExactSurface::Nurbs { points, nu, nv, .. } = matched.exact_form().unwrap() else {
            panic!()
        };
        let ExactSurface::Nurbs { points: before, .. } = a.exact_form().unwrap() else {
            panic!()
        };
        let fixed = (nu - g - 1) * nv;
        assert_eq!(points[..fixed], before[..fixed]);
        for i in 0..=20 {
            let t = i as f64 / 20.;
            let new = section(&matched, false, t, true);
            let target = section(&b, false, t, false);
            for k in 0..=g {
                same(new[k], target[k], [1e-10, 1e-9, 1e-7, 1e-5][k]);
            }
            assert_eq!(
                section(&matched, false, t, false),
                section(&a, false, t, false)
            );
        }
    }
}

#[test]
fn non_dyadic_auto_refined_matches_preserve_domains_and_reverse_edges() {
    let make_target = |x, d| {
        Surface::from_plane(PlaneSurface::new([x, 0., 0.], [40., 0., 0.], [0., 40., 0.]).unwrap())
            .form_move([0.5, 0.5], [0., 0., d], 0, 0.05, &go)
            .unwrap()
    };
    let a = flat_quadratic_patch([0.1, 0.4], [0.0, 0.3], 0., false);
    let b = make_target(40., -4.);
    for g in 0..=3 {
        let matched = a.form_match(&b, [1, 0], [g, 3], false, 1., &go).unwrap();
        assert_eq!(matched.native_domain(), a.native_domain());
        for i in 0..=16 {
            let t = i as f64 / 16.;
            let new = section(&matched, false, t, true);
            let target = section(&b, false, t, false);
            for k in 0..=g {
                same(new[k], target[k], [1e-10, 1e-9, 1e-7, 1e-5][k]);
            }
        }
    }
    let reversed_target = flat_quadratic_patch([1.2, 1.5], [-0.2, 0.1], 40., true);
    let reversed = a
        .form_match(&reversed_target, [1, 0], [3, 3], true, 1., &go)
        .unwrap();
    assert_eq!(reversed.native_domain(), a.native_domain());
    for i in 0..=16 {
        let t = i as f64 / 16.;
        let new = section(&reversed, false, t, true);
        let target = section(&reversed_target, false, 1. - t, false);
        for k in 0..4 {
            same(new[k], target[k], [1e-10, 1e-9, 1e-7, 1e-5][k]);
        }
    }
}

#[test]
fn guards_reject_unknown_grades_unreachable_handles_and_interruption() {
    let (a, b) = supports();
    assert!(ko::form_blend(&a, &b, [4, 1], [1.; 2], [0.; 3], &go).is_err());
    assert!(ko::form_blend(&a, &b, [3, 3], [0., 1.], [0.; 3], &go).is_err());
    assert!(ko::form_blend(&a, &b, [3, 3], [1.; 2], [0.; 3], &|| true).is_err());
    let s = panel();
    for at in [[0., 0.4], [f64::NAN, 0.2], [0.5, 1.]] {
        assert!(s.form_move(at, [1.; 3], 3, 0., &go).is_err());
    }
    let calls = Cell::new(0);
    let x = s.form_move([0.5, 0.5], [1.; 3], 3, 0., &|| {
        calls.set(calls.get() + 1);
        calls.get() > 10
    });
    assert!(x.is_err() && calls.get() > 10);
    assert!(s.form_match(&s, [0, 4], [3, 2], false, 1., &go).is_err());
    let (a, b) = (Value::Curve(a.into()), Value::Curve(b.into()));
    for invalid in [3.1, -1., 4., f64::NAN] {
        assert!(
            nurbs_nodes::run(
                K::CurveFormDeviation,
                &[&a, &b, &Value::Number(invalid)],
                &go
            )
            .is_err()
        );
    }
}

#[test]
fn g3_brep_blend_and_sheet_match_reach_the_kernel_without_downgrades() {
    use solidcraft_kernel::{Continuity, seam_continuity};
    let a = kb::box_solid(20., 20., 20., &go).unwrap();
    let b = kb::translate(&a, [50., 0., 0.], &go).unwrap();
    assert!(ko::blend_surface(&a, 0., &b, 0., (3.5, 2.), 0., &go).is_err());
    let edge = b
        .body()
        .edges(0.01)
        .unwrap()
        .into_iter()
        .find(|e| e.index == 0)
        .unwrap();
    let sheet = ko::blend_surface(&a, 0., &b, 0., (3., 3.), 0., &go).unwrap();
    assert!(!sheet.is_closed());
    let m = ko::match_sheet(&sheet, 0., &b, 0., 3., &go).unwrap();
    let (gap, angle, order) = seam_continuity(m.body(), b.body(), &[edge.mid]).unwrap();
    assert_eq!(order, Continuity::G3);
    assert!(gap < 1e-6 && angle < 0.01);
}

#[test]
fn g3_reversed_target_and_swap_axes_align_the_physical_sections() {
    // Target V-min has decreasing Y. Its V derivative points along +X.
    let source = Surface::plane(40., 40.).unwrap();
    let target = Surface::from_plane(
        PlaneSurface::new([20., 20., 0.], [0., -40., 0.], [40., 0., 0.]).unwrap(),
    );
    let joined = source
        .form_match(&target, [1, 2], [3, 3], true, 1., &go)
        .unwrap();
    for i in 0..=16 {
        let t = i as f64 / 16.;
        let a = section(&joined, false, t, true);
        let b = section(&target, true, 1. - t, false);
        for k in 0..4 {
            same(a[k], b[k], 1e-6);
        }
    }
}
