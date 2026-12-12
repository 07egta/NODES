//! Independent surface projection. Analytic primitives use closed forms;
//! general NURBS use bounded, multi-start local minimization on native knot cells.
//! The NURBS result is a numerical candidate, not a certified global minimum.
use super::{Geometry, NurbsSurface, Point3, R, Sample, Surface, check_cancel, dot, fail, sub};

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
    // Halve before adding: a common distant normal component can otherwise
    // overflow, even though the tangential distance difference is finite.
    let midpoint = std::array::from_fn(|i| 0.5 * a[i] + 0.5 * b[i]);
    let difference = dot(sub(candidate, incumbent), midpoint);
    if difference.is_nan() {
        length(a) < length(b)
    } else {
        difference < 0.
    }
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
}

// Keep a bounded shortlist using the same residual comparison as refinement.
// Rounded absolute distances can all tie for a distant query. Pairwise
// comparisons are approximate, so avoid relying on a total-order sort contract.
// Preserve discovery order for ties; this is not global root isolation.
fn retain_seed(seeds: &mut Vec<Seed>, seed: Seed, target: Point3, limit: usize) {
    let index = seeds
        .iter()
        .position(|old| better(seed.sample.point, old.sample.point, target))
        .unwrap_or(seeds.len());
    if index < limit {
        if seeds.len() == limit {
            seeds.pop();
        }
        seeds.insert(index, seed);
    }
}

// The full and one-axis steps share exactly the same bounded line search.
// Clamping at a cell boundary can map several trial lengths to one UV.
fn line_search(
    surface: &NurbsSurface,
    start: Seed,
    seed: &mut Seed,
    target: Point3,
    delta: [f64; 2],
) -> R<()> {
    if !delta.iter().all(|x| x.is_finite()) {
        return Ok(());
    }
    let scale = 1_f64.max(delta[0].abs()).max(delta[1].abs());
    let mut previous = start.uv;
    for i in 0..6 {
        let factor = 0.5_f64.powi(i);
        let uv = [
            (start.uv[0] + delta[0] / scale * factor).clamp(0., 1.),
            (start.uv[1] + delta[1] / scale * factor).clamp(0., 1.),
        ];
        if uv == start.uv || uv == previous {
            continue;
        }
        previous = uv;
        let sample = start.cell.sample(surface, uv)?;
        if sample.point == target || better(sample.point, seed.sample.point, target) {
            seed.uv = uv;
            seed.sample = sample;
            break;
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
        if seed.sample.point == target {
            break;
        }
        let start = seed;
        let residual = sub(start.sample.point, target);
        let lu = length(start.sample.du);
        let lv = length(start.sample.dv);
        // A rank-deficient chart can still have a usable tangent along one
        // axis. Solve that one-dimensional least-squares problem before
        // falling back to the parameter-space pattern search.
        let normalized = |tangent: Point3, len: f64| {
            (len > 0. && len.is_finite()).then(|| tangent.map(|x| x / len))
        };
        let a = normalized(start.sample.du, lu);
        let b = normalized(start.sample.dv, lv);
        let x = a.map_or(0., |a| -dot(a, residual));
        let y = b.map_or(0., |b| -dot(b, residual));
        let axis_delta = [x / lu, y / lv];
        let mut try_axes = true;
        let mut attempted = None;
        if let (Some(a), Some(b)) = (a, b) {
            let correlation = dot(a, b);
            let det = (-correlation).mul_add(correlation, 1.);
            if det > 1e-12 {
                let delta = [
                    (-correlation).mul_add(y, x) / det / lu,
                    (-correlation).mul_add(x, y) / det / lv,
                ];
                // Remove an outward component before scaling the step.
                let outward = |t, d| (t == 0. && d < 0.) || (t == 1. && d > 0.);
                let blocked_u = outward(start.uv[0], delta[0]);
                let blocked_v = outward(start.uv[1], delta[1]);
                let delta = match (blocked_u, blocked_v) {
                    (true, true) => [0., 0.],
                    (true, false) => [0., axis_delta[1]],
                    (false, true) => [axis_delta[0], 0.],
                    (false, false) => delta,
                };
                try_axes = blocked_u || blocked_v || !delta.iter().all(|x| x.is_finite());
                attempted = Some(delta);
                line_search(surface, start, &mut seed, target, delta)?;
            }
        }
        // At a constrained corner, a blocked two-axis step does not imply
        // that both one-axis steps are blocked. Test each remaining direction
        // from the same start and retain the better feasible candidate.
        if try_axes && seed.uv == start.uv {
            for delta in [[axis_delta[0], 0.], [0., axis_delta[1]]] {
                if seed.sample.point == target {
                    break;
                }
                if Some(delta) != attempted {
                    line_search(surface, start, &mut seed, target, delta)?;
                }
            }
        }
        // Keep axial and diagonal probes for rank-zero charts, saddles and
        // curved regions where the linearized step cannot reduce distance.
        if seed.uv == start.uv {
            let mut previous_u = None;
            'pattern: for du in [-radius, 0., radius] {
                let u = (start.uv[0] + du).clamp(0., 1.);
                if previous_u == Some(u) {
                    continue;
                }
                previous_u = Some(u);
                let mut previous_v = None;
                for dv in [-radius, 0., radius] {
                    let v = (start.uv[1] + dv).clamp(0., 1.);
                    if previous_v == Some(v) {
                        continue;
                    }
                    previous_v = Some(v);
                    let uv = [u, v];
                    if uv == start.uv {
                        continue;
                    }
                    let sample = start.cell.sample(surface, uv)?;
                    if sample.point == target || better(sample.point, seed.sample.point, target) {
                        seed.uv = uv;
                        seed.sample = sample;
                        if sample.point == target {
                            break 'pattern;
                        }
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
    let mut seeds = Vec::with_capacity(MAX_STARTS);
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
            let mut local = Vec::with_capacity(3);
            for a in [0., 0.5, 1.] {
                for b in [0., 0.5, 1.] {
                    let uv = [a, b];
                    let sample = cell.sample(surface, uv)?;
                    retain_seed(&mut local, Seed { cell, uv, sample }, target, 3);
                }
            }
            for seed in local {
                retain_seed(&mut seeds, seed, target, MAX_STARTS);
            }
        }
    }
    let mut best = *seeds.first().ok_or("NURBS の探索区間がありません。")?;
    for seed in seeds {
        check_cancel(stop)?;
        // An exact hit cannot be improved by another knot-cell start.
        // Keep the first representative for a non-unique UV.
        if best.sample.point == target {
            break;
        }
        let candidate = improve(surface, seed, target, stop)?;
        if candidate.sample.point == target
            || better(candidate.sample.point, best.sample.point, target)
        {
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
        // This projection compares residuals by differences and uses hypot for
        // lengths, so a finite but very distant target is valid input. Keep the
        // stricter 1e9 absolute bound on the other Surface APIs.
        if !p.iter().all(|x| x.is_finite()) {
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
        if !p.iter().all(|x| x.is_finite()) {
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
mod tests {
    use super::*;
    use crate::surface_kernel::PlaneSurface;

    fn near(actual: Point3, expected: Point3, tolerance: f64) {
        assert!(
            length(sub(actual, expected)) <= tolerance,
            "{actual:?} != {expected:?}"
        );
    }

    fn rank_one_patch() -> NurbsSurface {
        // S(u,v)=(0,1e9*v,0): the U tangent is identically zero.
        NurbsSurface::bilinear([0.; 3], [0., 1e9, 0.], [0.; 3], [0., 1e9, 0.]).unwrap()
    }

    fn collapsed_patch() -> NurbsSurface {
        // S(u,v)=(u*v,v,0): the entire v=0 edge collapses to one point.
        NurbsSurface::bilinear([0.; 3], [0., 1., 0.], [0.; 3], [1., 1., 0.]).unwrap()
    }

    fn curved_patch() -> NurbsSurface {
        // Polynomial S(u,v)=(u,v,100*u^2), not sampled geometry.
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
                [1., 0., 100.],
                [1., 1., 100.],
            ],
            vec![1.; 6],
        )
        .unwrap()
    }

    fn closed_cylinder_patch() -> NurbsSurface {
        // Four exact rational quadrants with a geometrically closed U seam.
        // This is a clamped NURBS, not a new periodic knot representation.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (x, y, weight) in [
            (2., 0., 1.),
            (2., 2., w),
            (0., 2., 1.),
            (-2., 2., w),
            (-2., 0., 1.),
            (-2., -2., w),
            (0., -2., 1.),
            (2., -2., w),
            (2., 0., 1.),
        ] {
            for z in [0., 1.] {
                points.push([x, y, z]);
                weights.push(weight);
            }
        }
        NurbsSurface::new(
            9,
            2,
            2,
            1,
            vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
            vec![0., 0., 1., 1.],
            points,
            weights,
        )
        .unwrap()
    }

    fn check_closest(surface: &Surface, query: Point3, expected: Point3, tolerance: f64) {
        let p = surface.closest_point_cancellable(query, &|| false).unwrap();
        near(p, expected, tolerance);
        let uv = surface
            .closest_nurbs_uv_cancellable(query, &|| false)
            .unwrap()
            .unwrap();
        assert!(uv.iter().all(|x| (0.0..=1.0).contains(x)));
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            expected,
            tolerance,
        );
        let distance_error = (length(sub(p, query)) - length(sub(expected, query))).abs();
        assert!(
            distance_error <= tolerance,
            "distance error {distance_error}"
        );
    }

    #[test]
    fn rank_one_tangents_preserve_world_space_accuracy() {
        let surface = Surface::nurbs(rank_one_patch());
        let y = 371_234_567.890_123_4;
        check_closest(&surface, [0., y, 3.], [0., y, 0.], 1e-5);
        let collinear = Surface::nurbs(
            NurbsSurface::bilinear([0.; 3], [10., 0., 0.], [10., 0., 0.], [20., 0., 0.]).unwrap(),
        );
        check_closest(
            &collinear,
            [7.123_456_789, 4., 0.],
            [7.123_456_789, 0., 0.],
            1e-8,
        );
    }

    #[test]
    fn collapsed_edge_and_skew_corner_remain_feasible() {
        let surface = Surface::nurbs(collapsed_patch());
        check_closest(
            &surface,
            [0.000_012_34, 0.000_037, 1.],
            [0.000_012_34, 0.000_037, 0.],
            1e-8,
        );
        check_closest(&surface, [0., -2., 1.], [0.; 3], 1e-8);
        let skew = Surface::nurbs(
            NurbsSurface::bilinear([0.; 3], [-2., 0.1, 0.], [1., 0., 0.], [-1., 0.1, 0.]).unwrap(),
        );
        // The unconstrained UV is outside both axes at the origin;
        // the feasible solution moves along the v=0 edge.
        check_closest(&skew, [0.71, -0.1, 1.], [0.71, 0., 0.], 1e-7);
    }

    #[test]
    fn rational_closed_seam_and_rim_keep_the_nearest_point() {
        let surface = Surface::nurbs(closed_cylinder_patch());
        for angle in [-1e-5_f64, 1e-5] {
            let (s, c) = angle.sin_cos();
            for (height, expected_height) in [(0.37, 0.37), (3., 1.)] {
                check_closest(
                    &surface,
                    [3. * c, 3. * s, height],
                    [2. * c, 2. * s, expected_height],
                    2e-7,
                );
            }
        }
    }

    #[test]
    fn high_curvature_projection_matches_independent_normal_oracle() {
        let surface = Surface::nurbs(curved_patch());
        let u = 0.0137;
        let v = 0.37;
        let expected = [u, v, 100. * u * u];
        check_closest(&surface, expected, expected, 1e-7);
        // The outward normal of the convex epigraph points along
        // (200*u,0,-1); a positive offset has a unique closest point.
        let query = [u + 0.1 * 200. * u, v, expected[2] - 0.1];
        check_closest(&surface, query, expected, 2e-7);
    }

    #[test]
    #[ignore = "informational before/after native projection benchmark"]
    fn projection_convergence_timings() {
        let angle = 1e-5_f64;
        let (s, c) = angle.sin_cos();
        let y = 371_234_567.890_123_4;
        let u = 0.0137;
        let v = 0.37;
        let z = 100. * u * u;
        let cases = [
            (
                "rank_one",
                rank_one_patch(),
                [0., y, 3.],
                [0., y, 0.],
                1_usize,
            ),
            (
                "collapsed_edge",
                collapsed_patch(),
                [0.000_012_34, 0.000_037, 1.],
                [0.000_012_34, 0.000_037, 0.],
                1,
            ),
            (
                "closed_seam_rim",
                closed_cylinder_patch(),
                [3. * c, 3. * s, 3.],
                [2. * c, 2. * s, 1.],
                4,
            ),
            (
                "high_curvature",
                curved_patch(),
                [u + 0.1 * 200. * u, v, z - 0.1],
                [u, v, z],
                1,
            ),
        ];
        for (name, surface, query, expected, cells) in cases {
            let checks = std::cell::Cell::new(0_usize);
            let hit = project_nurbs(&surface, query, &|| {
                checks.set(checks.get() + 1);
                false
            })
            .unwrap();
            let point_error = length(sub(hit.sample.point, expected));
            let distance_error =
                (length(sub(hit.sample.point, query)) - length(sub(expected, query))).abs();
            // Off-surface queries, <=4 cells: no exact-hit exit or start cap.
            // Each cell contributes three starts. The remaining stop checks
            // are exactly the outer improve-loop iterations.
            let iterations = checks.get() - 4 * cells;
            let loops = 32_u32;
            let start = std::time::Instant::now();
            for _ in 0..loops {
                std::hint::black_box(project_nurbs(&surface, query, &|| false).unwrap());
            }
            let micros = start.elapsed().as_secs_f64() * 1e6 / f64::from(loops);
            println!(
                "{name}: point_error={point_error:e}, distance_error={distance_error:e}, iterations={iterations}, us/query={micros:.3}"
            );
        }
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

    fn check_projection(
        surface: &Surface,
        query: Point3,
        expected: Point3,
        expected_uv: [f64; 2],
        expected_distance: f64,
        tolerance: f64,
    ) {
        let point = surface.closest_point_cancellable(query, &|| false).unwrap();
        let uv = surface
            .closest_nurbs_uv_cancellable(query, &|| false)
            .unwrap()
            .unwrap();
        near(point, expected, tolerance);
        for (actual, expected) in uv.into_iter().zip(expected_uv) {
            assert!(
                (actual - expected).abs() <= tolerance,
                "UV {actual} != {expected}"
            );
        }
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            expected,
            tolerance,
        );
        let distance = length(sub(point, query));
        let distance_tolerance = tolerance.max(expected_distance * (4. * f64::EPSILON));
        assert!(
            (distance - expected_distance).abs() <= distance_tolerance,
            "distance {distance} != {expected_distance}"
        );
    }

    #[test]
    fn distant_queries_preserve_the_correct_knot_cell() {
        // S(u,v)=(20u,v,0) with 20 native knot cells. The old shortlist
        // retains only cells 0..=10 when all hypot distances round to 1e12.
        let mut knots = vec![0.];
        knots.extend((0..=20).map(f64::from));
        knots.push(20.);
        let points = (0..=20)
            .flat_map(|i| [[f64::from(i), 0., 0.], [f64::from(i), 1., 0.]])
            .collect();
        let surface = Surface::nurbs(
            NurbsSurface::new(
                21,
                2,
                1,
                1,
                knots,
                vec![0., 0., 1., 1.],
                points,
                vec![1.; 42],
            )
            .unwrap(),
        );
        for height in [1e12, 1e308] {
            check_projection(
                &surface,
                [18.37, 0.37, height],
                [18.37, 0.37, 0.],
                [18.37 / 20., 0.37],
                height,
                1e-7,
            );
            check_projection(
                &surface,
                [23., 0.37, height],
                [20., 0.37, 0.],
                [1., 0.37],
                height,
                1e-7,
            );
            check_projection(
                &surface,
                [23., -2., height],
                [20., 0., 0.],
                [1., 0.],
                height,
                1e-7,
            );
        }
    }

    #[test]
    fn parabola_strip_with_two_local_minima() {
        // S=(x,v,x^2), x=4u-2. For query (5/32,0.37,2), the
        // stationary cubic is 2x^3-3x-5/32=0. Its unique positive
        // root x=5/4 is globally best: reflecting a negative x lowers
        // the distance, and the derivative has only one positive root.
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                2,
                1,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [-2., 0., 4.],
                    [-2., 1., 4.],
                    [0., 0., -4.],
                    [0., 1., -4.],
                    [2., 0., 4.],
                    [2., 1., 4.],
                ],
                vec![1.; 6],
            )
            .unwrap(),
        );
        check_projection(
            &surface,
            [5. / 32., 0.37, 2.],
            [1.25, 0.37, 1.5625],
            [0.8125, 0.37],
            (35_f64 / 32.).hypot(7. / 16.),
            2e-6,
        );
    }

    #[test]
    fn rational_quarter_cylinder_interior_and_rim() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                2,
                1,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [2., 0., 0.],
                    [2., 0., 4.],
                    [2., 2., 0.],
                    [2., 2., 4.],
                    [0., 2., 0.],
                    [0., 2., 4.],
                ],
                vec![1., 1., w, w, 1., 1.],
            )
            .unwrap(),
        );
        // Exact rational quadratic circle at t=1/4, radius two.
        let (a, b, c) = (9. / 16., 6. * w / 16., 1. / 16.);
        let den = a + b + c;
        let x = 2. * (a + b) / den;
        let y = 2. * (b + c) / den;
        check_projection(
            &surface,
            [3. * x, 3. * y, 1.48],
            [x, y, 1.48],
            [0.25, 0.37],
            4.,
            2e-6,
        );
        check_projection(
            &surface,
            [3. * x, 3. * y, 7.],
            [x, y, 4.],
            [0.25, 1.],
            5.,
            2e-6,
        );
    }

    #[test]
    fn rational_sphere_octant_radial_projection() {
        // Tensor product of exact rational circular quadrants; the
        // midpoint of each parameter is a 45-degree angle.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (x, y, wu) in [(1., 0., 1.), (1., 1., w), (0., 1., 1.)] {
            for (rho, z, wv) in [(2., 0., 1.), (2., 2., w), (0., 2., 1.)] {
                points.push([rho * x, rho * y, z]);
                weights.push(wu * wv);
            }
        }
        let surface = Surface::nurbs(
            NurbsSurface::new(
                3,
                3,
                2,
                2,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
                points,
                weights,
            )
            .unwrap(),
        );
        let z = std::f64::consts::SQRT_2;
        check_projection(
            &surface,
            [3., 3., 3. * z],
            [1., 1., z],
            [0.5, 0.5],
            4.,
            2e-6,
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
