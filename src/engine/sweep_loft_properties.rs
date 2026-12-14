//! Deterministic randomized properties for the mesh Pipe, Sweep and Loft nodes and the
//! exact Sweep1, Sweep2, Loft and Pipe operations: they never panic or hang, capped
//! results are closed and consistently oriented, cross-sections keep the profile shape,
//! frames do not twist (rotation-minimizing, with a closed rail's closing twist spread
//! evenly) and closed loft sections are matched seam to seam.
use super::loft;
use crate::model::{Curve, Mesh, NodeKind, Value};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f64) as usize).min(n - 1)
    }
}

type P = [f64; 3];
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: P) -> P {
    let l = len(a);
    [a[0] / l, a[1] / l, a[2] / l]
}
fn axpy(p: P, s: f64, v: P) -> P {
    [p[0] + s * v[0], p[1] + s * v[1], p[2] + s * v[2]]
}

/// Rotation of `v` taking unit `a` onto unit `b` about `a x b` (minimal rotation).
fn transport(v: P, a: P, b: P) -> P {
    let axis = cross(a, b);
    let s = len(axis);
    let c = dot(a, b);
    if s < 1e-15 {
        return v;
    }
    let k = [axis[0] / s, axis[1] / s, axis[2] / s];
    let kv = cross(k, v);
    let kd = dot(k, v);
    [
        v[0] * c + kv[0] * s + k[0] * kd * (1. - c),
        v[1] * c + kv[1] * s + k[1] * kd * (1. - c),
        v[2] * c + kv[2] * s + k[2] * kd * (1. - c),
    ]
}

/// Random rail: smooth wiggles, straight runs, sharp kinks; optionally closed.
fn random_rail(rng: &mut Rng, closed: bool) -> Vec<P> {
    let n = 4 + rng.below(28);
    let mut out = Vec::with_capacity(n);
    if closed {
        // A closed space curve (torus-knot-like) with random harmonics.
        let (a, b, c) = (
            rng.range(20., 60.),
            rng.range(0., 15.),
            rng.range(-20., 20.),
        );
        let (p, q) = (1 + rng.below(3), 1 + rng.below(4));
        let n = n.max(6);
        for k in 0..n {
            let t = TAU * k as f64 / n as f64;
            let r = a + b * (q as f64 * t).cos();
            out.push([r * t.cos(), r * t.sin(), c * (p as f64 * t).sin()]);
        }
        return out;
    }
    let mut p = [0.; 3];
    let mut d = unit([rng.range(-1., 1.), rng.range(-1., 1.), rng.range(0.2, 1.)]);
    out.push(p);
    while out.len() < n {
        match rng.below(3) {
            // Straight run.
            0 => {}
            // High-curvature turn up to 150 degrees (a kink).
            1 => {
                let side = unit(cross(d, [rng.range(-1., 1.), rng.range(-1., 1.), 1.]));
                let angle = rng.range(0.5, 2.6);
                d = unit(axpy(
                    [d[0] * angle.cos(), d[1] * angle.cos(), d[2] * angle.cos()],
                    angle.sin(),
                    side,
                ));
            }
            // Gentle bend.
            _ => {
                let side = unit(cross(d, [rng.range(-1., 1.), 1., rng.range(-1., 1.)]));
                d = unit(axpy(d, rng.range(0.05, 0.4), side));
            }
        }
        p = axpy(p, rng.range(4., 30.), d);
        out.push(p);
    }
    out
}

/// Random simple star polygon (non-convex in general), asymmetric, random winding.
fn random_profile(rng: &mut Rng, scale: f64) -> Vec<[f64; 2]> {
    let m = 5 + rng.below(12);
    let mut out: Vec<[f64; 2]> = (0..m)
        .map(|k| {
            let t = TAU * (k as f64 + rng.range(-0.3, 0.3)) / m as f64;
            let r = scale * rng.range(0.35, 1.);
            [r * t.cos(), r * t.sin()]
        })
        .collect();
    if rng.next() < 0.5 {
        out.reverse();
    }
    out
}

fn curve(points: Vec<P>, closed: bool) -> Curve {
    Curve {
        points,
        closed,
        geometry: None,
    }
}

/// Directed-edge audit: (every undirected edge used exactly twice, every directed edge once).
fn closed_and_oriented(m: &Mesh) -> (bool, bool) {
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &m.triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    let oriented = directed.values().all(|&c| c == 1);
    let closed = directed
        .iter()
        .all(|(&(a, b), &c)| c + directed.get(&(b, a)).copied().unwrap_or(0) == 2);
    (closed && !directed.is_empty(), oriented)
}

fn volume(m: &Mesh) -> f64 {
    m.triangles
        .iter()
        .map(|t| {
            let [p, q, r] = t.map(|v| m.vertices[v as usize]);
            dot(p, cross(q, r)) / 6.
        })
        .sum()
}

#[derive(Default, Debug)]
struct Tally {
    cases: usize,
    errors: usize,
    panics: usize,
    slow: usize,
    open_or_misoriented: usize,
    shape: usize,
    twist: usize,
    seam: usize,
}

fn guarded<T>(tally: &mut Tally, f: impl FnOnce() -> T) -> Option<T> {
    tally.cases += 1;
    let start = Instant::now();
    let out = catch_unwind(AssertUnwindSafe(f));
    // This is a hang guard, not a benchmark. Each case takes about 0.2 s
    // alone, but the whole test suite runs many test binaries in parallel,
    // and on a busy 4-CPU machine one case took just over 2 s. 20 s still
    // catches a runaway case without depending on how busy the machine is.
    if start.elapsed() > Duration::from_secs(20) {
        tally.slow += 1;
    }
    match out {
        Ok(v) => Some(v),
        Err(_) => {
            tally.panics += 1;
            None
        }
    }
}

/// Pipe: rings are circles of the radius perpendicular to the rail tangent, with
/// rotation-minimizing frames; a closed rail spreads its closing twist evenly.
fn pipe_properties(rng: &mut Rng, tally: &mut Tally) {
    let closed = rng.next() < 0.4;
    let path = random_rail(rng, closed);
    let radius = rng.range(0.5, 3.);
    let sides = 4 * (2 + rng.below(4));
    let caps = rng.next() < 0.7;
    let c = Value::Curve(Arc::new(curve(path.clone(), closed)));
    let (r, s, k) = (
        Value::Number(radius),
        Value::Number(sides as f64),
        Value::Number(caps as u8 as f64),
    );
    let Some(result) = guarded(tally, || {
        crate::nodes_shape::run_item(NodeKind::Pipe, &[&c, &r, &s, &k], &|| false)
    }) else {
        return;
    };
    let Ok(values) = result else {
        tally.errors += 1;
        return;
    };
    let Some(Value::Mesh(mesh)) = values.first() else {
        tally.errors += 1;
        return;
    };
    if caps || closed {
        let (is_closed, oriented) = closed_and_oriented(mesh);
        if !(is_closed && oriented && volume(mesh) > 0.) {
            tally.open_or_misoriented += 1;
        }
    }
    let n = path.len();
    let mut frames = Vec::with_capacity(n);
    let mut bad_shape = false;
    for (i, p) in path.iter().enumerate() {
        let ring = &mesh.vertices[i * sides..(i + 1) * sides];
        let normal = unit(sub(ring[0], *p));
        let binormal = unit(sub(ring[sides / 4], *p));
        let tangent = cross(normal, binormal);
        for v in ring {
            let d = sub(*v, *p);
            if (len(d) - radius).abs() > 1e-9 * (1. + radius) || dot(d, tangent).abs() > 1e-9 {
                bad_shape = true;
            }
        }
        frames.push((tangent, normal));
    }
    tally.shape += bad_shape as usize;
    let steps = if closed { n } else { n - 1 };
    let mut worst: f64 = 0.;
    for i in 0..steps {
        let (t0, n0) = frames[i];
        let (t1, n1) = frames[(i + 1) % n];
        if dot(t0, t1) < -0.99 {
            continue;
        }
        let carried = transport(n0, t0, t1);
        let angle = dot(cross(carried, n1), t1).atan2(dot(carried, n1));
        worst = worst.max(angle.abs());
    }
    let allowed = if closed { PI / n as f64 + 1e-7 } else { 1e-7 };
    if worst > allowed {
        tally.twist += 1;
    }
}

/// Sweep: every ring is a rigid copy of the profile (same pairwise distances).
fn sweep_properties(rng: &mut Rng, tally: &mut Tally) {
    let closed = rng.next() < 0.4;
    let path = random_rail(rng, closed);
    let scale = rng.range(0.5, 4.);
    let profile = random_profile(rng, scale);
    let seam = rng.below(profile.len());
    let mut lifted: Vec<P> = profile.iter().map(|q| [q[0], q[1], 0.]).collect();
    lifted.rotate_left(seam);
    let pc = Value::Curve(Arc::new(curve(lifted.clone(), true)));
    let rc = Value::Curve(Arc::new(curve(path.clone(), closed)));
    let Some(result) = guarded(tally, || {
        crate::nodes_shape::run_item(NodeKind::Sweep, &[&pc, &rc], &|| false)
    }) else {
        return;
    };
    let Ok(values) = result else {
        tally.errors += 1;
        return;
    };
    let Some(Value::Mesh(mesh)) = values.first() else {
        tally.errors += 1;
        return;
    };
    if closed {
        let (is_closed, oriented) = closed_and_oriented(mesh);
        if !(is_closed && oriented && volume(mesh) > 0.) {
            tally.open_or_misoriented += 1;
        }
    }
    let m = lifted.len();
    let same = |ring: &[P], reversed: bool| {
        (0..m).all(|a| {
            (0..m).all(|b| {
                let (pa, pb) = if reversed {
                    (lifted[m - 1 - a], lifted[m - 1 - b])
                } else {
                    (lifted[a], lifted[b])
                };
                (len(sub(ring[a], ring[b])) - len(sub(pa, pb))).abs() < 1e-8
            })
        })
    };
    let bad = (0..path.len()).any(|i| {
        let ring = &mesh.vertices[i * m..(i + 1) * m];
        !(same(ring, false) || same(ring, true))
    });
    tally.shape += bad as usize;
}

/// Loft: closed sections in varying orientation, seam position and winding (incl.
/// nearly coincident neighbours) must be joined point-for-point, capped closed.
fn loft_properties(rng: &mut Rng, tally: &mut Tally) {
    let profile = random_profile(rng, 10.);
    let m = profile.len();
    let count = 2 + rng.below(5);
    let mut sections: Vec<Vec<P>> = Vec::new();
    let mut labels: Vec<Vec<usize>> = Vec::new();
    let mut origin = [0.; 3];
    let mut z = [0., 0., 1.];
    let mut x = [1., 0., 0.];
    for _ in 0..count {
        let tilt = unit(axpy(
            z,
            rng.range(-0.6, 0.6),
            [rng.range(-1., 1.), rng.range(-1., 1.), 0.],
        ));
        // Carry the in-plane axis without roll, so the intended matching is unambiguous.
        x = unit(transport(x, z, tilt));
        let y = cross(tilt, x);
        let s = rng.range(0.6, 1.4);
        let mut pts: Vec<P> = profile
            .iter()
            .map(|q| axpy(axpy(origin, s * q[0], x), s * q[1], y))
            .collect();
        let mut ids: Vec<usize> = (0..m).collect();
        let shift = rng.below(m);
        pts.rotate_left(shift);
        ids.rotate_left(shift);
        if rng.next() < 0.3 {
            pts.reverse();
            ids.reverse();
        }
        sections.push(pts);
        labels.push(ids);
        z = tilt;
        let gap = if rng.next() < 0.15 {
            1e-3
        } else {
            rng.range(5., 25.)
        };
        origin = axpy(origin, gap, z);
    }
    let values: Vec<Value> = sections
        .iter()
        .map(|p| Value::Curve(Arc::new(curve(p.clone(), true))))
        .collect();
    let Some(result) = guarded(tally, || loft(&values, true, &|| false)) else {
        return;
    };
    let Ok(mesh) = result else {
        tally.errors += 1;
        return;
    };
    let (is_closed, oriented) = closed_and_oriented(&mesh);
    if !(is_closed && oriented && volume(&mesh) > 0.) {
        tally.open_or_misoriented += 1;
    }
    // Which profile point each output vertex is (vertices are section points reordered).
    let label = |row: usize, v: P| {
        let (k, _) = sections[row]
            .iter()
            .enumerate()
            .map(|(k, p)| (k, len(sub(*p, v))))
            .fold((0, f64::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
        labels[row][k]
    };
    let twisted = (0..count - 1).any(|row| {
        (0..m).any(|j| {
            label(row, mesh.vertices[row * m + j])
                != label(row + 1, mesh.vertices[(row + 1) * m + j])
        })
    });
    tally.seam += twisted as usize;
}

/// Exact kernel operations: no panic, bounded time, closed results with positive volume.
fn exact_properties(rng: &mut Rng, tally: &mut Tally) {
    use crate::kernel_bridge as kb;
    let which = rng.below(4);
    let closed = which != 2 && rng.next() < 0.3;
    let mut path = random_rail(rng, closed);
    path.truncate(if closed { path.len() } else { 6 });
    let rail = curve(path.clone(), closed);
    let profile = random_profile(rng, 2.);
    let start = path[0];
    let t = unit(sub(path[1], path[0]));
    let x = unit(cross(t, [0.3, 0.5, 0.8]));
    let y = cross(t, x);
    let placed: Vec<P> = profile
        .iter()
        .map(|q| axpy(axpy(start, q[0], x), q[1], y))
        .collect();
    let section = curve(placed.clone(), true);
    let stop: &dyn Fn() -> bool = &|| false;
    let Some(result) = guarded(tally, || match which {
        0 => kb::sweep1(&section, &rail, stop),
        1 => crate::kernel_ops::pipe(&rail, rng.range(0.3, 2.), stop),
        2 => {
            let offset: Vec<P> = path.iter().map(|p| axpy(*p, 3., x)).collect();
            let a = axpy(start, -1.5, x);
            let b = axpy(start, 1.5, x);
            let open = curve(vec![a, axpy(axpy(start, 0., x), 1., y), b], false);
            let r1: Vec<P> = path.iter().map(|p| axpy(*p, -1.5, x)).collect();
            let r2: Vec<P> = offset.iter().map(|p| axpy(*p, -1.5, x)).collect();
            kb::sweep2(&open, &curve(r1, false), &curve(r2, false), stop)
        }
        _ => {
            let shifted: Vec<Curve> = (0..3)
                .map(|k| {
                    let mut pts: Vec<P> =
                        placed.iter().map(|p| axpy(*p, 6. * k as f64, t)).collect();
                    let count = pts.len();
                    pts.rotate_left(k * 2 % count);
                    curve(pts, true)
                })
                .collect();
            let refs: Vec<&Curve> = shifted.iter().collect();
            kb::loft(&refs, true, stop)
        }
    }) else {
        return;
    };
    match result {
        Err(e) => {
            eprintln!("exact case {which} refused: {e}");
            tally.errors += 1;
        }
        Ok(b) => {
            if b.is_closed() && !b.volume().is_some_and(|v| v.is_finite() && v > 0.) {
                tally.open_or_misoriented += 1;
            }
            if b.preview()
                .vertices
                .iter()
                .flatten()
                .any(|v| !v.is_finite())
            {
                tally.shape += 1;
            }
        }
    }
}

fn report(name: &str, t: &Tally) {
    eprintln!("{name}: {t:?}");
}

#[test]
fn sweep_pipe_loft_randomized_properties() {
    let started = Instant::now();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut pipe, mut sweep, mut lofts, mut exact) = (
        Tally::default(),
        Tally::default(),
        Tally::default(),
        Tally::default(),
    );
    for _ in 0..300 {
        pipe_properties(&mut rng, &mut pipe);
        sweep_properties(&mut rng, &mut sweep);
        loft_properties(&mut rng, &mut lofts);
    }
    for _ in 0..16 {
        exact_properties(&mut rng, &mut exact);
    }
    report("pipe", &pipe);
    report("sweep", &sweep);
    report("loft", &lofts);
    report("exact", &exact);
    for t in [&pipe, &sweep, &lofts, &exact] {
        assert_eq!(t.panics, 0, "{t:?}");
        assert_eq!(t.slow, 0, "{t:?}");
        assert_eq!(t.open_or_misoriented, 0, "{t:?}");
        assert_eq!(t.shape, 0, "{t:?}");
        assert_eq!(t.twist, 0, "{t:?}");
        assert_eq!(t.seam, 0, "{t:?}");
    }
    // Mesh nodes accept every generated input; only the exact kernel may refuse some.
    assert_eq!(pipe.errors + sweep.errors + lofts.errors, 0);
    // Whole-test hang guard. All cases take about 4 s alone, but under the full
    // parallel suite one run took over 30 s, so this bound is generous on purpose.
    assert!(started.elapsed() < Duration::from_secs(300));
}

/// Regression: a section whose seam starts one point later and runs the other way was
/// joined index-to-index, so the walls crossed through the middle of the loft.
#[test]
fn loft_matches_shifted_and_reversed_seams() {
    let square = |z: f64| -> Vec<P> { vec![[0., 0., z], [10., 0., z], [10., 6., z], [0., 6., z]] };
    let mut top = square(20.);
    top.rotate_left(1);
    top.reverse();
    let values = [square(0.), top]
        .map(|p| Value::Curve(Arc::new(curve(p, true))))
        .to_vec();
    let mesh = loft(&values, true, &|| false).unwrap();
    for j in 0..4 {
        let (a, b) = (mesh.vertices[j], mesh.vertices[4 + j]);
        assert!(len(sub(sub(b, a), [0., 0., 20.])) < 1e-12, "{a:?} -> {b:?}");
    }
    assert_eq!(closed_and_oriented(&mesh), (true, true));
    assert!((volume(&mesh) - 1200.).abs() < 1e-9);
}

/// Regression: a pipe around a closed non-planar rail came back with its frame rotated
/// by the rail's holonomy, all of it in the closing segment.
#[test]
fn closed_pipe_rail_has_no_closing_twist() {
    let n = 24;
    let path: Vec<P> = (0..n)
        .map(|k| {
            let t = TAU * k as f64 / n as f64;
            [30. * t.cos(), 30. * t.sin(), 25. * (2. * t).sin()]
        })
        .collect();
    let c = Value::Curve(Arc::new(curve(path.clone(), true)));
    let (r, s, k) = (Value::Number(2.), Value::Number(8.), Value::Number(1.));
    let out = crate::nodes_shape::run_item(NodeKind::Pipe, &[&c, &r, &s, &k], &|| false).unwrap();
    let Some(Value::Mesh(mesh)) = out.first() else {
        panic!("pipe should give a mesh");
    };
    let frame = |i: usize| {
        let normal = unit(sub(mesh.vertices[i * 8], path[i]));
        let binormal = unit(sub(mesh.vertices[i * 8 + 2], path[i]));
        (cross(normal, binormal), normal)
    };
    let step = |i: usize, j: usize| {
        let ((t0, n0), (t1, n1)) = (frame(i), frame(j));
        let carried = transport(n0, t0, t1);
        dot(cross(carried, n1), t1).atan2(dot(carried, n1))
    };
    let closing = step(n - 1, 0);
    for i in 0..n - 1 {
        assert!(
            (step(i, i + 1) - closing).abs() < 1e-9,
            "uneven twist at {i}"
        );
    }
    assert!(
        closing.abs() <= PI / n as f64 + 1e-12,
        "closing twist {closing}"
    );
}

/// Closed non-planar rails (a trefoil knot, a saddle loop, a tilted circle with a wobble),
/// as smooth periodic cubics and as fine closed polylines, with a dense estimate of each
/// one's length.
fn closed_space_rails() -> Vec<(String, Curve, f64)> {
    use crate::curve_geometry::{CurveGeometry, NurbsCurve};
    /// A named closed curve: the point at an angle, given the tilt.
    type Shape = (&'static str, fn(f64, f64) -> P);
    let tilt = 30f64.to_radians();
    let shapes: [Shape; 3] = [
        ("trefoil", |t, _| {
            [
                10. * (t.sin() + 2. * (2. * t).sin()),
                10. * (t.cos() - 2. * (2. * t).cos()),
                -10. * (3. * t).sin(),
            ]
        }),
        ("saddle", |t, _| {
            let z = 15. * (2. * t).cos() + 8. * (3. * t).sin() + 6. * t.cos();
            [30. * t.cos(), 30. * t.sin(), z]
        }),
        ("wobble", |t, tilt| {
            let (x, y, z) = (
                25. * t.cos() + 3. * (2. * t).cos(),
                25. * t.sin(),
                6. * (3. * t).sin(),
            );
            [
                x,
                y * tilt.cos() - z * tilt.sin(),
                y * tilt.sin() + z * tilt.cos(),
            ]
        }),
    ];
    let stop: &dyn Fn() -> bool = &|| false;
    let mut out = Vec::new();
    for (name, f) in shapes {
        let at =
            |n: usize| -> Vec<P> { (0..n).map(|k| f(TAU * k as f64 / n as f64, tilt)).collect() };
        let ring = |p: &[P]| -> f64 {
            (0..p.len())
                .map(|i| len(sub(p[(i + 1) % p.len()], p[i])))
                .sum()
        };
        // A fine polyline: its own length.
        let fine = at(300);
        out.push((
            format!("{name} polyline"),
            curve(fine.clone(), true),
            ring(&fine),
        ));
        // A periodic cubic through 48 control points on the curve: measured densely.
        let g = CurveGeometry::nurbs(NurbsCurve::uniform(at(48), 3, true).unwrap());
        let [a, b] = g.domain();
        let dense: Vec<P> = (0..20_000)
            .map(|k| g.point(a + (b - a) * k as f64 / 20_000.).unwrap())
            .collect();
        let c = crate::kernel_bridge::curve_value(g, stop).unwrap();
        out.push((format!("{name} cubic"), c, ring(&dense)));
    }
    out
}

/// Regression: the exact Sweep1 and Pipe refused closed non-planar rails (the carried frame
/// came back turned, so the end section could not be sewn to the start). They now close into
/// watertight solids with smooth walls and no caps, whose volume is the section's area times
/// the rail's length.
#[test]
fn exact_sweep_and_pipe_close_round_non_planar_rails() {
    use crate::kernel_bridge as kb;
    let stop: &dyn Fn() -> bool = &|| false;
    for (name, rail, length) in closed_space_rails() {
        let r = 1.5;
        let pipe =
            crate::kernel_ops::pipe(&rail, r, stop).unwrap_or_else(|e| panic!("{name} pipe: {e}"));
        // Sweep1 of a square section square to the rail at its start.
        let p = &rail.points;
        let (start, t) = (p[0], unit(sub(p[1], p[p.len() - 2])));
        let x = unit(cross(t, [0.3, 0.5, 0.8]));
        let y = cross(t, x);
        let h = 1.2;
        let square: Vec<P> = [[-h, -h], [h, -h], [h, h], [-h, h]]
            .iter()
            .map(|q: &[f64; 2]| axpy(axpy(start, q[0], x), q[1], y))
            .collect();
        let sweep = kb::sweep1(&curve(square, true), &rail, stop)
            .unwrap_or_else(|e| panic!("{name} sweep1: {e}"));
        for (what, b, area) in [("pipe", &pipe, PI * r * r), ("sweep1", &sweep, 4. * h * h)] {
            assert!(
                b.is_closed() && b.native_is_closed() && b.mesh_is_watertight(),
                "{name} {what}: not closed"
            );
            let v = b.volume().unwrap();
            let want = area * length;
            assert!(
                (v - want).abs() < 1e-2 * want,
                "{name} {what}: volume {v} vs {want}"
            );
            // Smooth walls in two runs per section curve, sewn at one seam, no caps.
            let faces = b.face_count();
            assert!(faces <= 8 && faces % 2 == 0, "{name} {what}: {faces} faces");
            assert!(
                (0..faces).all(|i| b.body().planar_face(i).is_none()),
                "{name} {what}: a cap"
            );
        }
    }
}
