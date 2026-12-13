//! Issue #1386: seeded property tests for mathematical invariants that the
//! example-based suites and `property_1386.rs` do not cover:
//!
//! * random-degree rational NURBS (clamped and unclamped, repeated interior
//!   knots) against an independent Cox-de Boor basis oracle, for points and
//!   first/second derivatives, curvature and torsion (with the similarity laws
//!   kappa/k and det(Q) tau/k);
//! * locus invariance under repeated knot insertion and weight scaling, and
//!   C^(p-1) closure of periodic uniform curves;
//! * reparametrization invariance (reverse, subcurve, unit domain) of points,
//!   chain-rule derivatives and arc length, plus length additivity and the
//!   similarity law L(sR x + t) = s L(x);
//! * Data Tree identities (graft/flatten/simplify/trim/entwine/partition/flip);
//! * closed-mesh volume laws for real graph transforms (rotate, move, mirror,
//!   scale) and rotation composition / inverse round trips.
//!
//! No dependencies are added: inputs come from SplitMix64. Reproduce a run with
//! `NODES_PROPERTY_SEED=<u64>` and `NODES_PROPERTY_CASES=<n>`; every failure
//! message names the case seed.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::data_tree as dt;
use nodes::engine::Evaluator;
use nodes::mesh_fabrication as mesh;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use std::collections::BTreeMap;

type P = [f64; 3];

struct Rng(u64);
impl Rng {
    // SplitMix64 (Steele, Lea, Flood 2014); integer-only, platform independent.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1) with 53 random bits.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    /// Uniform integer in lo..=hi (modulo bias is immaterial for tests).
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
    fn usize(&mut self, lo: usize, hi: usize) -> usize {
        self.int(lo as i64, hi as i64) as usize
    }
    fn point(&mut self, r: f64) -> P {
        std::array::from_fn(|_| self.range(-r, r))
    }
}

fn seeds(default_cases: usize) -> impl Iterator<Item = u64> {
    let base = std::env::var("NODES_PROPERTY_SEED").map_or(1386, |s| {
        s.parse::<u64>().expect("NODES_PROPERTY_SEED must be u64")
    });
    let cases = std::env::var("NODES_PROPERTY_CASES").map_or(default_cases, |s| {
        s.parse::<usize>()
            .expect("NODES_PROPERTY_CASES must be usize")
    });
    assert!((1..=100_000).contains(&cases), "case count outside budget");
    (0..cases as u64).map(move |i| base.wrapping_add(i.wrapping_mul(0x51_7cc1_b727_220a)))
}

fn add(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: P, s: f64) -> P {
    a.map(|x| x * s)
}
fn norm(a: P) -> f64 {
    a.iter().map(|x| x * x).sum::<f64>().sqrt()
}
fn dist(a: P, b: P) -> f64 {
    norm(sub(a, b))
}

#[track_caller]
fn close_p(seed: u64, law: &str, actual: P, expected: P, tol: f64) {
    let e = dist(actual, expected);
    assert!(
        e <= tol,
        "seed {seed}: {law}: |{actual:?} - {expected:?}| = {e:e} > {tol:e}"
    );
}
#[track_caller]
fn close(seed: u64, law: &str, actual: f64, expected: f64, tol: f64) {
    let e = (actual - expected).abs();
    assert!(
        e <= tol,
        "seed {seed}: {law}: |{actual} - {expected}| = {e:e} > {tol:e}"
    );
}

/// x -> k Q x + shift with Q a random rotation (unit quaternion), composed
/// with a reflection when `sign` is -1, so det Q = sign.
struct Similarity {
    k: f64,
    sign: f64,
    q: [P; 3],
    shift: P,
}
impl Similarity {
    fn random(r: &mut Rng) -> Self {
        let v: [f64; 4] = std::array::from_fn(|_| r.range(-1., 1.));
        let n = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-3);
        let [w, x, y, z] = v.map(|c| c / n);
        let sign = if r.unit() < 0.5 { -1. } else { 1. };
        let q = [
            [
                1. - 2. * (y * y + z * z),
                2. * (x * y - w * z),
                2. * (x * z + w * y),
            ],
            [
                2. * (x * y + w * z),
                1. - 2. * (x * x + z * z),
                2. * (y * z - w * x),
            ],
            [
                2. * (x * z - w * y),
                2. * (y * z + w * x),
                1. - 2. * (x * x + y * y),
            ],
        ]
        .map(|row| row.map(|c| c * sign));
        // Negating the whole 3x3 matrix flips det: a rotation-reflection.
        Self {
            k: 2_f64.powf(r.range(-4., 4.)),
            sign,
            q,
            shift: r.point(50.),
        }
    }
    fn apply(&self, p: P) -> P {
        std::array::from_fn(|i| {
            let row = self.q[i];
            self.k * (row[0] * p[0] + row[1] * p[1] + row[2] * p[2]) + self.shift[i]
        })
    }
}

#[track_caller]
fn ok<T>(seed: u64, law: &str, result: Result<T, String>) -> T {
    result.unwrap_or_else(|e| panic!("seed {seed}: {law}: {e}"))
}

// ---------------------------------------------------------------- NURBS oracle

/// Independent oracle: textbook Cox-de Boor recursion for every basis function
/// of every degree (not the triangular de Boor scheme used in production),
/// with the derivative recursion N' = q (N_{i,q-1}/(u_{i+q}-u_i) - ...).
/// Degree zero is right-continuous; at the domain end it is left-continuous.
struct Spline {
    p: usize,
    knots: Vec<f64>,
    points: Vec<P>,
    weights: Vec<f64>,
}
impl Spline {
    fn domain(&self) -> [f64; 2] {
        [self.knots[self.p], self.knots[self.points.len()]]
    }
    fn basis(&self, t: f64) -> Vec<[f64; 4]> {
        let k = &self.knots;
        let end = t == self.domain()[1];
        let mut n: Vec<[f64; 4]> = k
            .windows(2)
            .map(|w| {
                let inside = if end {
                    w[0] < t && t <= w[1]
                } else {
                    w[0] <= t && t < w[1]
                };
                [f64::from(u8::from(inside)), 0., 0., 0.]
            })
            .collect();
        let ratio = |a: f64, b: f64| if b == 0. { 0. } else { a / b };
        for q in 1..=self.p {
            let qf = q as f64;
            n = (0..k.len() - q - 1)
                .map(|i| {
                    let (l, r) = (n[i], n[i + 1]);
                    let dl = k[i + q] - k[i];
                    let dr = k[i + q + 1] - k[i + 1];
                    [
                        ratio(t - k[i], dl) * l[0] + ratio(k[i + q + 1] - t, dr) * r[0],
                        qf * (ratio(l[0], dl) - ratio(r[0], dr)),
                        qf * (ratio(l[1], dl) - ratio(r[1], dr)),
                        qf * (ratio(l[2], dl) - ratio(r[2], dr)),
                    ]
                })
                .collect();
        }
        n
    }
    /// C and its first three derivatives by the rational quotient (Leibniz) rule.
    fn eval(&self, t: f64) -> [P; 4] {
        let mut a = [[0.; 3]; 4];
        let mut w = [0.; 4];
        for (i, b) in self.basis(t).iter().enumerate() {
            for d in 0..4 {
                let bw = b[d] * self.weights[i];
                w[d] += bw;
                a[d] = add(a[d], mul(self.points[i], bw));
            }
        }
        let c = mul(a[0], 1. / w[0]);
        let c1 = mul(sub(a[1], mul(c, w[1])), 1. / w[0]);
        let c2 = mul(sub(sub(a[2], mul(c1, 2. * w[1])), mul(c, w[2])), 1. / w[0]);
        let c3 = mul(
            sub(
                sub(sub(a[3], mul(c2, 3. * w[1])), mul(c1, 3. * w[2])),
                mul(c, w[3]),
            ),
            1. / w[0],
        );
        [c, c1, c2, c3]
    }
    fn extent(&self) -> f64 {
        self.points.iter().map(|p| norm(*p)).fold(0., f64::max)
    }
    fn weight_ratio(&self) -> f64 {
        let max = self.weights.iter().copied().fold(0., f64::max);
        let min = self.weights.iter().copied().fold(f64::INFINITY, f64::min);
        max / min
    }
    fn min_span(&self) -> f64 {
        let [a, b] = self.domain();
        self.knots
            .windows(2)
            .filter(|w| w[0] >= a && w[1] <= b && w[1] > w[0])
            .map(|w| w[1] - w[0])
            .fold(f64::INFINITY, f64::min)
    }
    /// 8-point Gauss-Legendre on [a, b] of the speed |C'|.
    fn gauss(&self, a: f64, b: f64) -> f64 {
        const X: [f64; 4] = [
            0.183_434_642_495_649_8,
            0.525_532_409_916_329,
            0.796_666_477_413_626_7,
            0.960_289_856_497_536_3,
        ];
        const W: [f64; 4] = [
            0.362_683_783_378_362,
            0.313_706_645_877_887_3,
            0.222_381_034_453_374_5,
            0.101_228_536_290_376_3,
        ];
        let (mid, half) = ((a + b) / 2., (b - a) / 2.);
        let mut total = 0.;
        for (x, w) in X.iter().zip(W) {
            for s in [-1., 1.] {
                total += w * half * norm(self.eval(mid + s * x * half)[1]);
            }
        }
        total
    }
    /// Independent arc length: the integrand is smooth inside each knot span,
    /// so integrate span by span with adaptive bisection to ~1e-12 relative,
    /// far below the 1e-7 used in comparisons. (A fixed composite rule was too
    /// coarse for strongly rational spans.) The absolute floor keeps rounding
    /// noise from forcing exhaustive refinement.
    fn length(&self, from: f64, to: f64) -> f64 {
        fn refine(s: &Spline, a: f64, b: f64, whole: f64, floor: f64, depth: u32) -> f64 {
            let m = (a + b) / 2.;
            let (l, r) = (s.gauss(a, m), s.gauss(m, b));
            let tol = (1e-12 * (l + r)).max(floor);
            if depth >= 30 || (l + r - whole).abs() <= tol || !(a < m && m < b) {
                l + r
            } else {
                refine(s, a, m, l, floor, depth + 1) + refine(s, m, b, r, floor, depth + 1)
            }
        }
        let mut breaks: Vec<f64> = self
            .knots
            .iter()
            .copied()
            .filter(|&u| u > from && u < to)
            .collect();
        breaks.insert(0, from);
        breaks.push(to);
        breaks.dedup();
        let pieces: Vec<f64> = breaks.windows(2).map(|w| self.gauss(w[0], w[1])).collect();
        let floor = 1e-14 * pieces.iter().sum::<f64>();
        breaks
            .windows(2)
            .zip(pieces)
            .map(|(w, whole)| refine(self, w[0], w[1], whole, floor, 0))
            .sum()
    }
}

/// Dyadic knots (multiples of 1/64) keep every knot difference exact and let an
/// integer oracle decide whether the exact unit-domain remap must succeed.
fn random_spline(r: &mut Rng) -> Spline {
    let p = r.usize(1, 4);
    let n = p + 1 + r.usize(0, 6);
    let interior = n - p - 1;
    let scale = 2_f64.powi(r.int(-6, 6) as i32);
    let points = (0..n).map(|_| r.point(10. * scale)).collect();
    let weights = (0..n)
        .map(|_| {
            if r.unit() < 0.3 {
                1.
            } else {
                2_f64.powf(r.range(-2.3, 2.3))
            }
        })
        .collect();
    let offset = r.int(-256, 256);
    let mut knots = Vec::with_capacity(n + p + 1);
    if r.unit() < 0.6 {
        // Clamped; an interior knot may repeat up to multiplicity p.
        knots.extend(std::iter::repeat_n(offset, p + 1));
        let mut u = offset;
        let mut run = 0;
        for _ in 0..interior {
            if run > 0 && run < p && r.unit() < 0.3 {
                run += 1;
            } else {
                u += r.int(1, 8);
                run = 1;
            }
            knots.push(u);
        }
        let end = u + r.int(1, 8);
        knots.extend(std::iter::repeat_n(end, p + 1));
    } else {
        // Unclamped, strictly increasing outer knots.
        let mut u = offset;
        for i in 0..n + p + 1 {
            if i > 0 {
                u += r.int(1, 8);
            }
            knots.push(u);
        }
    }
    Spline {
        p,
        knots: knots.into_iter().map(|u| u as f64 / 64.).collect(),
        points,
        weights,
    }
}

/// Integer oracle for exactness of the unit-domain remap: knots are k/64 with
/// integer k, so (k - lo)/(hi - lo) is dyadic iff the reduced denominator is
/// a power of two.
fn exact_unit_remap(s: &Spline) -> bool {
    let int = |x: f64| (x * 64.) as i64;
    let [lo, hi] = s.domain().map(int);
    let span = hi - lo;
    let gcd = |mut a: i64, mut b: i64| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.abs()
    };
    s.knots.iter().all(|&k| {
        let offset = int(k) - lo;
        offset == 0 || (span / gcd(offset, span)).count_ones() == 1
    })
}

fn production(s: &Spline) -> NurbsCurve {
    NurbsCurve::new(s.p, s.points.clone(), s.weights.clone(), s.knots.clone())
        .expect("generated NURBS is valid")
}

/// Random parameters plus every distinct knot in the closed domain.
fn samples(r: &mut Rng, s: &Spline) -> Vec<f64> {
    let [a, b] = s.domain();
    let mut t: Vec<f64> = (0..12).map(|_| r.range(a, b)).collect();
    t.extend(s.knots.iter().copied().filter(|&u| u >= a && u <= b));
    t.dedup();
    t
}

#[test]
fn nurbs_matches_independent_cox_de_boor_basis() {
    for seed in seeds(400) {
        let mut r = Rng(seed);
        let s = random_spline(&mut r);
        let c = production(&s);
        let e = s.extent();
        let h = s.min_span();
        let wr = s.weight_ratio();
        let tol0 = 1e-12 * e * wr;
        let tol1 = 1e-10 * e * wr * wr * s.p as f64 / h;
        let tol2 = 1e-9 * e * wr.powi(3) * (s.p * s.p) as f64 / (h * h);
        for t in samples(&mut r, &s) {
            let [p0, p1, p2, _] = s.eval(t);
            close_p(seed, "point", c.point(t).unwrap(), p0, tol0);
            let on_knot = s.knots.contains(&t);
            if !on_knot {
                // One-sided conventions at knots differ legitimately for C' when
                // a knot reduces continuity, so compare derivatives off knots.
                let [d0, d1, d2] = c.derivatives(t).unwrap();
                close_p(seed, "derivative point", d0, p0, tol0);
                close_p(seed, "first derivative", d1, p1, tol1);
                if s.p >= 2 {
                    close_p(seed, "second derivative", d2, p2, tol2);
                }
            }
        }
        // Scaling every weight by one constant leaves the locus unchanged.
        let k = 2_f64.powi(r.int(-20, 20) as i32) * r.range(1., 2.);
        let scaled = NurbsCurve::new(
            s.p,
            s.points.clone(),
            s.weights.iter().map(|w| w * k).collect(),
            s.knots.clone(),
        )
        .unwrap();
        for t in samples(&mut r, &s) {
            close_p(
                seed,
                "weight scaling",
                scaled.point(t).unwrap(),
                c.point(t).unwrap(),
                tol0,
            );
        }
    }
}

#[test]
fn periodic_uniform_curves_close_smoothly() {
    for seed in seeds(300) {
        let mut r = Rng(seed);
        let p = r.usize(1, 5);
        let n = p + 1 + r.usize(0, 6);
        let scale = 2_f64.powi(r.int(-6, 6) as i32);
        let points: Vec<P> = (0..n).map(|_| r.point(10. * scale)).collect();
        let c = NurbsCurve::uniform(points.clone(), p, true).unwrap();
        // Independent evaluation of the production knot vector and controls.
        let s = Spline {
            p,
            knots: c.knots().to_vec(),
            points: c.control_points(),
            weights: c.weights(),
        };
        let [a, b] = c.domain();
        let e = s.extent();
        let h = s.min_span();
        for _ in 0..8 {
            let t = r.range(a, b);
            close_p(
                seed,
                "periodic point",
                c.point(t).unwrap(),
                s.eval(t)[0],
                1e-12 * e,
            );
        }
        // Wrapped controls repeat the first p, so the curve closes with
        // C^(p-1) continuity: position and every derivative below p match.
        let [start, end] = [a, b].map(|t| c.derivatives(t).unwrap());
        for order in 0..p.min(3) {
            let tol = 1e-10 * e * (p as f64 / h).powi(order as i32);
            close_p(seed, "periodic seam", end[order], start[order], tol);
        }
        let g = CurveGeometry::nurbs(c);
        assert!(g.periodic(), "seed {seed}: periodic flag");
        assert!(g.closed().unwrap(), "seed {seed}: periodic curve is closed");
    }
}

#[test]
fn repeated_knot_insertion_preserves_locus_and_knot_vector() {
    for seed in seeds(400) {
        let mut r = Rng(seed);
        let s = random_spline(&mut r);
        let mut c = production(&s);
        let [a, b] = s.domain();
        let tol = 1e-12 * s.extent() * s.weight_ratio() * 8.;
        let mut knots = s.knots.clone();
        for _ in 0..r.usize(1, 4) {
            // Mix fresh values with existing interior knots below full multiplicity.
            let existing: Vec<f64> = knots
                .iter()
                .copied()
                .filter(|&u| u > a && u < b && knots.iter().filter(|&&v| v == u).count() < s.p)
                .collect();
            let t = if !existing.is_empty() && r.unit() < 0.4 {
                existing[r.usize(0, existing.len() - 1)]
            } else {
                r.range(a, b)
            };
            if t <= a || t >= b {
                continue;
            }
            let before = c.control_points().len();
            c = c.insert_knot(t).unwrap();
            let at = knots.partition_point(|&u| u <= t);
            knots.insert(at, t);
            assert_eq!(c.knots(), knots.as_slice(), "seed {seed}: knot vector");
            assert_eq!(c.control_points().len(), before + 1, "seed {seed}");
            assert_eq!(c.domain(), [a, b], "seed {seed}: domain");
        }
        for t in samples(&mut r, &s) {
            close_p(
                seed,
                "inserted locus",
                c.point(t).unwrap(),
                s.eval(t)[0],
                tol,
            );
        }
    }
}

#[test]
fn reparametrization_preserves_points_derivatives_and_length() {
    const REFUSALS: [&str; 2] = [
        "弧長計算が収束しません。曲線を分割してください。",
        "弧長計算の予算を超えました。",
    ];
    let (mut attempts, mut refusals) = (0_usize, 0_usize);
    for seed in seeds(160) {
        let mut r = Rng(seed);
        let mut s = random_spline(&mut r);
        if r.unit() < 0.5 {
            // Stretch the last span so the domain length is a power of two:
            // every knot then has an exact image in the unit domain.
            let n = s.points.len();
            let span = (s.knots[n] - s.knots[s.p]) * 64.;
            let extra = (span.log2().ceil().exp2() - span) / 64.;
            for k in &mut s.knots[n..] {
                *k += extra;
            }
        }
        let g = CurveGeometry::nurbs(production(&s));
        let [a, b] = s.domain();
        let native = |x: f64| a + (b - a) * x;
        let e = s.extent();
        let wr = s.weight_ratio();
        let tol0 = 1e-11 * e * wr * wr * s.p as f64 / s.min_span() * (b - a);
        let reversed = g.reversed();
        // The remap is exact-or-refused by contract: it must succeed exactly
        // when every knot (k - a) / (b - a) is a binary64 dyadic rational.
        let unit = match (g.unit_domain(), exact_unit_remap(&s)) {
            (Ok(unit), true) => unit,
            (Err(_), false) => g.clone(),
            (result, exact) => panic!("seed {seed}: exact={exact} but unit_domain={result:?}"),
        };
        if exact_unit_remap(&s) {
            assert_eq!(unit.domain(), [0., 1.], "seed {seed}");
        }
        let (x0, x1) = (r.range(0., 0.45), r.range(0.55, 1.));
        let sub = g.subcurve(x0, x1).unwrap();
        let sub_rev = g.subcurve(x1, x0).unwrap();
        for _ in 0..8 {
            let x = r.unit();
            let [p0, p1, ..] = s.eval(native(x));
            let y = x0 + (x1 - x0) * x;
            let q = s.eval(native(y));
            for (law, actual, expected) in [
                ("normalized point", g.point(x), p0),
                ("reversed point", reversed.point(1. - x), p0),
                ("unit-domain point", unit.point(x), p0),
                ("subcurve point", sub.point(x), q[0]),
                ("reversed subcurve", sub_rev.point(1. - x), q[0]),
            ] {
                close_p(seed, law, ok(seed, law, actual), expected, tol0);
            }
            if s.knots.contains(&native(x)) || s.knots.contains(&native(y)) {
                continue;
            }
            // Chain rule: d/dx C(a + (b-a)x) = (b-a) C'.
            let speed = norm(p1) * (b - a);
            let tol1 = 1e-8 * (speed + e * wr * wr * s.p as f64 / s.min_span() * (b - a));
            for (law, actual, expected) in [
                ("normalized derivative", g.derivatives(x), mul(p1, b - a)),
                (
                    "reversed derivative",
                    reversed.derivatives(1. - x),
                    mul(p1, a - b),
                ),
                (
                    "subcurve derivative",
                    sub.derivatives(x),
                    mul(q[1], (b - a) * (x1 - x0)),
                ),
            ] {
                close_p(seed, law, ok(seed, law, actual)[1], expected, tol1 * 2.);
            }
        }

        let sim = Similarity::random(&mut r);
        let k = sim.k;
        let moved = g.affine(|p| sim.apply(p)).unwrap();
        for _ in 0..4 {
            let x = r.unit();
            close_p(
                seed,
                "similarity point",
                moved.point(x).unwrap(),
                sim.apply(g.point(x).unwrap()),
                (tol0 * k + norm(sim.shift) * 1e-14) * 4.,
            );
        }

        // Arc length. The production estimator is bounded (depth/work) and may
        // refuse with a documented message, e.g. near a cusp; a refusal is not a
        // wrong answer, but every value it does return must obey the laws.
        let mut length_of = |c: &CurveGeometry| -> Option<f64> {
            attempts += 1;
            match c.length_value(&|| false) {
                Ok(v) => Some(v),
                Err(e) if REFUSALS.contains(&e.as_str()) => {
                    refusals += 1;
                    None
                }
                Err(e) => panic!("seed {seed}: unexpected length error: {e}"),
            }
        };
        let m = r.range(0.2, 0.8);
        let left_curve = g.subcurve(0., m).unwrap();
        let right_curve = g.subcurve(m, 1.).unwrap();
        let [
            length,
            reversed_len,
            unit_len,
            left,
            right,
            sub_len,
            moved_len,
        ] = [
            &g,
            &reversed,
            &unit,
            &left_curve,
            &right_curve,
            &sub,
            &moved,
        ]
        .map(&mut length_of);
        // The estimator targets 1e-9 but is documented as an adaptive estimate,
        // not a certified bound: whole-vs-halves Gauss-Legendre can accept both
        // levels when a complex zero of |C'|^2 sits just outside a span
        // (NODES_PROPERTY_SEED=5809280657023158413 NODES_PROPERTY_CASES=1 gives
        // 3.8e-7 relative on a subcurve; a 1e-11 table agrees with the oracle).
        // 1e-6 still exposes any wrong parametrization, which errs by O(1).
        let rel = |x: f64| 1e-6 * x + 1e-9;
        let oracle = s.length(a, b);
        let check = |law: &str, actual: Option<f64>, expected: f64| {
            if let Some(actual) = actual {
                close(seed, law, actual, expected, rel(expected));
            }
        };
        check("length vs oracle", length, oracle);
        check("reversed length", reversed_len, oracle);
        check("unit-domain length", unit_len, oracle);
        check("similarity length", moved_len, k * oracle);
        check(
            "subcurve length vs oracle",
            sub_len,
            s.length(native(x0), native(x1)),
        );
        if let (Some(l), Some(r)) = (left, right) {
            close(seed, "length additivity", l + r, oracle, rel(oracle));
        }
    }
    // Refusal must stay the exception on these ordinary curves.
    println!("arc length: {attempts} evaluations, {refusals} bounded refusals");
    assert!(
        refusals * 50 <= attempts,
        "{refusals} of {attempts} length evaluations refused"
    );
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[test]
fn curvature_and_torsion_match_oracle_and_similarity_laws() {
    for seed in seeds(300) {
        let mut r = Rng(seed);
        let s = random_spline(&mut r);
        let g = CurveGeometry::nurbs(production(&s));
        let [a, b] = s.domain();
        let sim = Similarity::random(&mut r);
        let (k, sign) = (sim.k, sim.sign);
        let moved = g.affine(|p| sim.apply(p)).unwrap();
        let reversed = g.reversed();
        for _ in 0..8 {
            let x = r.unit();
            let u = a + (b - a) * x;
            if s.knots.contains(&u) {
                continue;
            }
            let [_, d1, d2, d3] = s.eval(u);
            let (speed, acc) = (norm(d1), norm(d2));
            let bn = cross(d1, d2);
            let area = norm(bn);
            // Skip only genuinely singular points (stationary or inflection).
            if speed < 1e-6 * s.extent() / (b - a) || area <= 1e-6 * speed * acc {
                continue;
            }
            let kappa = area / speed.powi(3);
            let kappa_tol = 1e-7 * acc / (speed * speed) + 1e-12 * kappa;
            let tau = (bn[0] * d3[0] + bn[1] * d3[1] + bn[2] * d3[2]) / (area * area);
            let tau_tol = 1e-7 * speed * acc * norm(d3) / (area * area) + 1e-12 * tau.abs();
            for (law, actual, expected, tol) in [
                ("curvature", g.curvature(x), kappa, kappa_tol),
                (
                    "reversed curvature",
                    reversed.curvature(1. - x),
                    kappa,
                    kappa_tol,
                ),
                (
                    "scaled curvature",
                    moved.curvature(x),
                    kappa / k,
                    kappa_tol / k,
                ),
                ("torsion", g.torsion(x), tau, tau_tol),
                ("reversed torsion", reversed.torsion(1. - x), tau, tau_tol),
                // Torsion changes sign with det Q and scales like curvature.
                (
                    "similarity torsion",
                    moved.torsion(x),
                    sign * tau / k,
                    tau_tol / k,
                ),
            ] {
                close(seed, law, ok(seed, law, actual), expected, tol);
            }
        }
    }
}

// ------------------------------------------------------------------ Data Tree

fn random_tree(r: &mut Rng, uniform: bool, allow_empty: bool, next: &mut f64) -> Tree {
    let depth = r.usize(1, 3);
    let mut branches = BTreeMap::new();
    for _ in 0..r.usize(0, 6) {
        let d = if uniform { depth } else { r.usize(1, 3) };
        let path: Vec<u32> = (0..d).map(|_| r.int(0, 3) as u32).collect();
        let len = r.usize(usize::from(!allow_empty), 4);
        let items = (0..len)
            .map(|_| {
                *next += 1.;
                Value::Number(*next)
            })
            .collect();
        branches.insert(path, items);
    }
    Tree { branches }
}

fn stream(t: &Tree) -> Vec<Value> {
    t.branches.values().flatten().cloned().collect()
}

#[test]
fn data_tree_identities() {
    for seed in seeds(2000) {
        macro_rules! law {
            ($holds:expr, $name:literal) => {
                assert!($holds, "seed {seed}: {}", $name)
            };
        }
        let mut r = Rng(seed);
        let mut next = 0.;
        let uniform = random_tree(&mut r, true, true, &mut next);
        let mixed = random_tree(&mut r, false, true, &mut next);
        let full = random_tree(&mut r, true, false, &mut next);
        let other_uniform = r.unit() < 0.5;
        let other = random_tree(&mut r, other_uniform, true, &mut next);

        for t in [&uniform, &mixed, &full, &other] {
            // Universal laws, any depth mix.
            let n = t.item_count();
            law!(dt::graft(t).unwrap().item_count() == n, "graft count");
            let simple = dt::simplify(t).unwrap();
            law!(
                simple.branches.len() == t.branches.len(),
                "simplify keeps branches"
            );
            law!(stream(&simple) == stream(t), "simplify keeps item order");
            law!(
                dt::simplify(&simple).unwrap() == simple,
                "simplify idempotent"
            );
            let pruned = dt::prune_empty(t).unwrap();
            law!(pruned.branches.values().all(|v| !v.is_empty()), "prune");
            law!(stream(&pruned) == stream(t), "prune keeps item order");
            law!(
                dt::prune_empty(&pruned).unwrap() == pruned,
                "prune idempotent"
            );
            let k = r.usize(1, 4);
            law!(
                dt::partition(t, k).unwrap().item_count() == n,
                "partition count"
            );
            let flat = dt::flatten(t).unwrap();
            law!(dt::unflatten(&flat, t).unwrap() == *t, "unflatten(flatten)");
        }
        for t in [&uniform, &full] {
            // Uniform depth: re-pathing never reorders the item stream.
            law!(stream(&dt::graft(t).unwrap()) == stream(t), "graft order");
            let k = r.usize(1, 4);
            let parts = dt::partition(t, k).unwrap();
            law!(stream(&parts) == stream(t), "partition order");
            law!(
                parts.branches.values().all(|v| v.len() <= k),
                "partition size"
            );
        }
        // Grafting then trimming the new level restores a tree without empties.
        law!(
            dt::trim(&dt::graft(&full).unwrap(), 1).unwrap() == full,
            "trim(graft)"
        );
        // Entwine prefixes the input index; dropping it again is a merge.
        let pair = [uniform.clone(), other.clone()];
        let woven = dt::entwine(&pair).unwrap();
        let count = uniform.branches.len() + other.branches.len();
        law!(woven.branches.len() == count, "entwine branch count");
        let merged = dt::merge(&pair).unwrap();
        law!(
            dt::shift_paths(&woven, 1).unwrap() == merged,
            "shift(entwine) = merge"
        );
        // Transposing a rectangular {prefix; 0..rows} tree twice is the identity.
        let prefix: Vec<u32> = (0..r.usize(0, 2)).map(|_| r.int(0, 9) as u32).collect();
        let (rows, cols) = (r.usize(1, 4), r.usize(1, 4));
        let mut matrix = Tree::default();
        for i in 0..rows {
            let path = [prefix.as_slice(), &[i as u32]].concat();
            let row = (0..cols).map(|j| Value::Number((i * cols + j) as f64));
            matrix.branches.insert(path, row.collect());
        }
        let flipped = dt::flip_matrix(&matrix).unwrap();
        law!(flipped.branches.len() == cols, "flip shape");
        law!(
            dt::flip_matrix(&flipped).unwrap() == matrix,
            "flip involution"
        );
    }
}

// ------------------------------------------------------- Graph mesh transforms

fn node(g: &mut Graph, kind: NodeKind, params: &[(&str, f64)]) -> NodeId {
    let id = g.add(kind, [0.; 2]).unwrap();
    let n = g.node_mut(id).unwrap();
    for (k, v) in params {
        n.params.insert((*k).into(), *v);
    }
    id
}

fn chain(g: &mut Graph, from: NodeId, kind: NodeKind, params: &[(&str, f64)]) -> NodeId {
    let id = node(g, kind, params);
    g.connect(from, id, "geometry").unwrap();
    id
}

fn mesh_of(ev: &nodes::engine::Evaluation, id: NodeId, seed: u64) -> Mesh {
    let tree = ev.outputs[&id]
        .as_ref()
        .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    let values: Vec<_> = tree.branches.values().flatten().collect();
    match values.as_slice() {
        [Value::Mesh(m)] => (**m).clone(),
        other => panic!("seed {seed}: expected one mesh, got {}", other.len()),
    }
}

#[test]
fn closed_mesh_volume_laws_under_graph_transforms() {
    let stop = || false;
    for seed in seeds(48) {
        let mut r = Rng(seed);
        let mut g = Graph::default();
        let source = match r.usize(0, 2) {
            0 => node(
                &mut g,
                NodeKind::Box,
                &[
                    ("width", r.range(0.5, 200.)),
                    ("depth", r.range(0.5, 200.)),
                    ("height", r.range(0.5, 200.)),
                ],
            ),
            1 => node(
                &mut g,
                NodeKind::Sphere,
                &[
                    ("radius", r.range(0.5, 100.)),
                    ("segments", r.int(8, 24) as f64),
                    ("rings", r.int(4, 12) as f64),
                ],
            ),
            _ => node(
                &mut g,
                NodeKind::Cylinder,
                &[
                    ("radius", r.range(0.5, 100.)),
                    ("height", r.range(0.5, 200.)),
                    ("segments", r.int(3, 32) as f64),
                ],
            ),
        };
        let shifted = chain(
            &mut g,
            source,
            NodeKind::Move,
            &[
                ("x", r.range(-500., 500.)),
                ("y", r.range(-500., 500.)),
                ("z", r.range(-500., 500.)),
            ],
        );
        let axis = r.int(0, 2) as f64;
        let (a, b) = (r.range(-1800., 1800.), r.range(-1800., 1800.));
        let rotate = |g: &mut Graph, from, angle| {
            chain(
                g,
                from,
                NodeKind::Rotate,
                &[("angle", angle), ("axis", axis)],
            )
        };
        let once = rotate(&mut g, shifted, a);
        let twice = rotate(&mut g, once, b);
        let direct = rotate(&mut g, shifted, a + b);
        let back = rotate(&mut g, once, -a);
        let m = r.int(0, 2) as f64;
        let mirrored = chain(&mut g, once, NodeKind::Mirror, &[("axis", m), ("keep", 0.)]);
        let doubled = chain(&mut g, once, NodeKind::Mirror, &[("axis", m), ("keep", 1.)]);
        let f = [r.range(0.1, 10.), r.range(0.1, 10.), r.range(0.1, 10.)];
        let xyz = [("sx", f[0]), ("sy", f[1]), ("sz", f[2])];
        let stretched = chain(&mut g, mirrored, NodeKind::ScaleXyz, &xyz);
        let u = r.range(0.1, 10.);
        let scaled = chain(&mut g, stretched, NodeKind::Scale, &[("factor", u)]);
        let ev = Evaluator::default().evaluate(&g, &stop);

        let base = mesh_of(&ev, source, seed);
        let volume = mesh::signed_volume(&base, &stop).unwrap();
        assert!(volume > 0., "seed {seed}: primitive is outward oriented");
        let vol = |id| mesh::signed_volume(&mesh_of(&ev, id, seed), &stop).unwrap();
        let stretch = f[0] * f[1] * f[2];
        for (law, id, factor) in [
            ("move volume", shifted, 1.),
            ("rotate volume", once, 1.),
            ("mirror keeps outward volume", mirrored, 1.),
            ("mirror+keep doubles", doubled, 2.),
            ("non-uniform scale volume", stretched, stretch),
            ("uniform scale volume", scaled, stretch * u.powi(3)),
        ] {
            let expected = volume * factor;
            close(seed, law, vol(id), expected, 1e-9 * expected);
        }

        let start = mesh_of(&ev, shifted, seed);
        let extent = start.vertices.iter().map(|p| norm(*p)).fold(0., f64::max);
        let [m2, md, mb] = [twice, direct, back].map(|id| mesh_of(&ev, id, seed));
        for (i, p) in start.vertices.iter().enumerate() {
            let tol = 1e-11 * extent;
            close_p(
                seed,
                "R(b)R(a) = R(a+b)",
                m2.vertices[i],
                md.vertices[i],
                tol,
            );
            close_p(seed, "R(-a)R(a) = I", mb.vertices[i], *p, tol);
        }
    }
}
