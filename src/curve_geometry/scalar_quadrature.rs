//! Scalar arc length only: an embedded 7/15 Gauss-Kronrod rule on
//! conservatively screened ordinary NURBS spans. The inverse table, its
//! five-point rule, and the directed quadratic certificate are unchanged.
use super::{CurveGeometry, MAX_QUAD_WORK, NurbsCurve, R, dot, norm, scale, stopped, sub, xyz};

const FAST_BUDGET: usize = MAX_QUAD_WORK / 4;
const FAST_DEPTH: usize = 8;

// Positive abscissa, Kronrod weight, embedded Gauss weight (zero if absent).
// Center weights are separate. All nodes are strictly interior to the panel.
const PAIRS: [(f64, f64, f64); 7] = [
    (0.207_784_955_007_898_47, 0.204_432_940_075_298_89, 0.),
    (
        0.405_845_151_377_397_2,
        0.190_350_578_064_785_42,
        0.381_830_050_505_118_9,
    ),
    (0.586_087_235_467_691_1, 0.169_004_726_639_267_9, 0.),
    (
        0.741_531_185_599_394_5,
        0.140_653_259_715_525_92,
        0.279_705_391_489_276_64,
    ),
    (0.864_864_423_359_769_1, 0.104_790_010_322_250_18, 0.),
    (
        0.949_107_912_342_758_5,
        0.063_092_092_629_978_55,
        0.129_484_966_168_869_7,
    ),
    (0.991_455_371_120_812_6, 0.022_935_322_010_529_224, 0.),
];

// Do not use an embedded error estimate alone on a potentially stationary
// span. Screen local control polygons for forward progress, modest edge
// lengths, and cancellation from large coordinate offsets. This is a
// selection heuristic, not a certified bound on the integration error.
fn ordinary_span(n: &NurbsCurve, span: usize) -> bool {
    let controls = &n.h[span - n.degree..=span];
    let point = |i: usize| xyz(controls[i]).map(|x| x / controls[i][3]);
    let first = point(0);
    let chord = sub(point(n.degree), first);
    let length = norm(chord);
    if !(1e-100..=1e100).contains(&length) {
        return false;
    }
    let direction = scale(chord, 1. / length);
    let mut previous = first;
    for i in 1..=n.degree {
        let next = point(i);
        let edge = sub(next, previous);
        if norm(previous).max(norm(next)) > 1e4 * length
            || norm(edge) > 2. * length
            || dot(edge, direction) < length / (16. * n.degree as f64)
        {
            return false;
        }
        previous = next;
    }
    true
}

impl CurveGeometry {
    pub(super) fn try_scalar_quadrature(
        &self,
        cancel: &dyn Fn() -> bool,
        work: &mut usize,
    ) -> R<Option<f64>> {
        let Some(n) = self.as_nurbs() else {
            return Ok(None);
        };
        // Leave linear exact geometry, extreme weights, non-normalized native
        // clocks, trims, periodic curves and higher degree to the old path.
        if !(2..=3).contains(&n.degree)
            || n.periodic
            || n.domain() != [0., 1.]
            || (self.interval != [0., 1.] && self.interval != [1., 0.])
            || n.knots[..=n.degree].iter().any(|&k| k != 0.)
            || n.knots[n.h.len()..].iter().any(|&k| k != 1.)
            || n.h.iter().any(|h| {
                !(0.5..=1.).contains(&h[3]) || h.iter().any(|x| !x.is_finite())
            })
        {
            return Ok(None);
        }
        stopped(cancel)?;
        for i in n.degree..n.h.len() {
            stopped(cancel)?;
            let width = n.knots[i + 1] - n.knots[i];
            if width != 0. && (width < 1e-5 || !ordinary_span(n, i)) {
                return Ok(None);
            }
        }

        let mut total = 0.;
        for span in self.breaks().windows(2) {
            let Some(length) = integrate(self, span[0], span[1], 0, work, cancel)? else {
                return Ok(None);
            };
            total += length;
            if !total.is_finite() {
                return Ok(None);
            }
        }
        stopped(cancel)?;
        // The existing contradiction witnesses remain authoritative. On any
        // contradiction, defer to the legacy path and its existing error.
        if Self::below_clamped_endpoint_chord(n, self.interval, total)
            || Self::below_weighted_quadratic_two_chords(n, self.interval, total)
            || self.above_quadratic_polygon_bound(total)
        {
            return Ok(None);
        }
        Ok(Some(total))
    }
}

fn panel(curve: &CurveGeometry, a: f64, b: f64, work: &mut usize) -> Option<(f64, f64)> {
    let mid = (a + b) / 2.;
    let half = (b - a) / 2.;
    let mut sample = |t: f64| {
        if !(a < t && t < b) {
            return None;
        }
        *work += 1;
        let speed = norm(curve.derivatives(t).ok()?[1]);
        speed.is_finite().then_some(speed)
    };
    let center = sample(mid)?;
    let mut minimum = center;
    let mut maximum = center;
    let mut gauss = center * 0.417_959_183_673_469_4;
    let mut kronrod = center * 0.209_482_141_084_727_82;
    for (x, wk, wg) in PAIRS {
        let left = sample(mid - half * x)?;
        let right = sample(mid + half * x)?;
        minimum = minimum.min(left).min(right);
        maximum = maximum.max(left).max(right);
        kronrod += wk * left + wk * right;
        gauss += wg * left + wg * right;
    }
    gauss *= half;
    kronrod *= half;
    // A large sampled speed range is a reason to stop the optional fast
    // attempt, not to claim convergence or spend the entire legacy budget.
    (minimum > 0. && maximum / minimum <= 4. && gauss.is_finite() && kronrod.is_finite())
        .then_some((gauss, kronrod))
}

fn integrate(
    curve: &CurveGeometry,
    a: f64,
    b: f64,
    depth: usize,
    work: &mut usize,
    cancel: &dyn Fn() -> bool,
) -> R<Option<f64>> {
    stopped(cancel)?;
    if *work > FAST_BUDGET - 15 {
        return Ok(None);
    }
    let Some((gauss, kronrod)) = panel(curve, a, b, work) else {
        return Ok(None);
    };
    // Use half the legacy absolute + relative tolerance as a safety margin.
    // Unlike two disjoint five-point rules, all Gauss samples are reused.
    if (kronrod - gauss).abs() <= 0.5 * (1e-9 * (b - a) + 1e-9 * kronrod) {
        return Ok(Some(kronrod));
    }
    let mid = (a + b) / 2.;
    if depth == FAST_DEPTH || !(a < mid && mid < b) {
        return Ok(None);
    }
    let Some(left) = integrate(curve, a, mid, depth + 1, work, cancel)? else {
        return Ok(None);
    };
    let Some(right) = integrate(curve, mid, b, depth + 1, work, cancel)? else {
        return Ok(None);
    };
    let length = left + right;
    Ok(length.is_finite().then_some(length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        f64::consts::{FRAC_PI_2, TAU},
        hint::black_box,
        time::Instant,
    };

    fn fixtures() -> Vec<(&'static str, CurveGeometry, f64, bool)> {
        vec![
            (
                "line",
                CurveGeometry::nurbs(
                    NurbsCurve::polyline(vec![[0.; 3], [3., 4., 0.]], false).unwrap(),
                ),
                5.,
                false,
            ),
            (
                "quarter circle",
                CurveGeometry::arc(
                    [0.; 3],
                    [4., 0., 0.],
                    [0., 4., 0.],
                    0.,
                    FRAC_PI_2,
                )
                .unwrap(),
                4. * FRAC_PI_2,
                true,
            ),
            (
                "circle with repeated knots",
                CurveGeometry::circle([0.; 3], [0., 0., 1.], 4.).unwrap(),
                4. * TAU,
                true,
            ),
            (
                "rational cubic",
                CurveGeometry::nurbs(
                    NurbsCurve::new(
                        3,
                        vec![[0.; 3], [1., 1., 0.], [2., -0.5, 0.], [3., 1., 0.]],
                        vec![1., 0.8, 1.2, 1.],
                        vec![0., 0., 0., 0., 1., 1., 1., 1.],
                    )
                    .unwrap(),
                ),
                3.406_868_496_716_087,
                true,
            ),
            (
                "nonuniform rational cubic",
                CurveGeometry::nurbs(
                    NurbsCurve::new(
                        3,
                        vec![
                            [0.; 3],
                            [1., 0.3, 0.],
                            [2., -0.2, 0.],
                            [3., 0.6, 0.],
                            [4., 0.1, 0.],
                            [5., 0.9, 0.],
                        ],
                        vec![1., 0.9, 1.1, 0.8, 1.2, 1.],
                        vec![0., 0., 0., 0., 0.3, 0.7, 1., 1., 1., 1.],
                    )
                    .unwrap(),
                ),
                5.235_169_313_427_547,
                true,
            ),
            (
                "near stationary high curvature",
                CurveGeometry::nurbs(
                    NurbsCurve::bezier(vec![[0.; 3], [0., 1000., 0.], [0.001, 0., 0.]])
                        .unwrap(),
                ),
                1000.000_000_004_050_4,
                false,
            ),
        ]
    }

    fn legacy_work(curve: &CurveGeometry, leaves: usize) -> usize {
        if curve.as_nurbs().is_some_and(|n| n.degree() == 1) {
            0
        } else {
            // Every accepted refinement produces two leaves. The binary
            // refinement forest has leaves - roots internal visits, each
            // with two five-point evaluations, plus one rule per root.
            10 * leaves - 5 * (curve.breaks().len() - 1)
        }
    }

    #[test]
    fn scalar_quadrature_oracles_and_work() {
        for (name, curve, expected, fast) in fixtures() {
            for g in [curve.clone(), curve.reversed()] {
                let table = g.length_table(&|| false).unwrap();
                let old = table.total();
                let mut work = 0;
                let candidate = g.try_scalar_quadrature(&|| false, &mut work).unwrap();
                let new = g.length_value(&|| false).unwrap();
                let tolerance = 2e-9 * (1. + expected);
                assert!((old - expected).abs() <= tolerance, "{name}: {old}");
                assert!((new - expected).abs() <= tolerance, "{name}: {new}");
                if fast {
                    assert_eq!(candidate, Some(new), "{name}");
                    assert!(
                        work < legacy_work(&g, table.leaves.len()),
                        "{name}: {work} vs {}",
                        legacy_work(&g, table.leaves.len())
                    );
                } else {
                    assert_eq!(candidate, None, "{name}");
                    assert_eq!(work, 0, "{name}");
                    assert_eq!(new, old, "{name}");
                }
                eprintln!(
                    "{name}: legacy={} fast={work} old_error={:.3e} new_error={:.3e}",
                    legacy_work(&g, table.leaves.len()),
                    (old - expected).abs(),
                    (new - expected).abs()
                );
            }
        }
    }

    #[test]
    fn scalar_quadrature_leaves_risky_domains_and_weights_to_legacy() {
        let strong = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0.; 3], [1., 2., 0.], [2., 0., 0.]],
                vec![1e-12, 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap(),
        );
        let short = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0.; 3], [1., 2., 0.], [2., 0., 0.]],
                vec![1.; 3],
                vec![0., 0., 0., 1e-12, 1e-12, 1e-12],
            )
            .unwrap(),
        );
        let trim = fixtures()[1].1.subcurve(0.2, 0.8).unwrap();
        for curve in [strong, short, trim] {
            let mut work = 0;
            assert_eq!(
                curve.try_scalar_quadrature(&|| false, &mut work).unwrap(),
                None
            );
            assert_eq!(work, 0);
        }
    }

    #[test]
    fn scalar_quadrature_cancellation_and_budget() {
        let curve = fixtures()[1].1.clone();
        assert!(curve.length_value(&|| true).is_err());
        let calls = Cell::new(0);
        assert!(
            curve
                .length_value(&|| {
                    calls.set(calls.get() + 1);
                    calls.get() >= 4
                })
                .is_err()
        );
        let mut work = FAST_BUDGET;
        assert_eq!(
            curve.try_scalar_quadrature(&|| false, &mut work).unwrap(),
            None
        );
        assert_eq!(work, FAST_BUDGET);
    }

    #[test]
    #[ignore = "informational wall-clock benchmark; run single-threaded in release mode"]
    fn scalar_quadrature_wall_clock() {
        const REPEATS: u32 = 2000;
        for (name, curve, _, _) in fixtures() {
            let table = curve.length_table(&|| false).unwrap();
            let mut work = 0;
            let candidate = curve.try_scalar_quadrature(&|| false, &mut work).unwrap();
            let old_start = Instant::now();
            for _ in 0..REPEATS {
                black_box(black_box(&curve).length_table(&|| false).unwrap().total());
            }
            let old_time = old_start.elapsed();
            let new_start = Instant::now();
            for _ in 0..REPEATS {
                black_box(black_box(&curve).length_value(&|| false).unwrap());
            }
            let new_time = new_start.elapsed();
            let old_count = legacy_work(&curve, table.leaves.len());
            let new_count = work + if candidate.is_none() { old_count } else { 0 };
            eprintln!(
                "{name}: evals {old_count}->{new_count}; ns/op {:.1}->{:.1}",
                old_time.as_secs_f64() * 1e9 / f64::from(REPEATS),
                new_time.as_secs_f64() * 1e9 / f64::from(REPEATS)
            );
        }
    }
}
