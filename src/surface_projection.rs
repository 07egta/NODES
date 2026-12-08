//! Independent surface projection. Analytic primitives use closed forms;
//! general NURBS use bounded, multi-start local minimization on native knot cells.
//! The NURBS result is a numerical candidate, not a certified global minimum.
use super::{
    Geometry, NurbsSurface, Point3, R, Sample, Surface, check_cancel, dot, fail, finite, sub,
};

const MAX_STARTS: usize = 32;
const MAX_ITERATIONS: usize = 64;

fn length(v: Point3) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

// Compare squared distances without first subtracting two potentially large,
// nearly equal squared residuals. This is not an exact geometric predicate.
fn better(candidate: Point3, incumbent: Point3, target: Point3) -> bool {
    let a = sub(candidate, target);
    let b = sub(incumbent, target);
    let sum = std::array::from_fn(|i| a[i] + b[i]);
    dot(sub(candidate, incumbent), sum) < 0.
}

#[derive(Clone, Copy)]
struct Cell {
    u: [f64; 2],
    v: [f64; 2],
}

impl Cell {
    fn native(self, uv: [f64; 2]) -> [f64; 2] {
        let native = |bounds: [f64; 2], t: f64| {
            if t == 0. {
                bounds[0]
            } else if t == 1. {
                bounds[1]
            } else {
                (bounds[1] - bounds[0])
                    .mul_add(t, bounds[0])
                    .clamp(bounds[0], bounds[1])
            }
        };
        [native(self.u, uv[0]), native(self.v, uv[1])]
    }

    fn sample(self, surface: &NurbsSurface, uv: [f64; 2]) -> R<Sample> {
        let [u, v] = self.native(uv);
        let mut s = surface.evaluate_native(u, v)?;
        s.du = s.du.map(|x| x * (self.u[1] - self.u[0]));
        s.dv = s.dv.map(|x| x * (self.v[1] - self.v[0]));
        Ok(s)
    }
}

#[derive(Clone, Copy)]
struct Seed {
    cell: Cell,
    uv: [f64; 2],
    sample: Sample,
    distance: f64,
}

// Trial steps are always clipped to the same native knot cell and accepted
// only if the existing geometric objective improves.
fn try_delta(
    surface: &NurbsSurface,
    start: Seed,
    seed: &mut Seed,
    target: Point3,
    delta: [f64; 2],
) -> R<()> {
    if delta.iter().all(|x| x.is_finite()) {
        let scale = 1_f64.max(delta[0].abs()).max(delta[1].abs());
        for i in 0..6 {
            let factor = 0.5_f64.powi(i);
            let uv = std::array::from_fn(|j| {
                (start.uv[j] + delta[j] / scale * factor).clamp(0., 1.)
            });
            if uv == start.uv {
                continue;
            }
            let sample = start.cell.sample(surface, uv)?;
            if better(sample.point, seed.sample.point, target) {
                seed.uv = uv;
                seed.sample = sample;
                break;
            }
        }
    }
    Ok(())
}

fn improve(
    surface: &NurbsSurface,
    mut seed: Seed,
    target: Point3,
    stop: &dyn Fn() -> bool,
) -> R<Seed> {
    let mut radius = 0.25_f64;
    for _ in 0..MAX_ITERATIONS {
        check_cancel(stop)?;
        let start = seed;
        // A zero geometric residual cannot be improved, even at a pole or
        // on a periodic seam. Do not change the selected UV representative.
        if start.sample.point == target {
            break;
        }
        let residual = sub(start.sample.point, target);
        let lu = length(start.sample.du);
        let lv = length(start.sample.dv);
        let mut singular = true;
        if lu > 0. && lv > 0. && lu.is_finite() && lv.is_finite() {
            let a = start.sample.du.map(|x| x / lu);
            let b = start.sample.dv.map(|x| x / lv);
            let correlation = dot(a, b);
            let det = (-correlation).mul_add(correlation, 1.);
            let x = -dot(a, residual);
            let y = -dot(b, residual);
            singular = det <= 1e-12;
            let delta = if !singular {
                // Preserve the established well-conditioned solve.
                Some([
                    (-correlation).mul_add(y, x) / det / lu,
                    (-correlation).mul_add(x, y) / det / lv,
                ])
            } else {
                // Normal equations square the condition number, and 1-c²
                // can round to zero even for two independent columns.
                // Reorthogonalize the second column and solve the triangular
                // system instead. Truly rank-deficient cases fall back below.
                let q: Point3 =
                    std::array::from_fn(|i| (-correlation).mul_add(a[i], b[i]));
                let correction = dot(a, q);
                let q: Point3 =
                    std::array::from_fn(|i| (-correction).mul_add(a[i], q[i]));
                let sine = length(q);
                if sine > 32. * f64::EPSILON && sine.is_finite() {
                    let direction = q.map(|v| v / sine);
                    let along_b = -dot(direction, residual) / sine;
                    let along_a = (-(correlation + correction)).mul_add(along_b, x);
                    Some([along_a / lu, along_b / lv])
                } else {
                    None
                }
            };
            if let Some(delta) = delta {
                // Do not scale a tangential correction by a blocked outward
                // step at a cell edge.
                let outward = |t, d| (t == 0. && d < 0.) || (t == 1. && d > 0.);
                let delta = match (
                    outward(start.uv[0], delta[0]),
                    outward(start.uv[1], delta[1]),
                ) {
                    (true, true) => [0., 0.],
                    (true, false) => [0., y / lv],
                    (false, true) => [x / lu, 0.],
                    (false, false) => delta,
                };
                try_delta(surface, start, &mut seed, target, delta)?;
            }
        }
        // At a collapsed edge or rank-one tangent, a useful single-column
        // correction can still exist. Compare both feasible axis trials
        // from the same initial sample; retain the better geometric point.
        if singular && seed.uv == start.uv {
            for (axis, tangent, len) in [(0, start.sample.du, lu), (1, start.sample.dv, lv)] {
                if len > 0. && len.is_finite() {
                    let direction = tangent.map(|v| v / len);
                    let mut delta = [0.; 2];
                    delta[axis] = -dot(direction, residual) / len;
                    try_delta(surface, start, &mut seed, target, delta)?;
                }
            }
        }
        // Retain the bounded pattern search for curved, singular and
        // constrained minima, but do not evaluate duplicate clipped probes.
        if seed.uv == start.uv {
            let us = [-radius, 0., radius].map(|d| (start.uv[0] + d).clamp(0., 1.));
            let vs = [-radius, 0., radius].map(|d| (start.uv[1] + d).clamp(0., 1.));
            for (i, &u) in us.iter().enumerate() {
                if us[..i].contains(&u) {
                    continue;
                }
                for (j, &v) in vs.iter().enumerate() {
                    if vs[..j].contains(&v) {
                        continue;
                    }
                    let uv = [u, v];
                    if uv == start.uv {
                        continue;
                    }
                    let sample = start.cell.sample(surface, uv)?;
                    if better(sample.point, seed.sample.point, target) {
                        seed.uv = uv;
                        seed.sample = sample;
                    }
                }
            }
            if seed.uv == start.uv {
                radius *= 0.5;
                if radius < 1e-10 {
                    break;
                }
            }
        }
    }
    Ok(seed)
}

fn project_nurbs(surface: &NurbsSurface, target: Point3, stop: &dyn Fn() -> bool) -> R<Seed> {
    // Every nonzero native knot cell contributes its three best 3x3 samples.
    // This avoids a uniform normalized grid missing narrow knot spans.
    let mut seeds = Vec::new();
    for u in surface.ku[surface.pu..=surface.nu].windows(2) {
        if u[0] == u[1] {
            continue;
        }
        for v in surface.kv[surface.pv..=surface.nv].windows(2) {
            check_cancel(stop)?;
            if v[0] == v[1] {
                continue;
            }
            let cell = Cell {
                u: [u[0], u[1]],
                v: [v[0], v[1]],
            };
            let mut local = Vec::with_capacity(9);
            for a in [0., 0.5, 1.] {
                for b in [0., 0.5, 1.] {
                    let uv = [a, b];
                    let sample = cell.sample(surface, uv)?;
                    let candidate = Seed {
                        cell,
                        uv,
                        sample,
                        distance: length(sub(sample.point, target)),
                    };
                    local.push(candidate);
                }
            }
            local.sort_by(|a, b| a.distance.total_cmp(&b.distance));
            seeds.extend(local.into_iter().take(3));
        }
    }
    seeds.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    let mut best = *seeds.first().ok_or("NURBS の探索区間がありません。")?;
    for seed in seeds.into_iter().take(MAX_STARTS) {
        check_cancel(stop)?;
        let candidate = improve(surface, seed, target, stop)?;
        if better(candidate.sample.point, best.sample.point, target) {
            best = candidate;
        }
    }
    Ok(best)
}

impl Surface {
    /// Cancellable closest point on the bounded, untrimmed surface. Analytic
    /// primitives reuse the closed forms of `closest_point`. NURBS returns a
    /// bounded numerical candidate; multiple local minima can exist and global
    /// optimality is not guaranteed. Does not project onto a trimmed B-rep face.
    pub fn closest_point_cancellable(&self, p: Point3, stop: &dyn Fn() -> bool) -> R<Point3> {
        check_cancel(stop)?;
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        match &self.0 {
            Geometry::Nurbs(surface) => Ok(project_nurbs(surface, p, stop)?.sample.point),
            _ => self.closest_point(p),
        }
    }

    /// Reuse the NURBS closest-point search for its normalized UV. Analytic
    /// surfaces return None so existing callers can keep their own fallback.
    pub(crate) fn closest_nurbs_uv_cancellable(
        &self,
        p: Point3,
        stop: &dyn Fn() -> bool,
    ) -> R<Option<[f64; 2]>> {
        let Geometry::Nurbs(surface) = &self.0 else {
            return Ok(None);
        };
        check_cancel(stop)?;
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        let seed = project_nurbs(surface, p, stop)?;
        let native = seed.cell.native(seed.uv);
        let domain = surface.native_domain();
        Ok(Some(std::array::from_fn(|i| {
            let [lo, hi] = domain[i];
            ((native[i] - lo) / (hi - lo)).clamp(0., 1.)
        })))
    }
}

#[cfg(test)]
mod rank_refinement_tests {
    use super::*;
    use std::cell::Cell as Counter;
    use std::time::Instant;

    fn sliver() -> NurbsSurface {
        // S(u,v)=(u+2v, 5e-7*v, 0). Both columns are nonzero, but
        // the normal-equation determinant falls below its old cutoff.
        NurbsSurface::bilinear(
            [0., 0., 0.],
            [2., 5e-7, 0.],
            [1., 0., 0.],
            [3., 5e-7, 0.],
        )
        .unwrap()
    }

    fn collapsed_edge() -> NurbsSurface {
        // S(u,v)=(u,u*v,0); all v at u=0 map to the same vertex.
        NurbsSurface::bilinear([0.; 3], [0.; 3], [1., 0., 0.], [1., 1., 0.]).unwrap()
    }

    fn high_curvature() -> NurbsSurface {
        // Independent polynomial oracle S(u,v)=(u,v,10*u²).
        NurbsSurface::new(
            3,
            2,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [0., 0., 0.],
                [0., 1., 0.],
                [0.5, 0., 0.],
                [0.5, 1., 0.],
                [1., 0., 10.],
                [1., 1., 10.],
            ],
            vec![1.; 6],
        )
        .unwrap()
    }

    fn solve(surface: &NurbsSurface, target: Point3) -> (Seed, usize) {
        let calls = Counter::new(0);
        let result = project_nurbs(surface, target, &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap();
        (result, calls.get())
    }

    #[test]
    fn narrow_skew_patch_recovers_interior_and_edges() {
        let surface = sliver();
        for (u, v) in [(0.78, 0.13), (0.37, 0.), (0.72, 1.)] {
            let query = [u + 2. * v, 5e-7 * v, 0.];
            let (result, _) = solve(&surface, query);
            assert!(
                length(sub(result.sample.point, query)) < 1e-10,
                "{:?} != {query:?}",
                result.sample.point
            );
            let uv = result.cell.native(result.uv);
            assert!((uv[0] - u).abs() < 1e-5, "{uv:?}");
            assert!((uv[1] - v).abs() < 1e-5, "{uv:?}");
        }
    }

    #[test]
    fn rank_one_edge_and_collapsed_vertex() {
        let surface = collapsed_edge();
        for (query, expected) in [
            ([0.371, 0.27083, 0.], [0.371, 0.27083, 0.]),
            ([-1., 0., 0.], [0.; 3]),
            ([0.371, -1., 0.], [0.371, 0., 0.]),
        ] {
            let (result, _) = solve(&surface, query);
            assert!(length(sub(result.sample.point, expected)) < 1e-7);
        }
    }

    #[test]
    fn closed_nurbs_seam_and_curvature() {
        let cylinder = NurbsSurface::vase(2., 2., 2., 4.).unwrap();
        for theta in [-1e-4_f64, 1e-4] {
            let query = [3. * theta.cos(), 3. * theta.sin(), 1.23];
            let expected = [2. * theta.cos(), 2. * theta.sin(), 1.23];
            let (result, _) = solve(&cylinder, query);
            assert!(length(sub(result.sample.point, expected)) < 2e-6);
        }
        let surface = high_curvature();
        let u = 0.237;
        let query = [u, 0.681, 10. * u * u];
        let (result, _) = solve(&surface, query);
        assert!(length(sub(result.sample.point, query)) < 1e-7);
    }

    #[test]
    #[ignore = "informational native timing; run on identical release builds"]
    fn rank_refinement_benchmark() {
        let cases = [
            ("sliver", sliver(), [1.04, 6.5e-8, 0.], 0.),
            ("collapsed", collapsed_edge(), [0.371, 0.27083, 0.], 0.),
            (
                "curvature",
                high_curvature(),
                [0.237, 0.681, 10. * 0.237 * 0.237],
                0.,
            ),
            (
                "regular",
                NurbsSurface::bilinear(
                    [0., 0., 0.],
                    [0., 1., 0.],
                    [1., 0., 0.],
                    [1., 1., 0.],
                )
                .unwrap(),
                [0.237, 0.681, 1.],
                1.,
            ),
        ];
        for (label, surface, query, expected) in cases {
            let (result, checkpoints) = solve(&surface, query);
            let error = (length(sub(result.sample.point, query)) - expected).abs();
            let mut times = Vec::new();
            for _ in 0..5 {
                let start = Instant::now();
                for _ in 0..100 {
                    std::hint::black_box(solve(
                        std::hint::black_box(&surface),
                        std::hint::black_box(query),
                    ));
                }
                times.push(start.elapsed().as_secs_f64() * 10.);
            }
            times.sort_by(f64::total_cmp);
            // One checkpoint per nonzero cell, per start, and per local
            // iteration. This fixture has one cell and three starts.
            let iterations = checkpoints.saturating_sub(4);
            eprintln!(
                "{label}: distance_error={error:e}, iterations={iterations}, median_ms={:.6}",
                times[2]
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_kernel::PlaneSurface;

    fn near(actual: Point3, expected: Point3, tolerance: f64) {
        assert!(
            length(sub(actual, expected)) <= tolerance,
            "{actual:?} != {expected:?}"
        );
    }

    #[test]
    fn analytic_primitives_and_degeneracies() {
        let sphere = Surface::sphere(5.).unwrap();
        near(
            sphere
                .closest_point_cancellable([0., 0., 10.], &|| false)
                .unwrap(),
            [0., 0., 5.],
            1e-12,
        );
        near(
            sphere
                .closest_point_cancellable([0.; 3], &|| false)
                .unwrap(),
            [5., 0., 0.],
            1e-12,
        );
        let cone = Surface::frustum(2., 4., 6.).unwrap();
        near(
            cone.closest_point_cancellable([3., 0., 3.], &|| false)
                .unwrap(),
            [3., 0., 3.],
            1e-12,
        );
        near(
            cone.closest_point_cancellable([1., 0., -10.], &|| false)
                .unwrap(),
            [2., 0., 0.],
            1e-12,
        );
        let torus = Surface::torus(10., 2.).unwrap();
        near(
            torus.closest_point_cancellable([0.; 3], &|| false).unwrap(),
            [8., 0., 0.],
            1e-12,
        );
        near(
            torus
                .closest_point_cancellable([10., 0., 5.], &|| false)
                .unwrap(),
            [10., 0., 2.],
            1e-12,
        );
    }

    #[test]
    fn plane_keeps_existing_projection() {
        let plane = PlaneSurface::xy(10., 20.).unwrap();
        let p = [9., -2., 7.];
        let expected = plane.closest(p).unwrap();
        assert_eq!(
            Surface::from_plane(plane)
                .closest_point_cancellable(p, &|| false)
                .unwrap(),
            expected
        );
    }

    #[test]
    fn bilinear_interior_and_boundary() {
        let s = Surface::nurbs(
            NurbsSurface::bilinear([0., 0., 0.], [0., 10., 0.], [10., 0., 0.], [10., 10., 0.])
                .unwrap(),
        );
        near(
            s.closest_point_cancellable([2.3, 7.1, 5.], &|| false)
                .unwrap(),
            [2.3, 7.1, 0.],
            1e-7,
        );
        near(
            s.closest_point_cancellable([-4., 3.7, 1.], &|| false)
                .unwrap(),
            [0., 3.7, 0.],
            1e-7,
        );
    }

    #[test]
    fn curved_nurbs_point_round_trip() {
        let surface = Surface::nurbs(NurbsSurface::panel(40., 30., 12.).unwrap());
        let p = surface.evaluate(0.237, 0.681).unwrap().point;
        near(
            surface.closest_point_cancellable(p, &|| false).unwrap(),
            p,
            1e-6,
        );
    }

    #[test]
    fn narrow_native_knot_span() {
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                1,
                1,
                vec![0., 0., 1e-7, 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [0., 0., 0.],
                    [0., 10., 0.],
                    [10., 0., 0.],
                    [10., 10., 0.],
                    [11., 0., 0.],
                    [11., 10., 0.],
                ],
                vec![1.; 6],
            )
            .unwrap(),
        );
        near(
            surface
                .closest_point_cancellable([2.3, 7.1, 5.], &|| false)
                .unwrap(),
            [2.3, 7.1, 0.],
            1e-7,
        );
    }

    #[test]
    fn cancel_and_invalid_point() {
        let surface = Surface::nurbs(NurbsSurface::panel(40., 30., 12.).unwrap());
        assert!(
            surface
                .closest_point_cancellable([0.; 3], &|| true)
                .is_err()
        );
        assert!(
            surface
                .closest_point_cancellable([f64::NAN, 0., 0.], &|| false)
                .is_err()
        );
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 2
        };
        assert!(
            surface
                .closest_point_cancellable([1., 2., 3.], &stop)
                .is_err()
        );
    }
}
