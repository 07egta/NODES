use solidcraft_geom::{Seg2, Vec2, bezier};

#[test]
fn splits_preserve_small_valid_interior_parameters_on_large_curves() {
    let r = 2_f64.powi(19);
    let e = 2_f64.powi(-35);
    let p = |x: f64, y: f64| Vec2::new(r * x, r * y);
    let line = Seg2::Line { a: p(0., 0.), b: p(1., 0.) };
    let arc = Seg2::Arc { center: Vec2::ZERO, radius: r, start: 0., sweep: -1. };
    let cubic = Seg2::Cubic { p0: p(0., 0.), p1: p(0.25, 0.5), p2: p(0.75, 0.25), p3: p(1., 0.) };
    let quartic = bezier(&[p(0., 0.), p(0.25, 0.25), p(0.5, 0.75), p(0.75, 0.5), p(1., 0.)]).unwrap();
    let conic = Seg2::Conic { a: p(1., 0.), apex: p(1., 1.), b: p(0., 1.), w: std::f64::consts::FRAC_1_SQRT_2 };
    for seg in [line, arc, cubic, quartic, conic] {
        for t in [e, 0.5, 1. - e] {
            let (left, right) = seg.split_at(t);
            let want = seg.point_at(t);
            assert!(left.end().dist(want) < 5e-10, "left endpoint {:?} instead of {want:?} at t={t}, {seg:?}", left.end());
            assert!(right.start().dist(want) < 5e-10, "right endpoint {:?} instead of {want:?} at t={t}, {seg:?}", right.start());
            assert!(left.start().dist(seg.start()) < 5e-10);
            assert!(right.end().dist(seg.end()) < 5e-10);
        }
    }
}

#[test]
fn invalid_boundary_inputs_keep_the_legacy_nonzero_piece() {
    let s = Seg2::Line { a: Vec2::ZERO, b: Vec2::new(10., 0.) };
    for t in [-1., 0.] {
        let (a, b) = s.split_at(t);
        assert_eq!(a.end(), s.point_at(1e-9));
        assert_eq!(a.end(), b.start());
    }
    for t in [1., 2.] {
        let (a, b) = s.split_at(t);
        assert_eq!(a.end(), s.point_at(1. - 1e-9));
        assert_eq!(a.end(), b.start());
    }
}
