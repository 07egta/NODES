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

// Minimize the linearized residual over the current knot cell, rather than
// scaling an unconstrained step and clipping its components independently.
// With two variables, an optimum is either interior or on one of four edges.
// Rank-deficient charts also get a one-axis correction instead of immediately
// falling back to a fixed UV pattern.
fn bounded_step(uv: [f64; 2], sample: Sample, residual: Point3) -> [f64; 2] {
    let lu = length(sample.du);
    let lv = length(sample.dv);
    let has_u = lu > 0. && lu.is_finite();
    let has_v = lv > 0. && lv.is_finite();
    if !has_u && !has_v {
        return [0.; 2];
    }

    let a = if has_u {
        sample.du.map(|x| x / lu)
    } else {
        [0.; 3]
    };
    let b = if has_v {
        sample.dv.map(|x| x / lv)
    } else {
        [0.; 3]
    };
    let x = -dot(a, residual);
    let y = -dot(b, residual);
    if x == 0. && y == 0. {
        return [0.; 2];
    }
    let correlation = dot(a, b);
    let det = (-correlation).mul_add(correlation, 1.);
    let lo = [-uv[0], -uv[1]];
    let hi = [1. - uv[0], 1. - uv[1]];

    if has_u && has_v && det > 1e-12 {
        let delta = [
            (-correlation).mul_add(y, x) / det / lu,
            (-correlation).mul_add(x, y) / det / lv,
        ];
        if (0..2).all(|i| delta[i].is_finite() && lo[i] <= delta[i] && delta[i] <= hi[i]) {
            return delta;
        }
    }

    let mut best = [0.; 2];
    let mut best_score = 0.;
    let mut consider = |delta: [f64; 2]| {
        if !delta.iter().all(|d| d.is_finite()) {
            return;
        }
        // Half the change in squared linearized residual. Avoid subtracting
        // two rounded residual norms, especially on nearly parallel tangents.
        let displacement = std::array::from_fn(|i| {
            let u = if delta[0] == 0. {
                0.
            } else {
                sample.du[i] * delta[0]
            };
            let v = if delta[1] == 0. {
                0.
            } else {
                sample.dv[i] * delta[1]
            };
            u + v
        });
        let score = dot(
            displacement,
            std::array::from_fn(|i| residual[i] + 0.5 * displacement[i]),
        );
        if score < best_score {
            best = delta;
            best_score = score;
        }
    };

    // Consider axial corrections first, so a singular model need not move
    // along an arbitrary null direction to get the same predicted decrease.
    if has_u {
        consider([(x / lu).clamp(lo[0], hi[0]), 0.]);
    }
    if has_v {
        consider([0., (y / lv).clamp(lo[1], hi[1])]);
    }
    if has_u && has_v {
        for u in [lo[0], hi[0]] {
            let v = (-correlation).mul_add(lu * u, y) / lv;
            consider([u, v.clamp(lo[1], hi[1])]);
        }
        for v in [lo[1], hi[1]] {
            let u = (-correlation).mul_add(lv * v, x) / lu;
            consider([u.clamp(lo[0], hi[0]), v]);
        }
    }
    best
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
        // A zero Cartesian residual cannot be improved. Keep the existing
        // seed and its UV even when other parameters describe the same point.
        if start.sample.point == target {
            break;
        }
        let residual = sub(start.sample.point, target);
        let delta = bounded_step(start.uv, start.sample, residual);
        for i in 0..6 {
            let factor = 0.5_f64.powi(i);
            let uv = std::array::from_fn(|j| (start.uv[j] + delta[j] * factor).clamp(0., 1.));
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
        // The linear model need not be accurate for curved or singular
        // surfaces. Retain the existing actual-distance pattern search,
        // without sampling the same clamped boundary UV more than once.
        if seed.uv == start.uv {
            let us = [
                (start.uv[0] - radius).max(0.),
                start.uv[0],
                (start.uv[0] + radius).min(1.),
            ];
            let vs = [
                (start.uv[1] - radius).max(0.),
                start.uv[1],
                (start.uv[1] + radius).min(1.),
            ];
            for (i, u) in us.into_iter().enumerate() {
                if i > 0 && u == us[i - 1] {
                    continue;
                }
                for (j, v) in vs.into_iter().enumerate() {
                    if j > 0 && v == vs[j - 1] {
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
mod convergence_tests {
    use super::*;

    struct Fixture {
        name: &'static str,
        surface: NurbsSurface,
        cell: Cell,
        start: [f64; 2],
        target: Point3,
        expected: Point3,
    }

    fn fixtures() -> Vec<Fixture> {
        let unit = Cell {
            u: [0., 1.],
            v: [0., 1.],
        };
        let skew = NurbsSurface::bilinear(
            [0., 0., 0.],
            [100., 0.01, 0.],
            [1., 0., 0.],
            [101., 0.01, 0.],
        )
        .unwrap();
        // S(u,v)=(u,uv,0), so the entire u=0 edge is singular.
        let collapsed = NurbsSurface::bilinear(
            [0.; 3],
            [0.; 3],
            [1., 0., 0.],
            [1., 1., 0.],
        )
        .unwrap();
        // S(u,v)=(10000u+v,1e-8 v,0). The normalized tangent
        // correlation rounds to one; the old fixed UV steps can stall.
        let thin = NurbsSurface::bilinear(
            [0.; 3],
            [1., 1e-8, 0.],
            [1e4, 0., 0.],
            [10001., 1e-8, 0.],
        )
        .unwrap();
        // S(u,v)=(u,v,80(u-0.5)^2), exact quadratic Bezier.
        let high = NurbsSurface::new(
            3,
            2,
            2,
            1,
            vec![0., 0., 0., 1., 1., 1.],
            vec![0., 0., 1., 1.],
            vec![
                [0., 0., 20.],
                [0., 1., 20.],
                [0.5, 0., -20.],
                [0.5, 1., -20.],
                [1., 0., 20.],
                [1., 1., 20.],
            ],
            vec![1.; 6],
        )
        .unwrap();
        let (sin, cos) = (-0.017_f64).sin_cos();
        vec![
            Fixture {
                name: "skew-edge",
                surface: skew,
                cell: unit,
                start: [0.5, 0.5],
                target: [36.99, 100.0037, 0.],
                expected: [37., 0.0037, 0.],
            },
            Fixture {
                name: "collapsed-edge",
                surface: collapsed,
                cell: unit,
                start: [0., 0.5],
                target: [0.013, 0.0091, 0.],
                expected: [0.013, 0.0091, 0.],
            },
            Fixture {
                name: "near-rank-one",
                surface: thin,
                cell: unit,
                start: [1., 0.5],
                target: [8235.27789, 7.1e-9, 0.],
                expected: [8235.27789, 7.1e-9, 0.],
            },
            Fixture {
                name: "high-curvature",
                surface: high,
                cell: unit,
                start: [0.5, 0.5],
                target: [0.61, 0.27, 0.968],
                expected: [0.61, 0.27, 0.968],
            },
            Fixture {
                name: "closed-cylinder-rim",
                surface: NurbsSurface::vase(2., 2., 2., 4.).unwrap(),
                cell: Cell {
                    u: [0.75, 1.],
                    v: [0., 1.],
                },
                start: [0.5, 0.5],
                target: [6. * cos, 6. * sin, 5.],
                expected: [2. * cos, 2. * sin, 4.],
            },
        ]
    }

    #[test]
    fn box_step_solves_skew_edge_and_rank_one_chart() {
        let sample = Sample {
            point: [50.5, 0.005, 0.],
            du: [1., 0., 0.],
            dv: [100., 0.01, 0.],
        };
        let step = bounded_step(
            [0.5, 0.5],
            sample,
            sub(sample.point, [36.99, 100.0037, 0.]),
        );
        assert!((step[0] + 0.5).abs() < 1e-10, "{step:?}");
        assert!((step[1] + 0.13).abs() < 1e-10, "{step:?}");

        let singular = Sample {
            point: [0.; 3],
            du: [1., 0.5, 0.],
            dv: [0.; 3],
        };
        let step = bounded_step([0., 0.5], singular, [-0.013, -0.0091, 0.]);
        assert!((step[0] - 0.01404).abs() < 1e-14, "{step:?}");
        assert_eq!(step[1], 0.);
    }

    #[test]
    fn bounded_refinement_matches_independent_spatial_oracles() {
        for f in fixtures() {
            let result = project_nurbs(&f.surface, f.target, &|| false).unwrap();
            let error = length(sub(result.sample.point, f.expected));
            let distance_error = (length(sub(result.sample.point, f.target))
                - length(sub(f.expected, f.target)))
            .abs();
            assert!(error < 2e-6, "{}: point error {error}", f.name);
            assert!(
                distance_error < 2e-6,
                "{}: distance error {distance_error}",
                f.name
            );
            assert!(result.uv.iter().all(|u| (0. ..=1.).contains(u)));
            let roundtrip = result.cell.sample(&f.surface, result.uv).unwrap();
            assert_eq!(roundtrip.point, result.sample.point);
        }
    }

    // Frozen baseline: the improve implementation at the starting main SHA.
    // Only used by the explicitly requested, ignored comparison benchmark.
    fn legacy_improve(
        surface: &NurbsSurface,
        mut seed: Seed,
        target: Point3,
        stop: &dyn Fn() -> bool,
    ) -> R<Seed> {
        let mut radius = 0.25_f64;
        for _ in 0..MAX_ITERATIONS {
            check_cancel(stop)?;
            let start = seed;
            let residual = sub(start.sample.point, target);
            let lu = length(start.sample.du);
            let lv = length(start.sample.dv);
            // Normalize the Jacobian columns before solving the two-variable
            // Gauss-Newton step. Singular or ill-conditioned cases use a pattern search.
            if lu > 0. && lv > 0. && lu.is_finite() && lv.is_finite() {
                let a = start.sample.du.map(|x| x / lu);
                let b = start.sample.dv.map(|x| x / lv);
                let correlation = dot(a, b);
                let det = (-correlation).mul_add(correlation, 1.);
                if det > 1e-12 {
                    let x = -dot(a, residual);
                    let y = -dot(b, residual);
                    let delta = [
                        (-correlation).mul_add(y, x) / det / lu,
                        (-correlation).mul_add(x, y) / det / lv,
                    ];
                    // A blocked outward step at an active edge must not set the
                    // scale of the step along that edge, especially for distant
                    // targets and cells whose tangent lengths differ greatly.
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
                }
            }
            // Probe axial and diagonal neighbors when Newton stalls, and handle
            // constrained minima on boundaries, corners and singular parameterizations.
            if seed.uv == start.uv {
                for du in [-radius, 0., radius] {
                    for dv in [-radius, 0., radius] {
                        let uv = [
                            (start.uv[0] + du).clamp(0., 1.),
                            (start.uv[1] + dv).clamp(0., 1.),
                        ];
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

    #[test]
    #[ignore = "release-only timing comparison; run explicitly with --ignored --nocapture"]
    fn compare_local_refinement() {
        type Refine = fn(&NurbsSurface, Seed, Point3, &dyn Fn() -> bool) -> R<Seed>;
        const REPEATS: u32 = 100;
        let versions: [(&str, Refine); 2] = [("baseline", legacy_improve), ("bounded", improve)];
        for f in fixtures() {
            let sample = f.cell.sample(&f.surface, f.start).unwrap();
            let seed = Seed {
                cell: f.cell,
                uv: f.start,
                sample,
                distance: length(sub(sample.point, f.target)),
            };
            let expected_distance = length(sub(f.expected, f.target));
            for (name, refine) in versions {
                let calls = std::cell::Cell::new(0_u64);
                let stop = || {
                    calls.set(calls.get() + 1);
                    false
                };
                let mut max_error = 0_f64;
                let mut max_distance_error = 0_f64;
                let start = std::time::Instant::now();
                for _ in 0..REPEATS {
                    let result = refine(
                        &f.surface,
                        std::hint::black_box(seed),
                        std::hint::black_box(f.target),
                        &stop,
                    )
                    .unwrap();
                    max_error = max_error.max(length(sub(result.sample.point, f.expected)));
                    max_distance_error = max_distance_error
                        .max((length(sub(result.sample.point, f.target)) - expected_distance).abs());
                }
                let ns = start.elapsed().as_nanos() / u128::from(REPEATS);
                eprintln!(
                    "{} {name}: position_error={max_error:e} distance_error={max_distance_error:e} iterations={} ns/solve={ns}",
                    f.name,
                    calls.get() / u64::from(REPEATS)
                );
            }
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
