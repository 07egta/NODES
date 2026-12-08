//! Scalar-only arc-length shortcuts. Uncertain geometry keeps the existing
//! adaptive integrator and its refusal/certification policy. Inverse tables
//! intentionally do not use these shortcuts.
use super::{Basis, CurveGeometry, NurbsCurve, Point3, TAU, dot, norm, scale, sub};

// Keep calculations well inside the finite range of both the existing
// derivative evaluator and these geometric checks.
const MAX_COORD: f64 = 1e100;
const MIN_LENGTH: f64 = 1e-100;
const REL_GAP: f64 = 1e-12;

fn bounded(p: Point3) -> bool {
    p.iter().all(|x| x.is_finite() && x.abs() <= MAX_COORD)
}

pub(super) fn try_length(curve: &CurveGeometry) -> Option<f64> {
    match curve.basis.as_ref() {
        Basis::Nurbs(n) => {
            // Only full normalized, nonperiodic curves. Narrow clocks,
            // trims, degree-one rational spans and weak weights stay on
            // their original paths.
            if n.periodic
                || n.domain() != [0., 1.]
                || (curve.interval != [0., 1.] && curve.interval != [1., 0.])
                || n.degree == 1
            {
                return None;
            }
            if n.h.iter().all(|h| h[3] == 1.) {
                straight_bezier(n)
            } else {
                circular_chain(n)
            }
        }
        Basis::Helix {
            origin,
            x,
            y,
            rise,
            turns,
            radial_change,
        } => {
            if *radial_change != 0. || !bounded(*origin) {
                return None;
            }
            constant_radius_helix(*x, *y, *rise, *turns, curve.interval)
        }
    }
}

// A degree-three-or-higher polynomial Bezier's chord and control polygon
// bound its length. Polynomial quadratics belong to the separate #1770 draft.
// Only skip quadrature when their gap is much smaller than the existing
// relative tolerance; the midpoint is then within half the geometric gap.
fn straight_bezier(n: &NurbsCurve) -> Option<f64> {
    if n.degree < 3
        || n.h.len() != n.degree + 1
        || n.knots[..=n.degree].iter().any(|&k| k != 0.)
        || n.knots[n.degree + 1..].iter().any(|&k| k != 1.)
    {
        return None;
    }
    let p = |i: usize| super::xyz(n.h[i]);
    if !(0..n.h.len()).all(|i| bounded(p(i))) {
        return None;
    }
    let chord = norm(sub(p(n.h.len() - 1), p(0)));
    let polygon: f64 = (1..n.h.len())
        .map(|i| norm(sub(p(i), p(i - 1))))
        .sum();
    if chord >= MIN_LENGTH && (polygon - chord).abs() <= REL_GAP * chord {
        Some(chord + (polygon - chord) * 0.5)
    } else {
        None
    }
}

// Each quadratic rational Bezier span of a circular chain has endpoint
// weights 1 and middle weight w = cos(half angle). The tangent intersection
// is perpendicular to the half chord, at distance d*tan(half angle).
//
// Replacing only the middle control by the ideal circular control changes
// length by at most 2*delta: the middle rational Bernstein coefficient
// rises from 0 to its maximum <= 1 and falls back to 0. We accept only a
// small relative geometric discrepancy, with ample floating-point margin.
// This is a conservative numerical shortcut, not an interval certificate.
fn circular_chain(n: &NurbsCurve) -> Option<f64> {
    if n.degree != 2 || n.h.len() < 3 || n.h.len() > 129 {
        return None;
    }
    let spans = (n.h.len() - 1) / 2;
    if n.h.len() != 2 * spans + 1
        || n.knots[..3] != [0.; 3]
        || n.knots[n.knots.len() - 3..] != [1.; 3]
    {
        return None;
    }
    let mut last = 0.;
    for i in 1..spans {
        let k = n.knots[2 * i + 1];
        if k != n.knots[2 * i + 2] || k - last < 1e-6 {
            return None;
        }
        last = k;
    }
    if 1. - last < 1e-6 {
        return None;
    }
    let mut total = 0.;
    for h in n.h.windows(3).step_by(2) {
        let w = h[1][3];
        if h[0][3] != 1. || h[2][3] != 1. || !(0.5..=0.9999).contains(&w) {
            return None;
        }
        let p0 = super::xyz(h[0]);
        let p1 = super::xyz(h[1]).map(|x| x / w);
        let p2 = super::xyz(h[2]);
        if ![p0, p1, p2].into_iter().all(bounded) {
            return None;
        }
        let half_chord = scale(sub(p2, p0), 0.5);
        let d = norm(half_chord);
        // Large world-coordinate offsets can obscure the middle-control
        // geometry in floating point. Leave them to the existing evaluator.
        if d < MIN_LENGTH
            || [p0, p1, p2]
                .iter()
                .flatten()
                .any(|x| x.abs() > 16. * d)
        {
            return None;
        }
        let axis = half_chord.map(|x| x / d);
        let q = sub(sub(p1, p0), half_chord);
        let parallel = dot(q, axis);
        let perpendicular = norm(sub(q, scale(axis, parallel)));
        let sin_half = ((1. - w) * (1. + w)).sqrt();
        let ideal = d * sin_half / w;
        if parallel.abs() + (perpendicular - ideal).abs() > REL_GAP * d {
            return None;
        }
        total += d * (2. * w.acos() / sin_half);
    }
    total.is_finite().then_some(total)
}

// For a circular helix, the radial derivative and axial displacement are
// orthogonal and the speed is constant. Normalize each axis independently
// before checking dot products. The permitted orthogonality/radius residual
// is only a few dozen ulps; its effect on speed is far below REL_GAP.
fn constant_radius_helix(
    x: Point3,
    y: Point3,
    rise: Point3,
    turns: f64,
    [a, b]: [f64; 2],
) -> Option<f64> {
    if ![x, y, rise].into_iter().all(bounded)
        || !(0. ..=1.).contains(&a)
        || !(0. ..=1.).contains(&b)
        || (b - a).abs() < 1e-12
        || !turns.is_finite()
        || turns.abs() > 100.
    {
        return None;
    }
    let rx = norm(x);
    let ry = norm(y);
    let rz = norm(rise);
    const EPS: f64 = 32. * f64::EPSILON;
    if rx < MIN_LENGTH || ry < MIN_LENGTH || (rx - ry).abs() > EPS * rx.max(ry) {
        return None;
    }
    let ux = x.map(|v| v / rx);
    let uy = y.map(|v| v / ry);
    if dot(ux, uy).abs() > EPS {
        return None;
    }
    if rz != 0. {
        if rz < MIN_LENGTH {
            return None;
        }
        let uz = rise.map(|v| v / rz);
        if dot(ux, uz).abs() > EPS || dot(uy, uz).abs() > EPS {
            return None;
        }
    }
    let value = (rx * (TAU * turns).abs()).hypot(rz) * (b - a).abs();
    (value.is_finite() && value >= MIN_LENGTH).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{f64::consts::FRAC_PI_2, hint::black_box, time::Instant};

    fn bezier(points: Vec<Point3>) -> CurveGeometry {
        CurveGeometry::nurbs(NurbsCurve::bezier(points).unwrap())
    }

    fn arc(radius: f64) -> CurveGeometry {
        CurveGeometry::arc(
            [0.; 3],
            [radius, 0., 0.],
            [0., radius, 0.],
            0.,
            FRAC_PI_2,
        )
        .unwrap()
    }

    fn helix() -> CurveGeometry {
        CurveGeometry::helix(
            [0.; 3],
            [0.01, 0., 0.],
            [0., 0.01, 0.],
            [0., 0., 2.],
            100.,
            0.,
        )
        .unwrap()
    }

    fn cases() -> Vec<(&'static str, CurveGeometry, f64, bool)> {
        let high = 200.0_f64;
        vec![
            ("line", bezier(vec![[0.; 3], [3., 4., 0.]]), 5., false),
            ("quarter-circle", arc(24.), 24. * FRAC_PI_2, true),
            ("tiny-radius", arc(1e-6), 1e-6 * FRAC_PI_2, true),
            (
                "circle",
                CurveGeometry::circle([0.; 3], [0., 0., 1.], 24.).unwrap(),
                24. * TAU,
                true,
            ),
            (
                "collinear-cubic",
                bezier(vec![[0.; 3], [0.2, 0., 0.], [0.7, 0., 0.], [3., 0., 0.]]),
                3.,
                true,
            ),
            (
                "high-curvature-parabola",
                bezier(vec![[0.; 3], [0.5, 0., 0.], [1., 100., 0.]]),
                high.hypot(1.) / 2. + high.asinh() / (2. * high),
                false,
            ),
            ("many-turn-helix", helix(), TAU.hypot(2.), true),
        ]
    }

    #[test]
    fn analytic_references_and_legacy_quadrature_work() {
        for (name, curve, expected, fast) in cases() {
            for c in [curve.clone(), curve.reversed()] {
                assert_eq!(try_length(&c).is_some(), fast, "{name}");
                let legacy = c.length_table(&|| false).unwrap();
                let new = c.length_value(&|| false).unwrap();
                assert!(
                    (legacy.total() - expected).abs() <= 1e-9 * (1. + expected),
                    "{name}: legacy = {}",
                    legacy.total()
                );
                let tolerance = if fast {
                    4. * REL_GAP * expected
                } else {
                    1e-9 * (1. + expected)
                };
                assert!((new - expected).abs() <= tolerance, "{name}: {new}");
                if !fast {
                    assert_eq!(new, legacy.total(), "{name}");
                }
                assert!(c.length_value(&|| true).is_err());
                // The existing inverse continues to use the unchanged table.
                assert_eq!(legacy.parameter(&c, 0., &|| false).unwrap(), 0.);
                assert_eq!(
                    legacy.parameter(&c, legacy.total(), &|| false).unwrap(),
                    1.
                );
            }
        }
    }

    #[test]
    fn uncertain_geometry_preserves_legacy_path() {
        let ellipse = CurveGeometry::arc(
            [0.; 3],
            [2., 0., 0.],
            [0., 1., 0.],
            0.,
            FRAC_PI_2,
        )
        .unwrap();
        let weak = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
                vec![1e-8, 0.5, 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap(),
        );
        let unclamped = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0.; 3], [1., 0., 0.], [2., 0., 0.]],
                vec![1.; 3],
                vec![-2., -1., 0., 1., 2., 3.],
            )
            .unwrap(),
        );
        let skew = CurveGeometry::helix(
            [0.; 3],
            [1., 0., 0.],
            [0.1, 1., 0.],
            [0., 0., 2.],
            2.,
            0.,
        )
        .unwrap();
        let spiral = CurveGeometry::helix(
            [0.; 3],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 2.],
            2.,
            0.25,
        )
        .unwrap();
        for c in [
            ellipse,
            weak,
            unclamped,
            skew,
            spiral,
            arc(24.).subcurve(0.2, 0.8).unwrap(),
            arc(24.)
                .affine(|p| super::super::add(p, [1e8, 0., 0.]))
                .unwrap(),
            bezier(vec![[0.; 3], [1., 0., 0.], [2., 0., 0.]]),
            bezier(vec![[0.; 3], [1., 0., 0.], [0.; 3]]),
        ] {
            assert!(try_length(&c).is_none());
        }
        let trim = helix().subcurve(0.25, 0.75).unwrap().reversed();
        let value = trim.length_value(&|| false).unwrap();
        assert!((value - TAU.hypot(2.) * 0.5).abs() < 1e-11);
    }

    #[test]
    #[ignore = "run explicitly in release mode for comparative timing"]
    fn scalar_length_benchmark() {
        const REPEATS: u32 = 200;
        for (name, c, reference, fast) in cases() {
            let table = c.length_table(&|| false).unwrap();
            // Five evaluations for each initial interval; ten per refine
            // invocation. Every terminal refine emits exactly two leaves.
            let work = if c.as_nurbs().is_some_and(|n| n.degree() == 1) {
                0
            } else {
                10 * table.leaves.len() - 5 * (c.breaks().len() - 1)
            };
            let start = Instant::now();
            for _ in 0..REPEATS {
                black_box(black_box(&c).length_table(&|| false).unwrap().total());
            }
            let old = start.elapsed() / REPEATS;
            let start = Instant::now();
            for _ in 0..REPEATS {
                black_box(black_box(&c).length_value(&|| false).unwrap());
            }
            let new = start.elapsed() / REPEATS;
            let new_work = if fast { 0 } else { work };
            let error = (c.length_value(&|| false).unwrap() - reference).abs();
            println!(
                "{name}: {work} -> {new_work} speed samples, {old:?} -> {new:?}, absolute error {error:e}"
            );
        }
    }
}
