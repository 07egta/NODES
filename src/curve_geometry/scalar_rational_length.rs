//! Bounded embedded 7/15 Gauss–Kronrod integration for scalar arc length.
//! The legacy table and length-to-parameter inverse remain intact.
use super::{CurveGeometry, NurbsCurve, Point3, R, dot, norm, stopped, sub};

const TRIAL_WORK: usize = 6000;
const MAX_TRIAL_SPANS: usize = 128;
const RULE: [(f64, f64, f64); 8] = [
    (0., 0.209_482_141_084_727_83, 0.417_959_183_673_469_4),
    (0.207_784_955_007_898_47, 0.204_432_940_075_298_9, 0.),
    (
        0.405_845_151_377_397_2,
        0.190_350_578_064_785_4,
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
    (0.991_455_371_120_812_6, 0.022_935_322_010_529_22, 0.),
];

// Conservative dispatch, not an error certificate. Leave difficult clocks,
// weights, cusps, trims and high-curvature control nets to the legacy solver.
fn eligible(curve: &CurveGeometry, n: &NurbsCurve) -> bool {
    let p = n.degree;
    let count = n.h.len();
    if !(2..=3).contains(&p)
        || n.periodic
        || n.domain() != [0., 1.]
        || !(curve.interval == [0., 1.] || curve.interval == [1., 0.])
        || count > MAX_TRIAL_SPANS + p
        || n.knots[..p].iter().any(|&k| k != 0.)
        || n.knots[count..].iter().any(|&k| k != 1.)
        || n.h.iter().all(|h| h[3] == 1.)
        || n.h.iter().any(|h| {
            !(0.5..=1.).contains(&h[3])
                || h[..3]
                    .iter()
                    .any(|v| !(v / h[3]).is_finite() || (v / h[3]).abs() > 1e6)
        })
    {
        return false;
    }

    let point = |h: [f64; 4]| -> Point3 { [h[0] / h[3], h[1] / h[3], h[2] / h[3]] };
    for i in p..count {
        let width = n.knots[i + 1] - n.knots[i];
        if width == 0. {
            continue;
        }
        if width < 1. / 4096. {
            return false;
        }
        let mut directions = [[0.; 3]; 3];
        let mut min_edge = f64::INFINITY;
        let mut max_edge = 0_f64;
        let mut coord_scale = 1_f64;
        for (j, pair) in n.h[i - p..=i].windows(2).enumerate() {
            let a = point(pair[0]);
            let b = point(pair[1]);
            coord_scale = a
                .into_iter()
                .chain(b)
                .fold(coord_scale, |m, v| m.max(v.abs()));
            let edge = sub(b, a);
            let len = norm(edge);
            if !len.is_finite() || len <= 0. {
                return false;
            }
            min_edge = min_edge.min(len);
            max_edge = max_edge.max(len);
            directions[j] = edge.map(|v| v / len);
        }
        if max_edge > 8. * min_edge || min_edge < 1e-5 * coord_scale {
            return false;
        }
        for (j, &a) in directions[..p].iter().enumerate() {
            if directions[..j]
                .iter()
                .any(|&b| dot(a, b) < -64. * f64::EPSILON)
            {
                return false;
            }
        }
    }
    true
}

fn speed(curve: &CurveGeometry, t: f64, work: &mut usize) -> Option<f64> {
    *work += 1;
    let v = norm(curve.derivatives(t).ok()?[1]);
    v.is_finite().then_some(v)
}

fn embedded(curve: &CurveGeometry, a: f64, b: f64, work: &mut usize) -> Option<(f64, f64)> {
    if *work > TRIAL_WORK - 15 {
        return None;
    }
    let mid = (a + b) / 2.;
    let half = (b - a) / 2.;
    if !(a < mid && mid < b) {
        return None;
    }
    let center = speed(curve, mid, work)?;
    let mut kronrod = RULE[0].1 * center;
    let mut gauss = RULE[0].2 * center;
    for &(x, k, g) in &RULE[1..] {
        let pair = speed(curve, mid - half * x, work)? + speed(curve, mid + half * x, work)?;
        kronrod += k * pair;
        gauss += g * pair;
    }
    let k = kronrod * half;
    let g = gauss * half;
    (k.is_finite() && g.is_finite()).then_some((k, g))
}

fn integrate(
    curve: &CurveGeometry,
    a: f64,
    b: f64,
    depth: usize,
    cancel: &dyn Fn() -> bool,
    work: &mut usize,
) -> R<Option<f64>> {
    stopped(cancel)?;
    let Some((k, g)) = embedded(curve, a, b, work) else {
        return Ok(None);
    };
    // A quarter of the legacy mixed tolerance; this is still an estimator,
    // not a rigorous bound.
    if (k - g).abs() <= 0.25 * (1e-9 * (b - a) + 1e-9 * k) {
        return Ok(Some(k));
    }
    if depth == 12 {
        return Ok(None);
    }
    let mid = (a + b) / 2.;
    let Some(left) = integrate(curve, a, mid, depth + 1, cancel, work)? else {
        return Ok(None);
    };
    let Some(right) = integrate(curve, mid, b, depth + 1, cancel, work)? else {
        return Ok(None);
    };
    let sum = left + right;
    Ok(sum.is_finite().then_some(sum))
}

pub(super) fn try_length(
    curve: &CurveGeometry,
    cancel: &dyn Fn() -> bool,
    work: &mut usize,
) -> R<Option<f64>> {
    let Some(n) = curve.as_nurbs() else {
        return Ok(None);
    };
    if !eligible(curve, n) {
        return Ok(None);
    }
    stopped(cancel)?;
    let mut total = 0.;
    for span in curve.breaks().windows(2) {
        let Some(len) = integrate(curve, span[0], span[1], 0, cancel, work)? else {
            stopped(cancel)?;
            return Ok(None);
        };
        total += len;
    }
    stopped(cancel)?;
    if !total.is_finite()
        || CurveGeometry::below_clamped_endpoint_chord(n, curve.interval, total)
        || CurveGeometry::below_weighted_quadratic_two_chords(n, curve.interval, total)
        || curve.above_quadratic_polygon_bound(total)
    {
        return Ok(None);
    }
    Ok(Some(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, f64::consts::PI, hint::black_box, time::Instant};

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= 1e-9 * (1. + expected.abs()),
            "{actual:.16} != {expected:.16}"
        );
    }

    // Count calls using the actual old Gauss evaluator and baseline rule.
    fn legacy_count(curve: &CurveGeometry) -> (f64, usize) {
        fn refine(
            c: &CurveGeometry,
            a: f64,
            b: f64,
            whole: f64,
            depth: usize,
            work: &mut usize,
        ) -> f64 {
            let mid = (a + b) / 2.;
            let left = c.gauss(a, mid, work).unwrap();
            let right = c.gauss(mid, b, work).unwrap();
            let sum = left + right;
            if (sum - whole).abs() <= 1e-9 * (b - a) + 1e-9 * sum {
                sum
            } else {
                assert!(depth < 12);
                refine(c, a, mid, left, depth + 1, work) + refine(c, mid, b, right, depth + 1, work)
            }
        }
        let mut work = 0;
        let mut total = 0.;
        for w in curve.breaks().windows(2) {
            let whole = curve.gauss(w[0], w[1], &mut work).unwrap();
            total += refine(curve, w[0], w[1], whole, 0, &mut work);
        }
        (total, work)
    }

    fn arc(x: f64, y: f64, sweep: f64) -> CurveGeometry {
        CurveGeometry::arc([0.; 3], [x, 0., 0.], [0., y, 0.], 0., sweep).unwrap()
    }

    fn cubic() -> CurveGeometry {
        CurveGeometry::nurbs(
            NurbsCurve::new(
                3,
                vec![[0., 0., 0.], [1., 0., 0.], [2., 1., 0.], [3., 2., 1.]],
                vec![0.8, 1., 0.9, 0.7],
                vec![0., 0., 0., 0., 1., 1., 1., 1.],
            )
            .unwrap(),
        )
    }

    #[test]
    fn nested_rule_reduces_evaluations_against_analytic_and_independent_oracles() {
        // Cubic reference: rational Bernstein quotient derivative integrated
        // independently with 60-digit arithmetic.
        for (curve, expected) in [
            (arc(3., 3., PI / 2.), 3. * PI / 2.),
            (arc(3., 3., PI), 3. * PI),
            (cubic(), 3.910_109_130_271_740_7),
        ] {
            for g in [curve.clone(), curve.reversed()] {
                let (legacy, before) = legacy_count(&g);
                let mut after = 0;
                let trial = try_length(&g, &|| false, &mut after).unwrap().unwrap();
                close(legacy, expected);
                close(trial, expected);
                close(g.length_table(&|| false).unwrap().total(), legacy);
                close(g.length_value(&|| false).unwrap(), trial);
                assert!(after < before, "{after} >= {before}");
                eprintln!("legacy {before}, embedded {after}, length {trial:.16}");
            }
        }
    }

    #[test]
    fn extreme_curvature_weights_and_noncanonical_clocks_fall_back() {
        let ellipse = arc(1000., 1., PI / 2.);
        let line = CurveGeometry::nurbs(
            NurbsCurve::polyline(vec![[0.; 3], [3., 4., 12.]], false).unwrap(),
        );
        // Independent complete elliptic integral E(1-1e-6).
        close(
            ellipse.length_value(&|| false).unwrap(),
            1000.003_897_026_172,
        );
        close(line.length_value(&|| false).unwrap(), 13.);
        let trimmed = cubic().subcurve(0.25, 0.75).unwrap();
        let shifted = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
                vec![1., 0.5_f64.sqrt(), 1.],
                vec![2., 2., 2., 4., 4., 4.],
            )
            .unwrap(),
        );
        for curve in [ellipse, line, trimmed, shifted] {
            for g in [curve.clone(), curve.reversed()] {
                let mut work = 0;
                assert_eq!(try_length(&g, &|| false, &mut work).unwrap(), None);
                assert_eq!(work, 0);
                assert_eq!(
                    g.length_value(&|| false),
                    g.length_table(&|| false).map(|t| t.total())
                );
            }
        }
        let weighted = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0.; 3], [12., 0., 0.], [0.; 3]],
                vec![2_f64.powi(-38), 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
            )
            .unwrap(),
        );
        for g in [weighted.clone(), weighted.reversed()] {
            let mut work = 0;
            assert_eq!(try_length(&g, &|| false, &mut work).unwrap(), None);
            assert_eq!(work, 0);
        }
    }

    #[test]
    fn trial_honors_cancellation_and_work_bound() {
        let g = cubic();
        let checks = Cell::new(0);
        let err = try_length(
            &g,
            &|| {
                checks.set(checks.get() + 1);
                checks.get() >= 2
            },
            &mut 0,
        )
        .unwrap_err();
        assert_eq!(err, "計算を停止しました。");
        assert_eq!(
            g.length_value(&|| true).unwrap_err(),
            "計算を停止しました。"
        );
        let mut work = TRIAL_WORK - 14;
        assert_eq!(try_length(&g, &|| false, &mut work).unwrap(), None);
        assert_eq!(work, TRIAL_WORK - 14);
    }

    #[test]
    #[ignore = "release timing benchmark; run explicitly"]
    fn benchmark_scalar_rational_length_vs_table() {
        let curves = [arc(3., 3., PI / 2.), arc(3., 3., PI), cubic()];
        for curve in &curves {
            let before = Instant::now();
            for _ in 0..2000 {
                black_box(black_box(curve).length_table(&|| false).unwrap().total());
            }
            let legacy = before.elapsed();
            let before = Instant::now();
            for _ in 0..2000 {
                black_box(black_box(curve).length_value(&|| false).unwrap());
            }
            eprintln!("legacy {legacy:?}; scalar {:?}", before.elapsed());
        }
    }
}
