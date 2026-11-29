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

fn radial(p: Point3) -> (f64, [f64; 2]) {
    let rho = p[0].hypot(p[1]);
    if rho == 0. {
        (rho, [1., 0.])
    } else {
        (rho, [p[0] / rho, p[1] / rho])
    }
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
    fn sample(self, surface: &NurbsSurface, uv: [f64; 2]) -> R<Sample> {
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
        let mut s = surface.evaluate_native(native(self.u, uv[0]), native(self.v, uv[1]))?;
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

fn improve(
    surface: &NurbsSurface,
    mut seed: Seed,
    target: Point3,
    stop: &dyn Fn() -> bool,
) -> R<Point3> {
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
    Ok(seed.sample.point)
}

fn project_nurbs(surface: &NurbsSurface, target: Point3, stop: &dyn Fn() -> bool) -> R<Point3> {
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
    let mut best = seeds
        .first()
        .ok_or("NURBS の探索区間がありません。")?
        .sample
        .point;
    for seed in seeds.into_iter().take(MAX_STARTS) {
        check_cancel(stop)?;
        let candidate = improve(surface, seed, target, stop)?;
        if better(candidate, best, target) {
            best = candidate;
        }
    }
    Ok(best)
}

impl Surface {
    /// Closest point on the bounded, untrimmed surface. Analytic primitive
    /// projections use closed forms. NURBS returns a bounded numerical
    /// candidate; multiple local minima can exist and global optimality is
    /// not guaranteed. Does not project onto a trimmed B-rep face.
    pub fn closest_point(&self, p: Point3, stop: &dyn Fn() -> bool) -> R<Point3> {
        check_cancel(stop)?;
        if !finite(p) {
            return fail("点の座標が無効です。");
        }
        let (rho, direction) = radial(p);
        let lift = |r: f64, z: f64| [r * direction[0], r * direction[1], z];
        match &self.0 {
            Geometry::Plane(plane) => plane.closest(p),
            Geometry::Sphere { r } => {
                let d = length(p);
                if d == 0. {
                    Ok([*r, 0., 0.])
                } else {
                    Ok(p.map(|x| *r * (x / d)))
                }
            }
            Geometry::Frustum { r0, r1, h } => {
                // In the radial meridian, project onto the bounded segment.
                let dr = *r1 - *r0;
                let t = ((rho - *r0) * dr + p[2] * *h) / (dr * dr + *h * *h);
                let t = t.clamp(0., 1.);
                Ok(lift(dr.mul_add(t, *r0), *h * t))
            }
            Geometry::Torus { major, minor } => {
                // The meridian is a circle centered at (major, 0).
                let x = rho - *major;
                let d = x.hypot(p[2]);
                if d == 0. {
                    Ok(lift(*major + *minor, 0.))
                } else {
                    Ok(lift(*major + *minor * (x / d), *minor * (p[2] / d)))
                }
            }
            Geometry::Nurbs(surface) => project_nurbs(surface, p, stop),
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
            sphere.closest_point([0., 0., 10.], &|| false).unwrap(),
            [0., 0., 5.],
            1e-12,
        );
        near(
            sphere.closest_point([0.; 3], &|| false).unwrap(),
            [5., 0., 0.],
            1e-12,
        );
        let cone = Surface::frustum(2., 4., 6.).unwrap();
        near(
            cone.closest_point([3., 0., 3.], &|| false).unwrap(),
            [3., 0., 3.],
            1e-12,
        );
        near(
            cone.closest_point([1., 0., -10.], &|| false).unwrap(),
            [2., 0., 0.],
            1e-12,
        );
        let torus = Surface::torus(10., 2.).unwrap();
        near(
            torus.closest_point([0.; 3], &|| false).unwrap(),
            [8., 0., 0.],
            1e-12,
        );
        near(
            torus.closest_point([10., 0., 5.], &|| false).unwrap(),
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
                .closest_point(p, &|| false)
                .unwrap(),
            expected
        );
    }

    #[test]
    fn bilinear_interior_and_boundary() {
        let s = Surface::nurbs(
            NurbsSurface::bilinear(
                [0., 0., 0.],
                [0., 10., 0.],
                [10., 0., 0.],
                [10., 10., 0.],
            )
            .unwrap(),
        );
        near(
            s.closest_point([2.3, 7.1, 5.], &|| false).unwrap(),
            [2.3, 7.1, 0.],
            1e-7,
        );
        near(
            s.closest_point([-4., 3.7, 1.], &|| false).unwrap(),
            [0., 3.7, 0.],
            1e-7,
        );
    }

    #[test]
    fn curved_nurbs_point_round_trip() {
        let surface = Surface::nurbs(NurbsSurface::panel(40., 30., 12.).unwrap());
        let p = surface.evaluate(0.237, 0.681).unwrap().point;
        near(surface.closest_point(p, &|| false).unwrap(), p, 1e-6);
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
            surface.closest_point([2.3, 7.1, 5.], &|| false).unwrap(),
            [2.3, 7.1, 0.],
            1e-7,
        );
    }

    #[test]
    fn cancel_and_invalid_point() {
        let surface = Surface::nurbs(NurbsSurface::panel(40., 30., 12.).unwrap());
        assert!(surface.closest_point([0.; 3], &|| true).is_err());
        assert!(surface.closest_point([f64::NAN, 0., 0.], &|| false).is_err());
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 2
        };
        assert!(surface.closest_point([1., 2., 3.], &stop).is_err());
    }
}
