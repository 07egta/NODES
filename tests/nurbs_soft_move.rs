use nodes::curve_geometry::{CurveGeometry, NurbsCurve, control_edit::SoftMove};
use nodes::engine::Evaluator;
use nodes::model::Value;
use nodes::persistence;
use nodes::surface_kernel::NurbsSurface;
use std::cell::Cell;

fn motion(radius: f64, locked_layers: usize) -> SoftMove {
    SoftMove {
        radius,
        locked_layers,
        delta: [0., 0., 3.],
    }
}

fn displacement(a: [f64; 3], b: [f64; 3], wanted: [f64; 3]) {
    for i in 0..3 {
        assert!(
            (b[i] - a[i] - wanted[i]).abs() < 1e-10,
            "{a:?} -> {b:?}, requested {wanted:?}"
        );
    }
}

#[test]
fn folded_control_polygon_has_no_jump_to_a_nearby_limb() {
    let c = CurveGeometry::nurbs(
        NurbsCurve::uniform(
            vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [2., 0., 0.],
                [20., 0., 0.],
                [20., 0.1, 0.],
                [0., 0.1, 0.],
            ],
            1,
            false,
        )
        .unwrap(),
    );
    let out = c.soft_move(0., motion(2., 0), &|| false).unwrap();
    let cp = out.as_nurbs().unwrap().control_points();
    assert_eq!(cp[0][2], 3.);
    assert_eq!(cp[1][2], 3. * 0.5_f64.powi(4) * 3.);
    assert_eq!(cp[2..], c.as_nurbs().unwrap().control_points()[2..]);
}

#[test]
fn rational_arc_is_calibrated_at_the_handle_instead_of_the_control() {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let arc = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            vec![1., w, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )
        .unwrap(),
    );
    let out = arc.soft_move(0.5, motion(3., 1), &|| false).unwrap();
    let c = out.as_nurbs().unwrap();
    assert!((c.control_points()[1][2] - 3. * (1. + w) / w).abs() < 1e-12);
    assert_eq!(c.weights(), arc.as_nurbs().unwrap().weights());
    assert_eq!(c.knots(), arc.as_nurbs().unwrap().knots());
    assert_eq!(arc.point(0.).unwrap(), out.point(0.).unwrap());
    assert_eq!(arc.point(1.).unwrap(), out.point(1.).unwrap());
    displacement([w, w, 0.], out.point(0.5).unwrap(), [0., 0., 3.]);
}

#[test]
fn pinned_curve_preserves_two_derivatives_at_reversed_and_trimmed_ends() {
    let base = CurveGeometry::nurbs(
        NurbsCurve::uniform(
            (0..18).map(|i| [i as f64, (i as f64).sin(), 0.]).collect(),
            3,
            false,
        )
        .unwrap(),
    );
    for c in [base.reversed(), base.subcurve(0.93, 0.08).unwrap()] {
        let m = SoftMove {
            delta: [1., -2., 4.],
            ..motion(30., 3)
        };
        let out = c.soft_move(0.37, m, &|| false).unwrap();
        assert_eq!(out.domain(), c.domain());
        for t in [0., 1.] {
            assert_eq!(c.derivatives(t).unwrap(), out.derivatives(t).unwrap());
        }
        displacement(c.point(0.37).unwrap(), out.point(0.37).unwrap(), m.delta);
    }
}

#[test]
fn periodic_support_wraps_through_the_seam_only_once() {
    let p = (0..12)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / 12.;
            [a.cos(), a.sin(), 0.]
        })
        .collect();
    let c = CurveGeometry::nurbs(NurbsCurve::uniform(p, 3, true).unwrap());
    let out = c.soft_move(0., motion(2.2, 3), &|| false).unwrap();
    let cp = out.as_nurbs().unwrap().control_points();
    assert!(out.periodic());
    assert_eq!(&cp[..3], &cp[12..]);
    assert!(cp[11][2] > 0.);
    assert_eq!(cp[7][2], 0.);
    for t in [0., 1.] {
        displacement(c.point(t).unwrap(), out.point(t).unwrap(), [0., 0., 3.]);
    }
}

#[test]
fn a_reversed_rational_line_uses_its_normalized_clock() {
    let lo = 1.;
    let hi = 1.0_f64.next_up();
    let c = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [4., 0., 0.]],
            vec![1., 3.],
            vec![lo, lo, hi, hi],
        )
        .unwrap(),
    )
    .reversed();
    let out = c.soft_move(0.5, motion(5., 0), &|| false).unwrap();
    displacement([3., 0., 0.], out.point(0.5).unwrap(), [0., 0., 3.]);
}

#[test]
fn rational_surface_preserves_jets_on_all_four_edges() {
    let knots = vec![0., 0., 0., 0., 0.2, 0.4, 0.6, 0.8, 1., 1., 1., 1.];
    let s = NurbsSurface::new(
        8,
        8,
        3,
        3,
        knots.clone(),
        knots,
        (0..64)
            .map(|i| [(i / 8) as f64, (i % 8) as f64, 0.])
            .collect(),
        (0..64).map(|i| 1. + ((i * 5) % 7) as f64 * 0.3).collect(),
    )
    .unwrap();
    let m = SoftMove {
        delta: [0.01, -0.2, 1.],
        ..motion(20., 3)
    };
    let (u, v) = (0.47, 0.53);
    let out = s.soft_move(u, v, m, &|| false).unwrap();
    displacement(
        s.evaluate(u, v).unwrap().point,
        out.evaluate(u, v).unwrap().point,
        m.delta,
    );
    for i in 0..=20 {
        let t = i as f64 / 20.;
        for (a, b) in [(t, 0.), (t, 1.), (0., t), (1., t)] {
            assert_eq!(
                s.derivatives2(a, b, &|| false).unwrap(),
                out.derivatives2(a, b, &|| false).unwrap()
            );
        }
    }
    let before = s.control_net().unwrap();
    let after = out.control_net().unwrap();
    for (p, q) in before.points.iter().zip(after.points) {
        assert_eq!(p.weight, q.weight);
    }
}

#[test]
fn closed_u_seam_keeps_its_original_support() {
    let s = NurbsSurface::vase(10., 12., 8., 20.).unwrap();
    let out = s.soft_move(0.5, 0.5, motion(60., 1), &|| false).unwrap();
    for u in [0., 1.] {
        assert_eq!(
            s.derivatives2(u, 0.25, &|| false).unwrap(),
            out.derivatives2(u, 0.25, &|| false).unwrap()
        );
        assert!(s.soft_move(u, 0.5, motion(60., 0), &|| false).is_err());
    }
}

#[test]
fn impossible_constraints_and_cancellation_do_not_mutate_the_input() {
    let s = NurbsSurface::panel(40., 40., 20.).unwrap();
    let initial = s.clone();
    for m in [
        motion(10., 1),
        motion(100., 2),
        motion(0., 0),
        motion(f64::NAN, 1),
        motion(100., 4),
        SoftMove {
            delta: [0., 0., f64::INFINITY],
            ..motion(50., 1)
        },
    ] {
        assert!(s.soft_move(0.5, 0.5, m, &|| false).is_err());
    }
    assert!(
        s.soft_move(0.0001, 0.5, motion(100., 1), &|| false)
            .is_err()
    );
    assert!(s.soft_move(-0.01, 0.5, motion(100., 0), &|| false).is_err());
    let calls = Cell::new(0);
    assert!(
        s.soft_move(0.5, 0.5, motion(100., 0), &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 5
        })
        .is_err()
    );
    assert!(calls.get() >= 5);
    assert_eq!(s, initial);
    let zero = SoftMove {
        delta: [0.; 3],
        ..motion(1., 3)
    };
    assert_eq!(s.soft_move(0.5, 0.5, zero, &|| false).unwrap(), s);
}

#[test]
fn both_graph_nodes_roundtrip_and_recompute_independently() {
    let project =
        persistence::decode_project(include_bytes!("../examples/curves/19-soft-move.morph"))
            .unwrap();
    let mut graph = persistence::decode_project(&serde_json::to_vec(&project).unwrap())
        .unwrap()
        .graph;
    let mut evaluator = Evaluator::default();
    for (rise, drop) in [(8., -4.), (2., -4.), (2., 6.)] {
        for (id, x) in [(1, rise), (4, drop)] {
            graph.node_mut(id).unwrap().params.insert("dz".into(), x);
        }
        let evaluation = evaluator.evaluate(&graph, &|| false);
        for (id, z) in [(2, 3. + rise), (5, 3. + drop)] {
            let v = &evaluation.outputs[&id].as_ref().unwrap().branches[&vec![0]][0];
            let Value::Point(p) = v else {
                panic!("expected evaluated point")
            };
            displacement([0.; 3], *p, [0., 0., z]);
        }
    }
}

#[test]
fn affine_plane_gains_a_smooth_interior_while_the_boundary_is_pinned() {
    use nodes::surface_kernel::{PlaneSurface, Surface};
    let s = Surface::from_plane(
        PlaneSurface::new([1., -3., 2.], [20., 4., -7.], [0., 26., 8.]).unwrap(),
    );
    let m = motion(60., 3);
    let out = s.soft_move(0.46, 0.51, m, &|| false).unwrap();
    assert_eq!(out.control_net().unwrap().dimensions, [8, 8]);
    displacement(
        s.evaluate(0.46, 0.51).unwrap().point,
        out.evaluate(0.46, 0.51).unwrap().point,
        m.delta,
    );
    for (u, v) in [(0., 0.33), (1., 0.77), (0.8, 1.), (0.13, 0.)] {
        let a = s.derivatives2(u, v, &|| false).unwrap();
        let b = out.derivatives2(u, v, &|| false).unwrap();
        for (x, y) in [
            (a.first.point, b.first.point),
            (a.first.du, b.first.du),
            (a.first.dv, b.first.dv),
            (a.duu, b.duu),
            (a.duv, b.duv),
            (a.dvv, b.dvv),
        ] {
            displacement(x, y, [0.; 3]);
        }
    }
}
