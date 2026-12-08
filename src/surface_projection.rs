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
        let uv = std::array::from_fn(|j| {
            (start.uv[j] + delta[j] / scale * factor).clamp(0., 1.)
        });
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
                let blocked = [
                    outward(start.uv[0], delta[0]),
                    outward(start.uv[1], delta[1]),
                ];
                let delta = match (blocked[0], blocked[1]) {
                    (true, true) => [0., 0.],
                    (true, false) => [0., axis_delta[1]],
                    (false, true) => [axis_delta[0], 0.],
                    (false, false) => delta,
                };
                try_axes = blocked[0] || blocked[1] || !delta.iter().all(|x| x.is_finite());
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
