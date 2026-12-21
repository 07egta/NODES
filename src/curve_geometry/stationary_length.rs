//! Zero-speed (cusp / fold-back) breakpoints for arc-length quadrature.
//!
//! At an interior point where C'(c) = 0 the speed |C'(t)| behaves like
//! |t - c| * g(t): it has a kink. Gauss quadrature on an interval containing
//! the kink converges only like h^2, so bisection at a non-dyadic cusp either
//! exhausts its depth (no length at all) or stops with a silently wrong value.
//! Splitting the integration interval at the stationary point leaves a smooth
//! integrand on each side, so the existing adaptive rule converges normally.
use super::{CurveGeometry, MAX_DEGREE, R, dot, norm, span, stopped, sub};

/// A span whose control differences all point within ~86 degrees of its chord
/// has a speed bounded away from zero, because C'(t) is a non-negative
/// combination of P_j - P_i (j > i) for positive weights (B-spline total
/// positivity). Such spans are not sampled.
const CONE_COSINE: f64 = 1. / 16.;
/// Only a local speed minimum this small relative to the span's sampled
/// maximum is treated as a cusp. Shallower minima are smooth enough for the
/// adaptive rule and are left untouched.
const NEAR_ZERO_RATIO: f64 = 1. / 16.;
const ROOT_STEPS: usize = 200;

/// Return `breaks` (normalized, increasing) with every interior near-zero
/// speed minimum of a NURBS curve inserted.
pub(super) fn with_zero_speed_breaks(
    curve: &CurveGeometry,
    breaks: Vec<f64>,
    cancel: &dyn Fn() -> bool,
) -> R<Vec<f64>> {
    zero_speed_breaks(curve, breaks, cancel, true)
}

/// `certify` = false runs the sampling search on every span the cone test
/// does not clear (the reference the certified skip must reproduce).
fn zero_speed_breaks(
    curve: &CurveGeometry,
    breaks: Vec<f64>,
    cancel: &dyn Fn() -> bool,
    certify: bool,
) -> R<Vec<f64>> {
    let Some(n) = curve.as_nurbs() else {
        return Ok(breaks);
    };
    if n.degree < 2 {
        return Ok(breaks);
    }
    let [ia, ib] = curve.interval;
    // Evaluator speed at each break, computed on first use.
    let mut ends = vec![None; breaks.len()];
    let mut end_speed = |i: usize| {
        *ends[i].get_or_insert_with(|| probe(curve, breaks[i]).map_or(f64::NAN, |(_, s, _)| s))
    };
    let mut out = Vec::with_capacity(breaks.len());
    for (i, w) in breaks.windows(2).enumerate() {
        stopped(cancel)?;
        out.push(w[0]);
        if cone_bounded(curve, w[0], w[1]) {
            continue;
        }
        // A certified speed floor above NEAR_ZERO_RATIO of the certified
        // maximum means no minimum the sampling search finds could pass its
        // acceptance test, so that search would add nothing here.
        if certify && let (Ok(t0), Ok(t1)) = (curve.native(w[0]), curve.native(w[1])) {
            let (lo, hi) = (t0.min(t1), t0.max(t1));
            let ends = [end_speed(i), end_speed(i + 1)];
            let scale = (ib - ia).abs() / (hi - lo);
            if speed_bound::speed_stays_above(n, lo, hi, scale, ends, NEAR_ZERO_RATIO) {
                continue;
            }
        }
        out.extend(span_minima(curve, w[0], w[1], cancel)?);
    }
    out.extend(breaks.last());
    Ok(out)
}

fn cone_bounded(curve: &CurveGeometry, a: f64, b: f64) -> bool {
    let Some(n) = curve.as_nurbs() else {
        return true;
    };
    let [ia, ib] = curve.interval;
    let t = ia + (ib - ia) * ((a + b) / 2.);
    if !t.is_finite() {
        return false;
    }
    let p = n.degree;
    let k = span(p, n.h.len(), &n.knots, t);
    let mut pts = [[0.; 3]; MAX_DEGREE + 1];
    for (q, h) in pts.iter_mut().zip(&n.h[k - p..=k]) {
        *q = [h[0] / h[3], h[1] / h[3], h[2] / h[3]];
    }
    let pts = &pts[..=p];
    let chord = sub(pts[p], pts[0]);
    let len = norm(chord);
    if !(len.is_finite() && len > 0.) {
        return false;
    }
    let d = chord.map(|v| v / len);
    for (i, &pi) in pts.iter().enumerate() {
        for &pj in &pts[i + 1..] {
            let e = sub(pj, pi);
            let l = norm(e);
            if !l.is_finite() {
                return false;
            }
            // Coincident controls contribute nothing to C'.
            if l > 0. && dot(d, e) < CONE_COSINE * l {
                return false;
            }
        }
    }
    true
}

/// Velocity-acceleration product g = C'.C'' (half the derivative of speed^2),
/// speed and |C''| at a normalized parameter. An evaluation failure only
/// disables splitting; the quadrature itself reports any real problem.
fn probe(curve: &CurveGeometry, u: f64) -> Option<(f64, f64, f64)> {
    let d = curve.derivatives(u).ok()?;
    Some((dot(d[1], d[2]), norm(d[1]), norm(d[2])))
}

/// Extra sampling levels for a cell where a zero of the speed is still
/// plausible, and the number of sub-cells per level.
const REFINE_DEPTH: usize = 2;
const REFINE_SPLIT: usize = 8;

type Sample = (f64, (f64, f64, f64));

fn span_minima(curve: &CurveGeometry, a: f64, b: f64, cancel: &dyn Fn() -> bool) -> R<Vec<f64>> {
    let samples = 8 * (curve.as_nurbs().map_or(3, |n| n.degree) + 1);
    let mut grid: Vec<Sample> = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let u = if i == samples {
            b
        } else {
            a + (b - a) * (i as f64 / samples as f64)
        };
        let Some(sample) = probe(curve, u) else {
            return Ok(Vec::new());
        };
        grid.push((u, sample));
    }
    let max_speed = grid.iter().fold(0_f64, |m, (_, (_, s, _))| m.max(*s));
    let width = b - a;
    let mut found = Vec::new();
    let mut cells: Vec<(Sample, Sample, usize)> =
        grid.windows(2).map(|w| (w[0], w[1], 0)).collect();
    while let Some((lo_sample, hi_sample, depth)) = cells.pop() {
        let (lo, (g_lo, s_lo, k_lo)) = lo_sample;
        let (hi, (g_hi, s_hi, k_hi)) = hi_sample;
        // A minimum and a maximum of the speed sharing one cell leave no sign
        // change of g at its ends (two close cusps, or a cusp next to a loop).
        // A speed minimum m at c in the cell needs s_lo <= m + L (c - lo) and
        // s_hi <= m + L (hi - c), L = max |C''| on the cell. With L taken as
        // twice the larger end value, cells that could hide a minimum below
        // L h / 2 are sampled more finely; a shallower minimum is no narrower
        // than the cell, which the adaptive rule resolves by bisection.
        let reach = 2. * k_lo.max(k_hi) * (hi - lo);
        if depth < REFINE_DEPTH && s_lo + s_hi <= reach {
            stopped(cancel)?;
            let mut sub = Vec::with_capacity(REFINE_SPLIT + 1);
            sub.push(lo_sample);
            for k in 1..REFINE_SPLIT {
                let u = lo + (hi - lo) * (k as f64 / REFINE_SPLIT as f64);
                let Some(sample) = probe(curve, u) else {
                    return Ok(Vec::new());
                };
                sub.push((u, sample));
            }
            sub.push(hi_sample);
            cells.extend(sub.windows(2).map(|w| (w[0], w[1], depth + 1)));
            continue;
        }
        // Speed decreases then increases: a local minimum of |C'| in (lo, hi].
        if !(g_lo < 0. && g_hi >= 0.) {
            continue;
        }
        stopped(cancel)?;
        let c = if g_hi == 0. {
            Some(hi)
        } else {
            root(curve, [lo, hi], [g_lo, g_hi])
        };
        let Some((c, (_, speed, bend))) = c.and_then(|c| probe(curve, c).map(|q| (c, q))) else {
            return Ok(Vec::new());
        };
        if speed.is_nan() || speed > NEAR_ZERO_RATIO * max_speed {
            continue;
        }
        found.push(c);
        // Near c, |C'|^2 ~ speed^2 + bend^2 (u - c)^2: the integrand has
        // complex singularities at distance delta = speed / bend. When delta is
        // below what depth-limited bisection resolves, grade breakpoints
        // geometrically away from c. Below 1e-7 of the span, the missed
        // O(speed * delta) length is far under the quadrature tolerance.
        let delta = speed / bend;
        if delta.is_finite() && delta >= 1e-7 * width {
            let mut step = delta;
            while step < width / 8. {
                found.extend([c - step, c + step]);
                step *= 4.;
            }
        }
    }
    found.retain(|&u| a < u && u < b);
    found.sort_by(f64::total_cmp);
    found.dedup();
    Ok(found)
}

/// Illinois regula falsi on g = C'.C'' with a sign-changing bracket. Near a
/// cusp g is linear in (t - c), so this converges to the last few ulps.
fn root(
    curve: &CurveGeometry,
    [mut lo, mut hi]: [f64; 2],
    [mut g_lo, mut g_hi]: [f64; 2],
) -> Option<f64> {
    let mut side = 0;
    for _ in 0..ROOT_STEPS {
        if hi - lo <= 4. * f64::EPSILON * lo.abs().max(hi.abs()) {
            break;
        }
        let mut x = (lo * g_hi - hi * g_lo) / (g_hi - g_lo);
        if !(lo < x && x < hi) {
            x = lo + (hi - lo) / 2.;
            if !(lo < x && x < hi) {
                break;
            }
        }
        let (g, _, _) = probe(curve, x)?;
        if g == 0. {
            return Some(x);
        }
        if g < 0. {
            lo = x;
            g_lo = g;
            if side == -1 {
                g_hi /= 2.;
            }
            side = -1;
        } else {
            hi = x;
            g_hi = g;
            if side == 1 {
                g_lo /= 2.;
            }
            side = 1;
        }
    }
    let (_, s_lo, _) = probe(curve, lo)?;
    let (_, s_hi, _) = probe(curve, hi)?;
    Some(if s_lo <= s_hi { lo } else { hi })
}

mod speed_bound;

#[cfg(test)]
mod adversarial_tests;

#[cfg(test)]
mod tests {
    use super::super::{CurveGeometry, NurbsCurve, Point3};
    use super::*;
    use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

    /// Cubic Bezier of x = t^2, y = t^3 + eps*t with t = t0 + (t1 - t0) u,
    /// u in [0, 1]; eps = 0 is the semicubical parabola with a cusp at t = 0.
    fn semicubical(t0: f64, t1: f64, eps: f64) -> CurveGeometry {
        let l = t1 - t0;
        let x = [t0 * t0, 2. * t0 * l, l * l, 0.];
        let y = [
            t0 * t0 * t0 + eps * t0,
            3. * t0 * t0 * l + eps * l,
            3. * t0 * l * l,
            l * l * l,
        ];
        let bern = |a: [f64; 4]| {
            [
                a[0],
                a[0] + a[1] / 3.,
                a[0] + 2. * a[1] / 3. + a[2] / 3.,
                a[0] + a[1] + a[2] + a[3],
            ]
        };
        let (bx, by) = (bern(x), bern(y));
        CurveGeometry::nurbs(
            NurbsCurve::bezier((0..4).map(|i| [bx[i], by[i], 0.]).collect()).unwrap(),
        )
    }
    /// Closed-form arc length of (t^2, t^3) from 0 to |t|.
    fn semicubical_f(t: f64) -> f64 {
        ((4. + 9. * t * t).powf(1.5) - 8.) / 27.
    }
    fn semicubical_len(t0: f64, t1: f64) -> f64 {
        semicubical_f(t0.abs()) + semicubical_f(t1.abs())
    }
    fn rel(actual: Result<f64, String>, exact: f64) -> f64 {
        actual.map_or(f64::INFINITY, |v| (v - exact).abs() / exact)
    }
    /// Relative errors of the scalar value and the table total, both directions.
    fn errors(curve: &CurveGeometry, exact: f64) -> f64 {
        [curve.clone(), curve.reversed()]
            .iter()
            .flat_map(|g| {
                [
                    rel(g.length_value(&|| false), exact),
                    rel(g.length_table(&|| false).map(|t| t.total()), exact),
                ]
            })
            .fold(0., f64::max)
    }
    fn check_all(cases: Vec<(String, CurveGeometry, f64)>) {
        let measured: Vec<_> = cases
            .iter()
            .map(|(name, g, exact)| (name, errors(g, *exact)))
            .collect();
        for (name, e) in &measured {
            eprintln!("{name}: max relative error {e:.3e}");
        }
        for (name, e) in measured {
            assert!(e <= 1e-10, "{name}: {e:e}");
        }
    }

    #[test]
    fn cusp_and_fold_back_lengths_match_closed_forms() {
        let mut cases = Vec::new();
        for (t0, t1) in [(-1., 1.), (-0.7, 1.3), (-1.6, 0.4), (-0.31, 2.2)] {
            cases.push((
                format!("semicubical [{t0}, {t1}]"),
                semicubical(t0, t1, 0.),
                semicubical_len(t0, t1),
            ));
        }
        // The same cusp, rotated out of plane, scaled by 1000 and translated.
        let (c, s) = (0.6, 0.8);
        let moved = semicubical(-0.7, 1.3, 0.)
            .as_nurbs()
            .unwrap()
            .h
            .iter()
            .map(|h| [1e3 * h[0] + 5., 1e3 * c * h[1] - 7., 1e3 * s * h[1] + 11.])
            .collect();
        cases.push((
            "rotated scaled cusp".into(),
            CurveGeometry::nurbs(NurbsCurve::bezier(moved).unwrap()),
            1e3 * semicubical_len(-0.7, 1.3),
        ));
        // Quadratic that runs out along x and folds back: x'(t) = 2 - 3.4 t.
        let fold = CurveGeometry::nurbs(
            NurbsCurve::bezier(vec![[0.; 3], [1., 0., 0.], [0.3, 0., 0.]]).unwrap(),
        );
        let ts = 1. / 1.7;
        let xmax = 2. * ts * (1. - ts) + 0.3 * ts * ts;
        cases.push(("fold-back quadratic".into(), fold, 2. * xmax - 0.3));
        // Knot insertion keeps the locus; the cusp (u = 0.35) is inside a span.
        let multi = semicubical(-0.7, 1.3, 0.)
            .as_nurbs()
            .unwrap()
            .insert_knot(0.25)
            .unwrap()
            .insert_knot(0.6)
            .unwrap();
        cases.push((
            "three-span cubic, cusp inside a span".into(),
            CurveGeometry::nurbs(multi),
            semicubical_len(-0.7, 1.3),
        ));
        check_all(cases);
    }

    #[test]
    fn near_cusps_and_skewed_circles_match_independent_references() {
        // References: 30-point Gauss-Legendre on a mesh graded geometrically
        // (ratio 1.5) towards t = 0, summed with math.fsum in Python; the same
        // script reproduces the eps = 0 closed form to 1e-16.
        let mut cases = Vec::new();
        for (eps, reference) in [
            (1e-1, 3.554_688_975_005_082_5),
            (1e-2, 3.440_296_658_132_796_7),
            (1e-4, 3.429_180_596_854_614),
            (1e-8, 3.429_071_125_651_085_5),
        ] {
            cases.push((
                format!("near cusp eps {eps}"),
                semicubical(-0.7, 1.3, eps),
                reference,
            ));
        }
        // Moebius-reparameterized quarter circle: speed ratio up to rho^4.
        for rho in [0.02, 0.2, 5., 50.] {
            let r = 2.;
            let pts: Vec<Point3> = vec![[r, 0., 0.], [r, r, 0.], [0., r, 0.]];
            let weights = vec![1., FRAC_1_SQRT_2 * rho, rho * rho];
            let g = CurveGeometry::nurbs(
                NurbsCurve::new(2, pts, weights, vec![0., 0., 0., 1., 1., 1.]).unwrap(),
            );
            cases.push((format!("quarter circle rho {rho}"), g, r * FRAC_PI_2));
        }
        check_all(cases);
    }

    #[test]
    fn length_inverse_near_cusp_matches_closed_form() {
        let mut worst_all = 0_f64;
        for (t0, t1) in [(-0.7, 1.3), (-1.6, 0.4), (-0.31, 2.2)] {
            let g = semicubical(t0, t1, 0.);
            let exact = semicubical_len(t0, t1);
            let f0 = semicubical_f(t0.abs());
            let s_of = |u: f64| {
                let t = t0 + (t1 - t0) * u;
                if t < 0. {
                    f0 - semicubical_f(-t)
                } else {
                    f0 + semicubical_f(t)
                }
            };
            let table = g.length_table(&|| false).unwrap();
            let mut cursor = table.cursor(&g);
            let mut worst = 0_f64;
            for k in 1..128 {
                let s = table.total() * k as f64 / 128.;
                for u in [
                    table.parameter(&g, s, &|| false).unwrap(),
                    cursor.parameter(s, &|| false).unwrap(),
                ] {
                    worst = worst.max((s_of(u) - s).abs() / exact);
                }
            }
            // The cusp itself is a table boundary.
            let at_cusp = table.parameter(&g, f0, &|| false).unwrap();
            let cusp = -t0 / (t1 - t0);
            worst = worst.max((s_of(at_cusp) - f0).abs() / exact);
            assert!((at_cusp - cusp).abs() <= 1e-6, "{at_cusp} {cusp}");
            eprintln!("inverse [{t0}, {t1}]: max relative length error {worst:.3e}");
            worst_all = worst_all.max(worst);
        }
        assert!(worst_all <= 1e-10, "{worst_all:e}");
    }

    #[test]
    fn breakpoints_land_on_cusps_and_skip_smooth_spans() {
        for (t0, t1) in [(-0.7, 1.3), (-1.6, 0.4)] {
            let g = semicubical(t0, t1, 0.);
            let cusp = -t0 / (t1 - t0);
            let out = with_zero_speed_breaks(&g, vec![0., 1.], &|| false).unwrap();
            assert_eq!(out.len(), 3, "{out:?}");
            assert!((out[1] - cusp).abs() <= 1e-14, "{} {cusp}", out[1]);
            let rev = with_zero_speed_breaks(&g.reversed(), vec![0., 1.], &|| false).unwrap();
            assert!((rev[1] - (1. - cusp)).abs() <= 1e-14);
        }
        // A near cusp splits at its speed minimum (t = 0 within O(eps^2)) and
        // grades geometrically away from it, ratio 4; a shallow minimum
        // (S-curve, arcs, eps = 1) is left to the adaptive rule.
        let graded =
            with_zero_speed_breaks(&semicubical(-0.7, 1.3, 1e-4), vec![0., 1.], &|| false).unwrap();
        assert!(graded.len() > 3 && graded.is_sorted(), "{graded:?}");
        let c = graded
            .iter()
            .copied()
            .min_by(|a, b| (a - 0.35).abs().total_cmp(&(b - 0.35).abs()))
            .unwrap();
        assert!((c - 0.35).abs() < 1e-7, "{c}");
        let next = graded[graded.partition_point(|&u| u <= c)] - c;
        let after = graded[graded.partition_point(|&u| u <= c) + 1] - c;
        assert!((after / next - 4.).abs() < 1e-9, "{next} {after}");
        let s_curve = CurveGeometry::nurbs(
            NurbsCurve::bezier(vec![[0.; 3], [1., 1., 0.], [2., -1., 0.], [3., 0., 0.]]).unwrap(),
        );
        let arc = CurveGeometry::arc([0.; 3], [3., 0., 0.], [0., 3., 0.], 0., 5.).unwrap();
        for g in [s_curve, arc, semicubical(-0.7, 1.3, 1.)] {
            let breaks = g.breaks();
            assert_eq!(
                with_zero_speed_breaks(&g, breaks.clone(), &|| false).unwrap(),
                breaks
            );
        }
        assert_eq!(
            with_zero_speed_breaks(&semicubical(-0.7, 1.3, 0.), vec![0., 1.], &|| true)
                .unwrap_err(),
            "計算を停止しました。"
        );
    }
}
