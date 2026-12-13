//! Adversarial arc-length checks against independent references: random
//! rational NURBS, polynomial curves with up to six cusps (one span and many),
//! clustered cusps, a cusp beside a loop, and scales from 1e-9 to 1e9.
use super::super::{CurveGeometry, NurbsCurve, Point3};
use super::{speed_bound::speed_stays_above, with_zero_speed_breaks, zero_speed_breaks};
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
}

/// Gauss-Legendre nodes and weights on [-1, 1] (Newton on P_n).
fn gauss_legendre(n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let mut x = (std::f64::consts::PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
            loop {
                let (mut p0, mut p1) = (1., x);
                for k in 2..=n {
                    (p0, p1) = (
                        p1,
                        ((2 * k - 1) as f64 * x * p1 - (k - 1) as f64 * p0) / k as f64,
                    );
                }
                let dp = n as f64 * (x * p1 - p0) / (x * x - 1.);
                let dx = p1 / dp;
                x -= dx;
                if dx.abs() <= 1e-15 {
                    return (x, 2. / ((1. - x * x) * dp * dp));
                }
            }
        })
        .collect()
}

/// Adaptive 20-point Gauss-Legendre with an absolute target `tol` over [a, b].
/// The relative floor keeps rounding noise from forcing endless bisection.
fn integrate(f: &dyn Fn(f64) -> f64, a: f64, b: f64, tol: f64) -> f64 {
    let gl = gauss_legendre(20);
    let rule = |a: f64, b: f64| {
        let (m, h) = ((a + b) / 2., (b - a) / 2.);
        h * gl.iter().map(|(x, w)| w * f(m + h * x)).sum::<f64>()
    };
    let mut total = 0.;
    let mut stack = vec![(a, b, rule(a, b), 0)];
    while let Some((lo, hi, whole, depth)) = stack.pop() {
        let m = (lo + hi) / 2.;
        let (l, r) = (rule(lo, m), rule(m, hi));
        let local = (tol * (hi - lo) / (b - a)).max(1e-14 * (l + r).abs());
        if (l + r - whole).abs() <= local || depth == 40 {
            total += l + r;
        } else {
            stack.extend([(lo, m, l, depth + 1), (m, hi, r, depth + 1)]);
        }
    }
    total
}

/// Length from the curve's own derivatives (the quadrature is under test, not
/// the evaluator), split at every knot and at `cuts`, to 1e-14 relative.
fn curve_reference(g: &CurveGeometry, cuts: &[f64]) -> f64 {
    let speed = |u: f64| {
        let d = g.derivatives(u).unwrap()[1];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    let mut breaks = g.breaks();
    breaks.extend(cuts.iter().filter(|&&u| 0. < u && u < 1.));
    breaks.sort_by(f64::total_cmp);
    breaks.dedup();
    let piece = |tol: f64| -> f64 {
        breaks
            .windows(2)
            .map(|w| integrate(&speed, w[0], w[1], tol * (w[1] - w[0])))
            .sum()
    };
    let coarse = piece(1e-6);
    piece(1e-14 * coarse)
}

/// Bezier control points of the polynomial curve sum_i c_i t^i, t in [-1, 1].
fn monomial_bezier(c: &[[f64; 3]]) -> Vec<Point3> {
    let n = c.len() - 1;
    let binom = |n: usize, k: usize| (0..k).fold(1., |a, i| a * (n - i) as f64 / (i + 1) as f64);
    // Taylor shift to u in [0, 1] with t = 2u - 1, then monomial -> Bernstein.
    let mut a = vec![[0.; 3]; n + 1];
    for (i, ci) in c.iter().enumerate() {
        for (j, aj) in a.iter_mut().enumerate().take(i + 1) {
            let f = binom(i, j) * (-1_f64).powi((i - j) as i32) * 2_f64.powi(j as i32);
            for d in 0..3 {
                aj[d] += ci[d] * f;
            }
        }
    }
    (0..=n)
        .map(|k| {
            let mut b = [0.; 3];
            for (j, aj) in a.iter().enumerate().take(k + 1) {
                for d in 0..3 {
                    b[d] += aj[d] * binom(k, j) / binom(n, j);
                }
            }
            b
        })
        .collect()
}

/// Curve with C'(t) = s q(t) (1, t, t^2) on t in [-1, 1]: every real root of q
/// is a cusp (the direction flips). The exact length integrates the analytic
/// speed |s q(t)| sqrt(1 + t^2 + t^4), split at `cuts` (t values).
fn polynomial_curve(q: &[f64], cuts: &[f64], s: f64) -> (CurveGeometry, f64) {
    let mut c = vec![[0.; 3]; q.len() + 3];
    for (i, qi) in q.iter().enumerate() {
        for d in 0..3 {
            c[i + d + 1][d] += s * qi / (i + d + 1) as f64;
        }
    }
    let g = CurveGeometry::nurbs(NurbsCurve::bezier(monomial_bezier(&c)).unwrap());
    let speed = |t: f64| {
        let qt = q.iter().rev().fold(0., |acc, qi| acc * t + qi);
        (s * qt).abs() * (1. + t * t + t.powi(4)).sqrt()
    };
    let mut t = vec![-1., 1.];
    t.extend(cuts.iter().filter(|&&x| -1. < x && x < 1.));
    t.sort_by(f64::total_cmp);
    let coarse: f64 = t
        .windows(2)
        .map(|w| integrate(&speed, w[0], w[1], 1e-6 * s))
        .sum();
    let exact = t
        .windows(2)
        .map(|w| integrate(&speed, w[0], w[1], 1e-15 * coarse * (w[1] - w[0])))
        .sum();
    (g, exact)
}

/// Monomial coefficients of prod (t - r), times `extra` (also monomial).
fn with_roots(roots: &[f64], extra: &[f64]) -> Vec<f64> {
    roots.iter().fold(extra.to_vec(), |q, &r| {
        let mut next = vec![0.; q.len() + 1];
        for (i, qi) in q.iter().enumerate() {
            next[i + 1] += qi;
            next[i] -= r * qi;
        }
        next
    })
}

/// Worst error of value and table, both directions, relative to max(exact, 1)
/// (the default absolute tolerance governs tiny curves).
fn worst(g: &CurveGeometry, exact: f64, label: &str) -> f64 {
    let mut out = 0_f64;
    for h in [g.clone(), g.reversed()] {
        for v in [
            h.length_value(&|| false),
            h.length_table(&|| false).map(|t| t.total()),
        ] {
            let v = v.unwrap_or_else(|e| panic!("{label}: {e}"));
            out = out.max((v - exact).abs() / exact.max(1.));
        }
    }
    out
}

fn assert_all(name: &str, cases: Vec<(String, CurveGeometry, f64)>) {
    let mut max = (0_f64, String::new());
    for (label, g, exact) in &cases {
        let e = worst(g, *exact, label);
        if e > max.0 {
            max = (e, label.clone());
        }
    }
    eprintln!(
        "{name}: {} curves, worst {:.3e} ({})",
        cases.len(),
        max.0,
        max.1
    );
    assert!(max.0 <= 1e-8, "{name}: {:e} at {}", max.0, max.1);
}

fn random_nurbs(rng: &mut Rng, degree: usize, scale: f64, wild: bool) -> CurveGeometry {
    let n = degree + 1 + (rng.f() * 7.) as usize;
    let pts = (0..n)
        .map(|_| [(); 3].map(|_| scale * rng.range(-1., 1.)))
        .collect();
    let weights = (0..n)
        .map(|_| {
            if wild {
                10_f64.powf(rng.range(-1.5, 1.5))
            } else {
                rng.range(0.3, 3.)
            }
        })
        .collect();
    let mut inner: Vec<f64> = (0..n - degree - 1).map(|_| rng.range(0.02, 0.98)).collect();
    inner.sort_by(f64::total_cmp);
    let mut knots = vec![0.; degree + 1];
    knots.extend(inner);
    knots.extend([1.; 1].repeat(degree + 1));
    CurveGeometry::nurbs(NurbsCurve::new(degree, pts, weights, knots).unwrap())
}

#[test]
fn random_rational_nurbs_match_strict_reference() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut cases = Vec::new();
    for i in 0..120 {
        let degree = 1 + i % 5;
        let wild = i % 3 == 2;
        let g = random_nurbs(&mut rng, degree, 1., wild);
        let exact = curve_reference(&g, &[]);
        cases.push((format!("#{i} degree {degree} wild {wild}"), g, exact));
    }
    assert_all("random rational", cases);
}

#[test]
fn many_cusps_on_one_and_many_spans() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut cases = Vec::new();
    for i in 0..120 {
        let k = 1 + i % 6;
        let mut roots: Vec<f64> = (0..k).map(|_| rng.range(-0.95, 0.95)).collect();
        roots.sort_by(f64::total_cmp);
        let (g, exact) = polynomial_curve(&with_roots(&roots, &[1.]), &roots, 1.);
        // Cusps strictly inside spans of a multi-span copy of the same locus.
        let mut n = g.as_nurbs().unwrap().clone();
        for _ in 0..3 {
            n = n.insert_knot(rng.range(0.05, 0.95)).unwrap();
        }
        cases.push((format!("{roots:?} split"), CurveGeometry::nurbs(n), exact));
        cases.push((format!("{roots:?}"), g, exact));
    }
    for e in (-9..=9).step_by(3) {
        let roots = [-0.6, -0.1, 0.33, 0.8];
        let s = 10_f64.powi(e);
        let (g, exact) = polynomial_curve(&with_roots(&roots, &[1.]), &roots, s);
        cases.push((format!("four cusps, scale 1e{e}"), g, exact));
    }
    assert_all("many cusps", cases);
}

/// A speed minimum and maximum inside one sampling cell leave no sign change of
/// C'.C'' at the cell ends; the cell must be refined to find the cusp.
#[test]
fn clustered_cusps_and_cusp_beside_loop() {
    let mut cases = Vec::new();
    let mut must_split = Vec::new();
    for gap in [1e-1, 3e-2, 1e-2, 3e-3, 1e-3, 1e-5, 1e-8] {
        for a in [0.1, -0.37, 0.61] {
            let roots = [a, a + gap];
            let (g, exact) = polynomial_curve(&with_roots(&roots, &[1.]), &roots, 1.);
            must_split.push((g.clone(), roots.to_vec(), gap));
            cases.push((format!("pair at {a}, gap {gap}"), g, exact));
            // A cusp beside a near-cusp: q = (t - a) ((t - b)^2 + 1e-6).
            let b = a + gap;
            let q = with_roots(&[a], &[b * b + 1e-6, -2. * b, 1.]);
            let (g, exact) = polynomial_curve(&q, &[a, b], 1.);
            must_split.push((g.clone(), vec![a], gap));
            cases.push((format!("cusp at {a}, near cusp at +{gap}"), g, exact));
        }
        // A knot just beside a cusp.
        let (g, exact) = polynomial_curve(&with_roots(&[0.3], &[1.]), &[0.3], 1.);
        for side in [-gap, gap] {
            let n = g.as_nurbs().unwrap().insert_knot(0.65 + side / 2.).unwrap();
            cases.push((
                format!("knot at cusp {side:+e}"),
                CurveGeometry::nurbs(n),
                exact,
            ));
        }
    }
    for (g, roots, gap) in must_split {
        let breaks = with_zero_speed_breaks(&g, g.breaks(), &|| false).unwrap();
        for r in roots {
            let u = (r + 1.) / 2.;
            let near = breaks
                .iter()
                .map(|b| (b - u).abs())
                .fold(f64::INFINITY, f64::min);
            // A sampling cell is ~1e-2 wide, so a miss is ~1e-2 off. Root
            // finding on C'.C'' for a cusp whose speed slope is ~1e-6 stops a
            // few 1e-9 away, which moves the length by ~1e-24. Cusps closer
            // than the finest sampling cell (~3e-4) need not be told apart; their
            // lengths are still checked below.
            assert!(gap < 1e-4 || near <= 1e-6, "cusp {u} gap {gap}: {breaks:?}");
        }
    }
    assert_all("clustered", cases);
}

#[test]
fn cancellation_is_honoured_at_every_stage() {
    let roots = [-0.5, 0., 0.02, 0.5];
    let (g, _) = polynomial_curve(&with_roots(&roots, &[1.]), &roots, 1.);
    let calls = std::cell::Cell::new(0_usize);
    g.length_table(&|| {
        calls.set(calls.get() + 1);
        false
    })
    .unwrap();
    let total = calls.get();
    // Every early stop point, then a spread over the rest of the run.
    let stops = (0..total.min(64)).chain((64..total).step_by((total / 200).max(1)));
    for stop_after in stops {
        calls.set(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() > stop_after
        };
        let result = g.length_table(&cancel).map(|t| t.total());
        assert_eq!(
            result,
            Err("計算を停止しました。".into()),
            "stop after {stop_after} of {total}"
        );
    }
}

/// Ordinary, rational, cusped and clustered curves of every degree, both
/// directions, some trimmed to an interval inside one span.
fn mixed_curves() -> Vec<CurveGeometry> {
    let mut rng = Rng(0x5eed_0fc0_de20_2600);
    let mut out = Vec::new();
    for i in 0..150 {
        let degree = 2 + i % 6;
        out.push(random_nurbs(&mut rng, degree, 10., i % 3 == 2));
    }
    for i in 0..60 {
        let k = 1 + i % 5;
        let mut roots: Vec<f64> = (0..k).map(|_| rng.range(-0.95, 0.95)).collect();
        roots.sort_by(f64::total_cmp);
        let (g, _) = polynomial_curve(&with_roots(&roots, &[1.]), &roots, 1.);
        let n = g
            .as_nurbs()
            .unwrap()
            .insert_knot(rng.range(0.1, 0.9))
            .unwrap();
        out.extend([g, CurveGeometry::nurbs(n)]);
    }
    for gap in [1e-1, 1e-2, 1e-3, 1e-5] {
        let b = 0.2 + gap;
        let q = with_roots(&[0.2], &[b * b + 1e-6, -2. * b, 1.]);
        out.push(polynomial_curve(&q, &[0.2, b], 1.).0);
        let roots = [0.2, b];
        out.push(polynomial_curve(&with_roots(&roots, &[1.]), &roots, 1.).0);
    }
    // A double interior knot (C' continuous) and a full-multiplicity one.
    let pts: Vec<Point3> = (0..7).map(|i| [i as f64, (i % 2) as f64, 0.]).collect();
    for knots in [
        vec![0., 0., 0., 0., 0.5, 0.5, 0.7, 1., 1., 1., 1.],
        vec![0., 0., 0., 0., 0.5, 0.5, 0.5, 1., 1., 1., 1.],
    ] {
        out.push(CurveGeometry::nurbs(
            NurbsCurve::new(3, pts.clone(), vec![1.; 7], knots).unwrap(),
        ));
    }
    let trimmed: Vec<_> = out
        .iter()
        .step_by(7)
        .filter_map(|g| CurveGeometry::nurbs_on_interval(g.as_nurbs()?.clone(), [0.31, 0.64]).ok())
        .collect();
    out.extend(trimmed);
    let reversed: Vec<_> = out.iter().map(CurveGeometry::reversed).collect();
    out.extend(reversed);
    out
}

/// The certified skip only drops spans on which the sampling search provably
/// accepts nothing, so the breakpoints must be exactly the same.
#[test]
fn certified_skip_reproduces_sampling_search() {
    let (mut skipped, mut spans) = (0, 0);
    for (i, g) in mixed_curves().iter().enumerate() {
        let fast = zero_speed_breaks(g, g.breaks(), &|| false, true).unwrap();
        let slow = zero_speed_breaks(g, g.breaks(), &|| false, false).unwrap();
        assert_eq!(fast, slow, "curve {i}");
        let n = g.as_nurbs().unwrap();
        let [ia, ib] = g.interval;
        for w in g.breaks().windows(2) {
            let (t0, t1) = (g.native(w[0]).unwrap(), g.native(w[1]).unwrap());
            let (lo, hi) = (t0.min(t1), t0.max(t1));
            let speed = |u: f64| super::probe(g, u).unwrap().1;
            let ends = [speed(w[0]), speed(w[1])];
            spans += 1;
            if speed_stays_above(n, lo, hi, (ib - ia).abs() / (hi - lo), ends, 1. / 16.) {
                skipped += 1;
            }
        }
    }
    eprintln!("certified {skipped} of {spans} spans");
    assert!(4 * skipped >= spans, "{skipped} of {spans}");
}

/// Whenever the bound certifies min speed > ratio * max speed on a window,
/// dense sampling must agree, for loose and tight ratios.
#[test]
fn speed_bound_is_sound_against_dense_sampling() {
    let mut checked = 0;
    for (i, g) in mixed_curves().iter().enumerate() {
        let n = g.as_nurbs().unwrap();
        let [ia, ib] = g.interval;
        for w in g.breaks().windows(2) {
            let (t0, t1) = (g.native(w[0]).unwrap(), g.native(w[1]).unwrap());
            let (lo, hi) = (t0.min(t1), t0.max(t1));
            let speeds: Vec<f64> = (0..=2000)
                .map(|k| {
                    let u = w[0] + (w[1] - w[0]) * (k as f64 / 2000.);
                    super::probe(g, u.min(w[1])).unwrap().1
                })
                .collect();
            let (min, max) = speeds
                .iter()
                .fold((f64::INFINITY, 0_f64), |(a, b), &s| (a.min(s), b.max(s)));
            let ends = [speeds[0], speeds[2000]];
            for ratio in [1. / 16., 0.3, 0.6, 0.9] {
                let scale = (ib - ia).abs() / (hi - lo);
                if speed_stays_above(n, lo, hi, scale, ends, ratio) {
                    checked += 1;
                    assert!(
                        min > ratio * max,
                        "curve {i} {w:?} ratio {ratio}: {min} {max}"
                    );
                }
            }
        }
    }
    assert!(checked > 100, "{checked}");
}

/// Timing of ordinary (cusp-free) curves; run with --ignored --nocapture.
#[test]
#[ignore = "benchmark"]
fn benchmark_ordinary_curves() {
    let mut rng = Rng(0x0bad_5eed_1234_5678);
    let mut sets: Vec<(&str, Vec<CurveGeometry>)> = vec![
        (
            "random degree 2-5",
            (0..200)
                .map(|i| random_nurbs(&mut rng, 2 + i % 4, 10., false))
                .collect(),
        ),
        (
            "arcs",
            (0..50)
                .map(|i| {
                    CurveGeometry::arc([0.; 3], [3., 0., 0.], [0., 3., 0.], 0.1 * i as f64, 5.)
                        .unwrap()
                })
                .collect(),
        ),
        (
            "s-curves",
            (0..50)
                .map(|i| {
                    let a = 0.5 + i as f64 * 0.05;
                    let pts = vec![[0.; 3], [1., a, 0.], [2., -a, 0.], [3., 0., 0.]];
                    CurveGeometry::nurbs(NurbsCurve::bezier(pts).unwrap())
                })
                .collect(),
        ),
    ];
    let roots = [-0.6, -0.1, 0.33, 0.8];
    sets.push((
        "four-cusp",
        (0..50)
            .map(|_| polynomial_curve(&with_roots(&roots, &[1.]), &roots, 1.).0)
            .collect(),
    ));
    for (label, set) in &sets {
        let mut best = [f64::INFINITY; 2];
        for _ in 0..15 {
            let start = Instant::now();
            for g in set {
                std::hint::black_box(g.length_table(&|| false).map(|t| t.total()).ok());
            }
            best[0] = best[0].min(start.elapsed().as_secs_f64());
            let start = Instant::now();
            for g in set {
                std::hint::black_box(with_zero_speed_breaks(g, g.breaks(), &|| false).ok());
            }
            best[1] = best[1].min(start.elapsed().as_secs_f64());
        }
        eprintln!(
            "BENCH {label}: length_table {:.3} ms, breakpoint search {:.3} ms ({} curves)",
            best[0] * 1e3,
            best[1] * 1e3,
            set.len()
        );
    }
}
