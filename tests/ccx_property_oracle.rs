//! Seeded property test of the exact curve-curve intersection kernel against
//! independent analytic references: line x circle, circle x circle, and
//! polynomial Bezier graphs with prescribed roots (simple, double, close
//! pairs, endpoint and knot roots, high degree), each under a random rigid
//! motion. Every reported point must lie on both curves; no reference point
//! may be missed or reported twice.

use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::kernel_bridge as kb;
use nodes::model::Curve;
use std::f64::consts::{PI, TAU};

type P = [f64; 3];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

fn dist(a: P, b: P) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A random rotation (unit quaternion) and translation.
struct Motion {
    r: [[f64; 3]; 3],
    t: P,
}
impl Motion {
    fn random(rng: &mut Rng, reach: f64) -> Self {
        let q: [f64; 4] = std::array::from_fn(|_| rng.range(-1., 1.));
        let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
        let [w, x, y, z] = q.map(|v| v / n);
        let r = [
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
        ];
        let t = std::array::from_fn(|_| rng.range(-reach, reach));
        Self { r, t }
    }
    fn apply(&self, p: P) -> P {
        std::array::from_fn(|i| {
            self.r[i][0] * p[0] + self.r[i][1] * p[1] + self.r[i][2] * p[2] + self.t[i]
        })
    }
    fn vector(&self, p: P) -> P {
        std::array::from_fn(|i| self.r[i][0] * p[0] + self.r[i][1] * p[1] + self.r[i][2] * p[2])
    }
}

fn curve(g: CurveGeometry) -> Curve {
    kb::curve_value(g, &|| false).unwrap()
}

fn moved(n: NurbsCurve, m: &Motion) -> CurveGeometry {
    let pts = n.control_points().into_iter().map(|p| m.apply(p)).collect();
    CurveGeometry::nurbs(NurbsCurve::new(n.degree(), pts, n.weights(), n.knots().to_vec()).unwrap())
}

fn line(a: P, b: P, m: &Motion) -> CurveGeometry {
    CurveGeometry::nurbs(NurbsCurve::polyline(vec![m.apply(a), m.apply(b)], false).unwrap())
}

fn circle(c: P, r: f64, m: &Motion) -> CurveGeometry {
    CurveGeometry::circle(m.apply(c), m.vector([0., 0., 1.]), r).unwrap()
}

fn arc(c: P, r: f64, start: f64, sweep: f64, m: &Motion) -> CurveGeometry {
    CurveGeometry::arc(
        m.apply(c),
        m.vector([r, 0., 0.]),
        m.vector([0., r, 0.]),
        start,
        sweep,
    )
    .unwrap()
}

fn binom(n: usize, k: usize) -> f64 {
    (0..k).fold(1., |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}

/// Graph x = t, y = s * prod(t - r_i) on [0, 1] as an exact Bezier.
fn graph(roots: &[f64], s: f64) -> NurbsCurve {
    let n = roots.len().max(1);
    // Monomial coefficients of prod(t - r).
    let mut a = vec![1.];
    for &r in roots {
        let mut next = vec![0.; a.len() + 1];
        for (j, &c) in a.iter().enumerate() {
            next[j] -= r * c;
            next[j + 1] += c;
        }
        a = next;
    }
    a.resize(n + 1, 0.);
    let points = (0..=n)
        .map(|i| {
            let y: f64 = (0..=i).map(|j| binom(i, j) / binom(n, j) * a[j]).sum();
            [i as f64 / n as f64, s * y, 0.]
        })
        .collect();
    NurbsCurve::bezier(points).unwrap()
}

#[derive(Default, Debug)]
struct Tally {
    cases: usize,
    expected: usize,
    misses: usize,
    duplicates: usize,
    spurious: usize,
    worst_transverse: f64,
    worst_tangent: f64,
    worst_on_curve: f64,
    clouds: usize,
    failures: Vec<String>,
}

/// `expected`: (point, tangent?). Transverse points must be within 1e-7,
/// tangent touches within 1e-5 (their position is conditioned like the
/// square root of the residual allowance).
fn check(t: &mut Tally, name: &str, a: &CurveGeometry, b: &CurveGeometry, expected: &[(P, bool)]) {
    t.cases += 1;
    t.expected += expected.len();
    let (ca, cb) = (curve(a.clone()), curve(b.clone()));
    let mut fails = Vec::new();
    for (x, y, gx, gy) in [(&ca, &cb, a, b), (&cb, &ca, b, a)] {
        let hits = match kb::curve_curve(x, y, &|| false) {
            Ok(h) => h,
            Err(e) => {
                fails.push(format!("error {e}"));
                t.misses += expected.len();
                continue;
            }
        };
        let mut used = vec![0usize; expected.len()];
        for &h in &hits {
            let on = [gx, gy]
                .iter()
                .map(|g| {
                    let u = g.closest_parameter(h, &|| false).unwrap();
                    dist(g.point(u).unwrap(), h)
                })
                .fold(0., f64::max);
            t.worst_on_curve = t.worst_on_curve.max(on);
            if on > 1e-5 {
                fails.push(format!("{h:?} is {on:e} off a curve"));
            }
            let best = expected
                .iter()
                .enumerate()
                .map(|(i, (p, _))| (i, dist(*p, h)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((i, d)) if d <= 1e-3 => {
                    used[i] += 1;
                    if expected[i].1 {
                        t.worst_tangent = t.worst_tangent.max(d);
                        if d > 1e-5 {
                            fails.push(format!("tangent {h:?} {d:e} from {:?}", expected[i].0));
                        }
                    } else {
                        t.worst_transverse = t.worst_transverse.max(d);
                        if d > 1e-7 {
                            fails.push(format!("crossing {h:?} {d:e} from {:?}", expected[i].0));
                        }
                    }
                }
                _ => {
                    t.spurious += 1;
                    let d = best.map_or(f64::INFINITY, |b| b.1);
                    fails.push(format!("spurious {h:?} {d:e} from nearest"));
                }
            }
        }
        for (i, &n) in used.iter().enumerate() {
            if n == 0 {
                t.misses += 1;
                fails.push(format!("missed {:?}", expected[i]));
            } else if n > 1 {
                t.duplicates += n - 1;
                fails.push(format!("{} copies of {:?}", n, expected[i]));
            }
        }
    }
    if !fails.is_empty() {
        t.failures.push(format!("{name}: {}", fails.join("; ")));
    }
}

fn run(count: usize, seed: u64) -> Tally {
    let mut rng = Rng(seed);
    let mut t = Tally::default();
    for case in 0..count {
        let m = Motion::random(&mut rng, if case % 2 == 0 { 10. } else { 1000. });
        let r = rng.range(0.5, 5.);
        let c = [rng.range(-1., 1.), rng.range(-1., 1.), 0.];
        // Line x circle: secant, exact tangent, near-tangent pair.
        for h in [
            rng.range(-0.95, 0.95) * r,
            r,
            -r,
            // Near tangent, the line still clears the circle by >= 1e-4 r
            // between its two crossings.
            r - rng.range(1e-4, 1e-2) * r,
        ] {
            let x = (r * r - h * h).max(0.).sqrt();
            let tangent = x * 2. < 1e-9;
            let mut expected = vec![(m.apply([c[0] + x, c[1] + h, 0.]), tangent)];
            if !tangent {
                expected.push((m.apply([c[0] - x, c[1] + h, 0.]), false));
            }
            check(
                &mut t,
                &format!("line-circle #{case} r={r} h={h}"),
                &line(
                    [c[0] - 2. * r, c[1] + h, 0.],
                    [c[0] + 2. * r, c[1] + h, 0.],
                    &m,
                ),
                &circle(c, r, &m),
                &expected,
            );
        }
        // Circle x circle: secant, outer tangent, inner tangent.
        let r2 = rng.range(0.5, 5.);
        let dir = rng.range(0., TAU);
        for (d, tangent) in [
            (
                ((r - r2).abs() + (r + r2)) * rng.range(0.1, 0.9).max(0.05),
                false,
            ),
            (r + r2, true),
            ((r - r2).abs(), true),
        ] {
            let d = if tangent {
                d
            } else {
                (r - r2).abs() + (r + r2 - (r - r2).abs()) * rng.range(0.05, 0.95)
            };
            if d < 1e-3 {
                continue;
            }
            let c2 = [c[0] + d * dir.cos(), c[1] + d * dir.sin(), 0.];
            let along = (d * d + r * r - r2 * r2) / (2. * d);
            let across = (r * r - along * along).max(0.).sqrt();
            let u = [dir.cos(), dir.sin()];
            let p = |s: f64| {
                m.apply([
                    c[0] + along * u[0] - s * across * u[1],
                    c[1] + along * u[1] + s * across * u[0],
                    0.,
                ])
            };
            let expected = if tangent {
                vec![(p(0.), true)]
            } else {
                vec![(p(1.), false), (p(-1.), false)]
            };
            check(
                &mut t,
                &format!("circle-circle #{case} r={r} r2={r2} d={d}"),
                &circle(c, r, &m),
                &circle(c2, r2, &m),
                &expected,
            );
        }
        // Polynomial graph x x-axis with prescribed roots.
        let degree = 2 + case % 8;
        let mut roots: Vec<f64> = (0..degree).map(|_| rng.range(0.03, 0.97)).collect();
        let mut tangent = vec![];
        match case % 5 {
            1 => {
                roots[1] = roots[0]; // double root: tangency
                tangent.push(roots[0]);
            }
            2 => roots[1] = roots[0] + rng.range(5e-3, 2e-2), // close pair
            3 => {
                roots[0] = 0.;
                roots[1] = 1.; // endpoint roots
            }
            _ => {}
        }
        roots.sort_by(f64::total_cmp);
        let mut distinct = roots.clone();
        distinct.dedup();
        // Keep the reference unambiguous at the kernel's own 1e-5 residual
        // allowance: normalise the amplitude to one, and require the graph to
        // leave the axis by at least 1e-3 between consecutive distinct roots.
        let value = |t: f64| roots.iter().map(|r| t - r).product::<f64>();
        let grid: Vec<f64> = (0..=4000).map(|i| i as f64 / 4000.).collect();
        let amplitude = grid.iter().map(|&t| value(t).abs()).fold(0., f64::max);
        let mut bounds = vec![0.];
        bounds.extend(distinct.iter().copied());
        bounds.push(1.);
        if bounds.windows(2).any(|w| {
            w[1] > w[0]
                && grid
                    .iter()
                    .filter(|&&t| t > w[0] && t < w[1])
                    .map(|&t| value(t).abs() / amplitude)
                    .fold(0., f64::max)
                    < 1e-3
        }) {
            continue;
        }
        let scale = rng.range(0.5, 4.) / amplitude;
        let mut g = graph(&roots, scale);
        if case % 3 == 0 {
            // Exact knot insertion, sometimes exactly at a root.
            for k in [distinct[distinct.len() / 2], rng.range(0.05, 0.95)] {
                if k > 0. && k < 1. {
                    g = g.insert_knot(k).unwrap();
                }
            }
        }
        let expected: Vec<(P, bool)> = distinct
            .iter()
            .map(|&x| (m.apply([x, 0., 0.]), tangent.contains(&x)))
            .collect();
        check(
            &mut t,
            &format!("graph #{case} roots={roots:?}"),
            &moved(g, &m),
            &line([-0.25, 0., 0.], [1.25, 0., 0.], &m),
            &expected,
        );
        // Coincident arcs: only the two overlap ends, no point cloud.
        let a0 = rng.range(0., PI);
        let a = arc(c, r, a0, PI, &m);
        let b = arc(c, r, a0 + PI * 0.5, PI, &m);
        let (ca, cb) = (curve(a.clone()), curve(b.clone()));
        for (x, y) in [(&ca, &cb), (&cb, &ca)] {
            if let Ok(h) = kb::curve_curve(x, y, &|| false)
                && h.len() > 2
            {
                t.clouds += 1;
                t.failures.push(format!(
                    "overlap #{case}: {} points on coincident arcs",
                    h.len()
                ));
            }
        }
    }
    t
}

#[test]
fn curve_curve_matches_analytic_references() {
    let start = std::time::Instant::now();
    let t = run(400, 0x005e_edcc);
    eprintln!(
        "ccx oracle: cases {} expected {} misses {} duplicates {} spurious {} clouds {} \
         worst transverse {:e} worst tangent {:e} worst on-curve {:e} in {:?}",
        t.cases,
        t.expected,
        t.misses,
        t.duplicates,
        t.spurious,
        t.clouds,
        t.worst_transverse,
        t.worst_tangent,
        t.worst_on_curve,
        start.elapsed()
    );
    for f in t.failures.iter().filter(|f| !f.starts_with("overlap")) {
        let name = f.split(':').next().unwrap_or("");
        for part in f.split("; ").filter(|p| !p.starts_with("crossing")) {
            eprintln!("  {name}: {}", part.trim_start_matches(name));
        }
    }
    // No reference point is reported twice, and a tangential contact is not
    // displaced along its tangent by up to the square root of the residual
    // allowance (was 9.3e-4 on this seed family).
    assert_eq!(t.duplicates, 0);
    assert!(t.worst_tangent <= 2e-5, "{:e}", t.worst_tangent);
    // Coincident arcs are one overlap, not a point every sample spacing; the
    // shallow line/circle secant is found across the piece joint; crossings
    // at the ends of degree-8/9 graphs converge on the exact curve (were
    // 1.3e-5 off on a polyline through the preview).
    assert_eq!(t.clouds, 0);
    assert_eq!(t.misses, 0);
    assert_eq!(t.spurious, 0);
    assert!(t.worst_transverse <= 1e-7, "{:e}", t.worst_transverse);
}

#[test]
fn tangent_just_past_a_piece_joint_is_one_exact_point() {
    // The rational circle's quarter pieces join at multiples of pi/2. A line
    // tangent just past the joint at pi/2 also passes within the residual
    // allowance of the previous piece's clamped end, about r * delta away
    // along the tangent. That clamped end used to be reported as a second,
    // displaced point.
    let r = 2.;
    for delta in [1e-3, 2e-3, -2e-3] {
        let theta = PI / 2. + delta;
        let touch = [r * theta.cos(), r * theta.sin(), 0.];
        let dir = [-theta.sin(), theta.cos(), 0.];
        let a = curve(CurveGeometry::circle([0.; 3], [0., 0., 1.], r).unwrap());
        let b = curve(CurveGeometry::nurbs(
            NurbsCurve::polyline(
                vec![
                    std::array::from_fn(|i| touch[i] - 3. * dir[i]),
                    std::array::from_fn(|i| touch[i] + 2. * dir[i]),
                ],
                false,
            )
            .unwrap(),
        ));
        for (x, y) in [(&a, &b), (&b, &a)] {
            let hits = kb::curve_curve(x, y, &|| false).unwrap();
            assert_eq!(hits.len(), 1, "delta {delta}: {hits:?}");
            assert!(dist(hits[0], touch) <= 1e-6, "delta {delta}: {hits:?}");
        }
    }
}

/// Both orders: exactly one overlap whose ends match `want` (either order)
/// within 1e-7, no isolated point, and the point API returns only the two
/// ends. Returns the worst end error.
fn overlap_check(
    failures: &mut Vec<String>,
    name: &str,
    a: &CurveGeometry,
    b: &CurveGeometry,
    want: [P; 2],
) -> f64 {
    let (ca, cb) = (curve(a.clone()), curve(b.clone()));
    let mut worst = 0f64;
    let pair_error = |x: [P; 2]| {
        let straight = dist(x[0], want[0]).max(dist(x[1], want[1]));
        let crossed = dist(x[0], want[1]).max(dist(x[1], want[0]));
        straight.min(crossed)
    };
    for (x, y) in [(&ca, &cb), (&cb, &ca)] {
        let report = kb::curve_curve_report(x, y, &|| false).unwrap();
        if report.overlaps.len() != 1 || !report.points.is_empty() {
            failures.push(format!(
                "{name}: {} overlaps and {} points",
                report.overlaps.len(),
                report.points.len()
            ));
            continue;
        }
        let o = &report.overlaps[0];
        let e = pair_error([o.start, o.end]);
        worst = worst.max(e);
        let points = kb::curve_curve(x, y, &|| false).unwrap();
        let ends_only = match points[..] {
            [p, q] => pair_error([p, q]) <= 1e-7,
            [p] => dist(want[0], want[1]) <= 1e-4 && dist(p, want[0]) <= 1e-7,
            _ => false,
        };
        if e > 1e-7 || !ends_only {
            failures.push(format!("{name}: ends {o:?} vs {want:?}, points {points:?}"));
        }
    }
    worst
}

fn unit(v: P) -> P {
    let n = dist(v, [0.; 3]);
    v.map(|x| x / n)
}

#[test]
fn coincident_arcs_segments_and_nurbs_spans_are_one_overlap_each() {
    let mut rng = Rng(0x0b0e_57a7);
    let mut failures = Vec::new();
    let mut worst = 0f64;
    let mut cases = 0;
    for case in 0..120 {
        let m = Motion::random(&mut rng, if case % 2 == 0 { 10. } else { 1000. });
        let r = rng.range(0.5, 5.);
        let c = [rng.range(-1., 1.), rng.range(-1., 1.), 0.];
        let at = |t: f64| m.apply([c[0] + r * t.cos(), c[1] + r * t.sin(), 0.]);
        // Two arcs of one circle with one common stretch of >= 0.05 rad
        // (sweeps add up to less than a turn), B in either direction.
        let sa = rng.range(0.3, 1.6 * PI);
        let a0 = rng.range(-PI, PI);
        let sb = rng.range(0.3, 2. * PI - sa - 0.1);
        let b0 = a0 + rng.range(-sb + 0.05, sa - 0.05);
        let b = if case % 2 == 0 {
            arc(c, r, b0, sb, &m)
        } else {
            arc(c, r, b0 + sb, -sb, &m)
        };
        let want = [at(a0.max(b0)), at((a0 + sa).min(b0 + sb))];
        worst = worst.max(overlap_check(
            &mut failures,
            &format!("arcs #{case}"),
            &arc(c, r, a0, sa, &m),
            &b,
            want,
        ));
        // The whole circle against one of its arcs, often across its seam.
        worst = worst.max(overlap_check(
            &mut failures,
            &format!("circle-arc #{case}"),
            &circle(c, r, &m),
            &b,
            [at(b0), at(b0 + sb)],
        ));
        // Collinear segments, alone and as one span of a kinked polyline.
        let d = unit(std::array::from_fn(|_| rng.range(-1., 1.)));
        let o = m.apply([0.; 3]);
        let along = |s: f64| std::array::from_fn(|i| o[i] + d[i] * s);
        let (s0, s1) = (rng.range(-3., 0.), rng.range(0.5, 3.));
        let t0 = rng.range(s0 - 1., s1 - 0.05);
        let t1 = rng.range(t0.max(s0) + 0.05, s1 + 1.);
        let seg_b = if case % 3 == 0 {
            vec![along(t1), along(t0)]
        } else {
            vec![along(t0), along(t1)]
        };
        let off = unit(intersection_normal(d));
        let kink = |s: f64, h: f64| std::array::from_fn(|i| along(s)[i] + off[i] * h);
        let polyline = |p: Vec<P>| CurveGeometry::nurbs(NurbsCurve::polyline(p, false).unwrap());
        let want = [along(s0.max(t0)), along(s1.min(t1))];
        worst = worst.max(overlap_check(
            &mut failures,
            &format!("segments #{case}"),
            &polyline(vec![along(s0), along(s1)]),
            &polyline(seg_b.clone()),
            want,
        ));
        worst = worst.max(overlap_check(
            &mut failures,
            &format!("kinked polyline #{case}"),
            &polyline(vec![
                kink(s0 - 1., 1.),
                along(s0),
                along(s1),
                kink(s1 + 1., -1.),
            ]),
            &polyline(seg_b),
            want,
        ));
        // A rational cubic and an exact sub-span of it (identical NURBS span).
        let points: Vec<P> = (0..6)
            .map(|i| m.apply([i as f64, rng.range(-2., 2.), rng.range(-2., 2.)]))
            .collect();
        let weights = (0..6).map(|_| rng.range(0.5, 2.)).collect();
        let knots = vec![0., 0., 0., 0., 0.3, 0.6, 1., 1., 1., 1.];
        let nurbs = NurbsCurve::new(3, points, weights, knots).unwrap();
        let lo = rng.range(0.02, 0.6);
        let hi = rng.range(lo + 0.05, 0.98);
        let span = CurveGeometry::nurbs_on_interval(nurbs.clone(), [lo, hi]).unwrap();
        let span = if case % 2 == 0 { span } else { span.reversed() };
        worst = worst.max(overlap_check(
            &mut failures,
            &format!("nurbs span #{case} [{lo}, {hi}]"),
            &CurveGeometry::nurbs(nurbs.clone()),
            &span,
            [nurbs.point(lo).unwrap(), nurbs.point(hi).unwrap()],
        ));
        cases += 5;
    }
    eprintln!("overlaps: {cases} cases, worst end error {worst:e}");
    for f in &failures {
        eprintln!("  {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
}

/// Any unit vector perpendicular to `d`.
fn intersection_normal(d: P) -> P {
    let helper = if d[0].abs() < 0.9 {
        [1., 0., 0.]
    } else {
        [0., 1., 0.]
    };
    let k = helper[0] * d[0] + helper[1] * d[1] + helper[2] * d[2];
    std::array::from_fn(|i| helper[i] - k * d[i])
}

#[test]
fn closed_curves_coinciding_everywhere_are_one_closed_overlap() {
    // The same circle with its seam moved: no point cloud, one closed overlap.
    let m = Motion {
        r: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        t: [3., -2., 1.],
    };
    for seam in [0.4, 2.5, -1.] {
        let a = curve(circle([0.; 3], 2., &m));
        let b = curve(arc([0.; 3], 2., seam, TAU, &m));
        for (x, y) in [(&a, &b), (&b, &a)] {
            let report = kb::curve_curve_report(x, y, &|| false).unwrap();
            assert_eq!(report.overlaps.len(), 1, "{report:?}");
            assert!(report.overlaps[0].closed, "{report:?}");
            assert!(report.points.is_empty(), "{report:?}");
            assert_eq!(kb::curve_curve(x, y, &|| false).unwrap().len(), 1);
        }
    }
}

#[test]
fn shallow_secants_across_piece_joints_find_both_crossings() {
    // A line cutting a shallow cap off a circle near one of its quarter-piece
    // joints: both crossings can share one pair of dense segments, and the
    // seeds of the neighbouring piece stop at the joint. The search now
    // continues across the joint instead of dropping that candidate.
    let mut rng = Rng(0x05a1_10e5);
    let mut t = Tally::default();
    for case in 0..240 {
        let m = Motion::random(&mut rng, if case % 2 == 0 { 10. } else { 1000. });
        let r = rng.range(0.5, 5.);
        let joint = (case % 4) as f64 * PI / 2.;
        let theta = joint + rng.range(-0.08, 0.08);
        let half = rng.range(3e-3, 4e-2);
        let h = r * half.cos();
        let (n, d) = ([theta.cos(), theta.sin()], [-theta.sin(), theta.cos()]);
        let at = |s: f64| [n[0] * h + d[0] * s, n[1] * h + d[1] * s, 0.];
        let x = r * half.sin();
        let expected = [(m.apply(at(x)), false), (m.apply(at(-x)), false)];
        // A full turn from angle 0: quarter-piece joints at multiples of pi/2.
        let circle = arc([0.; 3], r, 0., TAU, &m);
        let line = CurveGeometry::nurbs(
            NurbsCurve::polyline(vec![m.apply(at(-2. * r)), m.apply(at(2. * r))], false).unwrap(),
        );
        check(
            &mut t,
            &format!("shallow #{case} theta={theta} half={half}"),
            &line,
            &circle,
            &expected,
        );
    }
    for f in &t.failures {
        eprintln!("  {f}");
    }
    eprintln!("shallow secants: {t:?}");
    assert_eq!((t.misses, t.duplicates, t.spurious), (0, 0, 0));
    assert!(t.worst_transverse <= 1e-7, "{:e}", t.worst_transverse);
}

#[test]
fn crossings_of_curves_above_degree_seven_lie_on_the_exact_curve() {
    // Degree 7 to 12 graphs through both ends of the axis. Above the spline
    // kernel's degree 7 the curve used to be intersected as a polyline
    // through its preview: crossings were about 1e-5 off the exact curve
    // (the 1.3e-5 degree-8 case of the property oracle) or missed. Every hit
    // must now lie on both exact curves, and the end roots (end controls
    // exactly on the axis) must be exact. Interior roots of a graph built
    // from prescribed roots carry the construction's own round-off, so they
    // are only matched.
    let mut rng = Rng(0x00de_9ee5);
    let (mut cases, mut worst_end, mut worst_off) = (0, 0f64, 0f64);
    let mut failures = Vec::new();
    for case in 0..240 {
        let m = Motion::random(&mut rng, if case % 2 == 0 { 10. } else { 1000. });
        let degree = 7 + case % 6;
        let mut roots: Vec<f64> = (0..degree).map(|_| rng.range(0.05, 0.95)).collect();
        roots[0] = 0.;
        roots[1] = 1.;
        roots.sort_by(f64::total_cmp);
        if roots.windows(2).any(|w| w[1] - w[0] < 0.02) {
            continue;
        }
        let value = |t: f64| roots.iter().map(|r| t - r).product::<f64>();
        let amplitude = (0..=4000)
            .map(|i| value(i as f64 / 4000.).abs())
            .fold(0., f64::max);
        let g = graph(&roots, rng.range(0.5, 4.) / amplitude);
        let mut points = g.control_points();
        let last = points.len() - 1;
        (points[0][1], points[last][1]) = (0., 0.);
        let g = NurbsCurve::bezier(points).unwrap();
        let (ga, gb) = (moved(g, &m), line([-0.25, 0., 0.], [1.25, 0., 0.], &m));
        let (ca, cb) = (curve(ga.clone()), curve(gb.clone()));
        let ends = [m.apply([0.; 3]), m.apply([1., 0., 0.])];
        for (x, y) in [(&ca, &cb), (&cb, &ca)] {
            let hits = kb::curve_curve(x, y, &|| false).unwrap();
            let nearest = |p: P| {
                hits.iter()
                    .map(|&h| dist(h, p))
                    .fold(f64::INFINITY, f64::min)
            };
            for e in ends {
                worst_end = worst_end.max(nearest(e));
            }
            let missed = roots
                .iter()
                .filter(|&&r| nearest(m.apply([r, 0., 0.])) > 1e-5)
                .count();
            let off = hits
                .iter()
                .map(|&h| {
                    [&ga, &gb]
                        .iter()
                        .map(|g| {
                            let u = g.closest_parameter(h, &|| false).unwrap();
                            dist(g.point(u).unwrap(), h)
                        })
                        .fold(0., f64::max)
                })
                .fold(0., f64::max);
            worst_off = worst_off.max(off);
            if hits.len() != roots.len()
                || missed > 0
                || off > 1e-7
                || ends.iter().any(|&e| nearest(e) > 1e-9)
            {
                failures.push(format!("degree {degree} #{case}: {hits:?} for {roots:?}"));
            }
        }
        cases += 1;
    }
    eprintln!(
        "high degree: {cases} cases, worst end crossing {worst_end:e}, worst off-curve {worst_off:e}"
    );
    for f in &failures {
        eprintln!("  {f}");
    }
    assert!(cases >= 60, "{cases}");
    assert!(failures.is_empty(), "{} failures", failures.len());
}

#[test]
fn curve_curve_node_refuses_coincident_arcs_like_linear_overlaps() {
    // The node's point-only contract refuses overlaps (#950). Arcs of one
    // circle and identical NURBS spans used to slip through as a cloud.
    use nodes::model::{NodeKind, Value};
    let m = Motion {
        r: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        t: [0.; 3],
    };
    let value = |g: CurveGeometry| Value::Curve(std::sync::Arc::new(curve(g)));
    let a = value(arc([0.; 3], 2., 0., PI, &m));
    let b = value(arc([0.; 3], 2., PI / 2., PI, &m));
    let apart = value(arc([0.; 3], 2., PI * 1.2, 0.5, &m));
    for kind in [
        NodeKind::ExactCurveCurve,
        NodeKind::ExactCurveCurveParamA,
        NodeKind::ExactCurveCurveEventKind,
    ] {
        for (x, y) in [(&a, &b), (&b, &a)] {
            let error = nodes::nurbs_nodes::run(kind, &[x, y], &|| false).unwrap_err();
            assert!(error.contains("重複"), "{error}");
        }
        // Arcs of one circle that only meet nowhere stay a plain result.
        assert!(
            nodes::nurbs_nodes::run(kind, &[&a, &apart], &|| false)
                .unwrap()
                .is_empty()
        );
    }
}
