//! Property test of NURBS closest-point projection against an independent
//! reference: a dense normalized-UV grid evaluated through the public
//! `NurbsSurface::evaluate`, then every discrete local minimum of the grid is
//! polished by a bounded compass search that uses point values only. The
//! reference shares no code with the branch and bound or `improve`.
use super::*;

/// SplitMix64: deterministic, dependency free.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        (b - a).mul_add(self.unit(), a)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn clamped_knots(rng: &mut Rng, n: usize, p: usize) -> Vec<f64> {
    let (lo, hi) = (rng.range(-3., 3.), 0.);
    let hi = lo + rng.range(0.5, 4.) + hi;
    let mut inner: Vec<f64> = (0..n - p - 1).map(|_| rng.range(lo, hi)).collect();
    inner.sort_by(f64::total_cmp);
    // Occasionally repeat an interior knot (multiplicity <= p).
    if inner.len() >= 2 && p >= 2 && rng.below(3) == 0 {
        let i = rng.below(inner.len() - 1);
        inner[i + 1] = inner[i];
    }
    let mut k = vec![lo; p + 1];
    k.extend(inner);
    k.extend(vec![hi; p + 1]);
    k
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Wavy,
    /// Whole u=0 edge collapsed to one apex (cone / sphere pole).
    Pole,
    /// Both u edges collapsed (sphere-like, two poles).
    TwoPoles,
    /// Geometrically closed seam in u (first column == last column).
    Seam,
}

fn random_surface(rng: &mut Rng, kind: Kind) -> NurbsSurface {
    let pu = 1 + rng.below(6);
    let pv = 1 + rng.below(6);
    let nu = pu + 1 + rng.below(5);
    let nv = pv + 1 + rng.below(5);
    let ku = clamped_knots(rng, nu, pu);
    let kv = clamped_knots(rng, nv, pv);
    let amplitude = rng.range(0.1, 3.);
    let mut points = Vec::with_capacity(nu * nv);
    let mut weights = Vec::with_capacity(nu * nv);
    let rational = rng.below(3) != 0;
    let wide = rng.below(4) == 0;
    for i in 0..nu {
        for j in 0..nv {
            let (x, y) = (i as f64 / (nu - 1) as f64, j as f64 / (nv - 1) as f64);
            let p = match kind {
                Kind::Wavy => [
                    4. * x + rng.range(-0.3, 0.3),
                    4. * y + rng.range(-0.3, 0.3),
                    amplitude * rng.range(-1., 1.),
                ],
                Kind::Pole | Kind::TwoPoles | Kind::Seam => {
                    // Revolve a random profile around z.
                    let a = std::f64::consts::TAU * y;
                    let r = match kind {
                        Kind::Pole => 3. * x,
                        Kind::TwoPoles => 3. * (std::f64::consts::PI * x).sin(),
                        _ => 1. + 2. * x,
                    } * rng.range(0.7, 1.3);
                    let z = match kind {
                        Kind::TwoPoles => -3. * (std::f64::consts::PI * x).cos(),
                        _ => 4. * x,
                    };
                    [r * a.cos(), r * a.sin(), z + rng.range(-0.2, 0.2)]
                }
            };
            points.push(p);
            let w = if !rational {
                1.
            } else if wide {
                10_f64.powf(rng.range(-1.5, 1.5))
            } else {
                rng.range(0.3, 3.)
            };
            weights.push(w);
        }
    }
    let collapse = |points: &mut Vec<Point3>, i: usize| {
        let apex = points[i * nv];
        for j in 0..nv {
            points[i * nv + j] = apex;
        }
    };
    match kind {
        Kind::Pole => collapse(&mut points, 0),
        Kind::TwoPoles => {
            collapse(&mut points, 0);
            collapse(&mut points, nu - 1);
        }
        Kind::Seam => {
            // Revolution is along v (index j); close it exactly.
            for i in 0..nu {
                points[i * nv + nv - 1] = points[i * nv];
                weights[i * nv + nv - 1] = weights[i * nv];
            }
        }
        Kind::Wavy => {}
    }
    NurbsSurface::new(nu, nv, pu, pv, ku, kv, points, weights).unwrap()
}

fn distance(s: &NurbsSurface, q: Point3, uv: [f64; 2]) -> f64 {
    length(sub(s.evaluate(uv[0], uv[1]).unwrap().point, q))
}

/// Dense grid plus compass polishing of every discrete local minimum.
fn reference(s: &NurbsSurface, q: Point3) -> (f64, [f64; 2]) {
    const N: usize = 96;
    let grid: Vec<f64> = (0..=N)
        .flat_map(|i| {
            (0..=N).map(move |j| {
                let uv = [i as f64 / N as f64, j as f64 / N as f64];
                (uv, ())
            })
        })
        .map(|(uv, ())| distance(s, q, uv))
        .collect();
    let at = |i: usize, j: usize| grid[i * (N + 1) + j];
    let mut starts = Vec::new();
    for i in 0..=N {
        for j in 0..=N {
            let d = at(i, j);
            let mut local = true;
            for (di, dj) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, 1),
                (-1, 1),
                (1, -1),
            ] {
                let (a, b) = (i as isize + di, j as isize + dj);
                if a >= 0 && b >= 0 && a <= N as isize && b <= N as isize {
                    if at(a as usize, b as usize) < d {
                        local = false;
                    }
                }
            }
            if local {
                starts.push((d, [i as f64 / N as f64, j as f64 / N as f64]));
            }
        }
    }
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    starts.truncate(12);
    let mut best = (f64::INFINITY, [0.; 2]);
    for (mut d, mut uv) in starts {
        let mut step = 1. / N as f64;
        let mut evals = 0;
        while step > 1e-15 && evals < 20_000 {
            let mut moved = false;
            for dir in [
                [1., 0.],
                [-1., 0.],
                [0., 1.],
                [0., -1.],
                [1., 1.],
                [-1., -1.],
                [1., -1.],
                [-1., 1.],
            ] {
                let c = [
                    (uv[0] + step * dir[0]).clamp(0., 1.),
                    (uv[1] + step * dir[1]).clamp(0., 1.),
                ];
                evals += 1;
                let e = distance(s, q, c);
                if e < d {
                    (d, uv, moved) = (e, c, true);
                    break;
                }
            }
            if !moved {
                step *= 0.5;
            }
        }
        if d < best.0 {
            best = (d, uv);
        }
    }
    best
}

fn random_query(rng: &mut Rng, s: &NurbsSurface) -> (&'static str, Point3) {
    let uv = [rng.unit(), rng.unit()];
    let snap = |t: f64, r: &mut Rng| match r.below(5) {
        0 => 0.,
        1 => 1.,
        _ => t,
    };
    let sample = s.evaluate(uv[0], uv[1]).unwrap();
    let p = sample.point;
    let dir = {
        let d = [rng.range(-1., 1.), rng.range(-1., 1.), rng.range(-1., 1.)];
        let l = length(d).max(1e-9);
        d.map(|x| x / l)
    };
    match rng.below(6) {
        0 => {
            let uv = [snap(uv[0], rng), snap(uv[1], rng)];
            ("on", s.evaluate(uv[0], uv[1]).unwrap().point)
        }
        1 => {
            let n = sample.normal().unwrap_or(dir);
            let h = rng.range(-0.5, 0.5);
            ("normal", std::array::from_fn(|i| p[i] + h * n[i]))
        }
        2 => {
            let h = rng.range(0.01, 2.);
            ("near", std::array::from_fn(|i| p[i] + h * dir[i]))
        }
        3 => {
            let h = 10_f64.powf(rng.range(1., 4.));
            ("far", std::array::from_fn(|i| p[i] + h * dir[i]))
        }
        4 => {
            // Near a corner or an edge, outside the patch.
            let uv = [snap(uv[0], rng), snap(uv[1], rng)];
            let c = s.evaluate(uv[0], uv[1]).unwrap().point;
            let h = rng.range(0.01, 3.);
            ("edge", std::array::from_fn(|i| c[i] + h * dir[i]))
        }
        _ => (
            "box",
            [rng.range(-2., 6.), rng.range(-2., 6.), rng.range(-4., 4.)],
        ),
    }
}

/// Seeds whose cases are reported. Returns (worst normalized excess, count of
/// failures, cases, seconds in projection).
fn sweep(cases: usize, seed: u64, verbose: bool) -> (f64, usize, usize, f64) {
    let mut rng = Rng(seed);
    let kinds = [Kind::Wavy, Kind::Pole, Kind::TwoPoles, Kind::Seam];
    let mut worst = 0_f64;
    let mut failures = 0;
    let mut seconds = 0.;
    for case in 0..cases {
        let kind = kinds[case % kinds.len()];
        let surface = random_surface(&mut rng, kind);
        let (label, q) = random_query(&mut rng, &surface);
        let wrapped = Surface::nurbs(surface.clone());
        let start = std::time::Instant::now();
        let point = wrapped.closest_point_cancellable(q, &|| false).unwrap();
        let uv = wrapped
            .closest_nurbs_uv_cancellable(q, &|| false)
            .unwrap()
            .unwrap();
        seconds += start.elapsed().as_secs_f64();
        let got = length(sub(point, q));
        // The UV output must name the returned point.
        let on_uv = surface.evaluate(uv[0], uv[1]).unwrap().point;
        let (want, ref_uv) = reference(&surface, q);
        // Scale: surface size plus query distance; accuracy target is
        // relative to it.
        let scale = 10_f64.max(want);
        let excess = (got - want) / scale;
        let uv_gap = length(sub(on_uv, point)) / scale;
        let bad = excess > 1e-9 || uv_gap > 1e-9;
        worst = worst.max(excess).max(uv_gap);
        if bad {
            failures += 1;
        }
        if bad && verbose {
            println!(
                "case {case} {kind:?}/{label}: got {got:.15e} want {want:.15e} excess {excess:.3e} uv_gap {uv_gap:.3e} uv {uv:?} ref_uv {ref_uv:?} q {q:?}"
            );
        }
    }
    (worst, failures, cases, seconds)
}

#[test]
fn random_rational_surfaces_match_dense_reference() {
    let cases = std::env::var("NODES_PROJ_CASES")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(240);
    let (worst, failures, cases, seconds) = sweep(cases, 0x5EED_0025, true);
    println!(
        "closest-point property: cases={cases} failures={failures} worst_rel_excess={worst:.3e} projection_ms_per_query={:.3}",
        seconds * 1e3 / cases as f64
    );
    assert_eq!(failures, 0, "worst relative excess {worst:e}");
}

fn sphere_octant() -> NurbsSurface {
    // Exact rational octant of radius 2 with a pole at v = 1.
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let mut points = Vec::new();
    let mut weights = Vec::new();
    for (x, y, wu) in [(1., 0., 1.), (1., 1., w), (0., 1., 1.)] {
        for (rho, z, wv) in [(2., 0., 1.), (2., 2., w), (0., 2., 1.)] {
            points.push([rho * x, rho * y, z]);
            weights.push(wu * wv);
        }
    }
    let k = vec![0., 0., 0., 1., 1., 1.];
    NurbsSurface::new(3, 3, 2, 2, k.clone(), k, points, weights).unwrap()
}

#[test]
fn far_and_polar_sphere_queries_converge_to_the_radial_foot() {
    // Gauss-Newton alone overshoots by about distance / radius here, so the
    // old refinement stopped short of the radial foot point.
    let surface = Surface::nurbs(sphere_octant());
    for (direction, distance) in [
        ([1., 2., 3.], 1e3),
        ([3., 1., 0.5], 50.),
        ([1., 1., 40.], 1e4),
        ([2., 1., 1.], 2.5),
        ([1e-7, 2e-7, 1.], 7.),
    ] {
        let len = length(direction);
        let unit = direction.map(|x| x / len);
        let query = unit.map(|x| x * distance);
        let expected = unit.map(|x| x * 2.);
        let point = surface.closest_point_cancellable(query, &|| false).unwrap();
        let error = length(sub(point, expected));
        let excess = length(sub(point, query)) - (distance - 2.);
        assert!(
            error <= 1e-9 && excess <= 1e-12 * distance,
            "{direction:?} at {distance}: {point:?} error {error:e} excess {excess:e}"
        );
    }
}

#[test]
fn far_query_over_one_wrapped_cell_finds_the_global_basin() {
    // One Bezier cell whose v rows trace a closed degree-6 loop (first ==
    // last control): seen from far away the whole cell is small against
    // the distance, which the old leaf test took as a single basin.
    let mut points = Vec::new();
    for i in 0..2 {
        for j in 0..7 {
            let a = std::f64::consts::TAU * f64::from(j) / 6.;
            let r = 3. + f64::from(j % 2);
            points.push([r * a.cos(), r * a.sin(), 4. * f64::from(i)]);
        }
    }
    let k = |p: usize| {
        let mut k = vec![0.; p + 1];
        k.extend(vec![1.; p + 1]);
        k
    };
    let surface = NurbsSurface::new(2, 7, 1, 6, k(1), k(6), points, vec![1.; 14]).unwrap();
    let wrapped = Surface::nurbs(surface.clone());
    for query in [
        [92.75, -170.35, 205.2],
        [-300., 10., -40.],
        [0.5, 250., 2.],
        [40., 41., 3.],
    ] {
        let point = wrapped.closest_point_cancellable(query, &|| false).unwrap();
        let (want, _) = reference(&surface, query);
        let got = length(sub(point, query));
        assert!(
            got - want <= 1e-10 * want,
            "{query:?}: {got:.15e} > {want:.15e}"
        );
    }
}
