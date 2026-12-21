//! Points of an intersection curve found by `double_projection` (the projection behind every
//! boolean's intersection edges) against analytic intersections of planes, cylinders, spheres
//! and tori that meet at a small angle. A point within truck's `TOLERANCE` (1e-6) of both
//! surfaces lies about TOLERANCE / θ off their intersection where they meet at angle θ, so
//! these hold the point itself, not the residual, to a few `TOLERANCE`s.
use truck_modeling::{BoundedCurve, ParametricCurve, Plane, Point3, PolylineCurve, Rad, Surface, Vector3, builder, double_projection};
use truck_shapeops::IntersectionCurveWithParameters;

/// Twice truck's `TOLERANCE`: the projection stops once its next Newton step is shorter than
/// `TOLERANCE`, and the surfaces' own nearest-point searches stop at it.
const LOCATED: f64 = 2.0e-6;

/// The largest error of a test's points, reported with `--nocapture` and held to `LOCATED`.
struct Worst {
    name: &'static str,
    error: f64,
    at: String,
    points: usize,
}

impl Worst {
    fn new(name: &'static str) -> Self {
        Self { name, error: 0.0, at: String::new(), points: 0 }
    }

    fn record(&mut self, error: f64, at: impl FnOnce() -> String) {
        self.points += 1;
        if !(error <= self.error) {
            self.error = error;
            self.at = at();
        }
    }

    fn check(self, bound: f64) {
        eprintln!("{}: worst error {:e} over {} points ({})", self.name, self.error, self.points, self.at);
        assert!(self.error <= bound, "{}: {} by {:e}", self.name, self.at, self.error);
    }
}

fn revolved(edge: &truck_modeling::Edge) -> Surface {
    let shell = builder::rsweep(edge, Point3::new(0.0, 0.0, 0.0), Vector3::unit_z(), Rad(std::f64::consts::TAU));
    shell.face_iter().next().unwrap().surface()
}

/// The unit sphere about the origin, revolved about Z.
fn sphere() -> Surface {
    let (a, b) = (builder::vertex(Point3::new(0.0, 0.0, -1.0)), builder::vertex(Point3::new(0.0, 0.0, 1.0)));
    revolved(&builder::circle_arc(&a, &b, Point3::new(1.0, 0.0, 0.0)))
}

/// The cylinder x² + y² = 1, revolved about Z.
fn cylinder() -> Surface {
    let (a, b) = (builder::vertex(Point3::new(1.0, 0.0, -5.0)), builder::vertex(Point3::new(1.0, 0.0, 5.0)));
    revolved(&builder::line(&a, &b))
}

/// The top of the torus with major radius 2 and minor radius 1/2 about Z: its tube's arc from
/// (1.6, 0, 0.3) over (2, 0, 0.5) to (2.4, 0, 0.3), revolved.
fn torus_top() -> Surface {
    let (a, b) = (builder::vertex(Point3::new(1.6, 0.0, 0.3)), builder::vertex(Point3::new(2.4, 0.0, 0.3)));
    revolved(&builder::circle_arc(&a, &b, Point3::new(2.0, 0.0, 0.5)))
}

fn plane_z(h: f64) -> Surface {
    Surface::Plane(Plane::new(Point3::new(0.0, 0.0, h), Point3::new(1.0, 0.0, h), Point3::new(0.0, 1.0, h)))
}

fn plane_y(h: f64) -> Surface {
    Surface::Plane(Plane::new(Point3::new(0.0, h, 0.0), Point3::new(0.0, h, 1.0), Point3::new(1.0, h, 0.0)))
}

/// The plane y = 1 − δ cuts the cylinder in the lines x = ±√(1 − (1 − δ)²), meeting it at an
/// angle of about √(2δ). Seeds a few thousandths off the line project onto it.
#[test]
fn near_tangent_plane_cuts_a_cylinder_on_its_analytic_lines() {
    let mut worst = Worst::new("near_tangent_plane_cuts_a_cylinder_on_its_analytic_lines");
    for delta in [1e-3_f64, 1e-4, 1e-5] {
        let h = 1.0 - delta;
        let x0 = (1.0 - h * h).sqrt();
        let (c, p) = (cylinder(), plane_y(h));
        for k in 0..40 {
            let z = -2.0 + f64::from(k) * 0.1;
            for off in [0.002, 0.005, 0.01] {
                let seed = Point3::new(x0 + off, h + off, z);
                let (q, _, _) = double_projection(&c, None, &p, None, seed, Vector3::unit_z(), 100)
                    .unwrap_or_else(|| panic!("no projection for delta {delta:e}, z {z}, offset {off}"));
                let error = (q.x.abs() - x0).abs().max((q.y - h).abs()).max((q.z - z).abs());
                worst.record(error, || format!("delta {delta:e}, z {z}, offset {off}: {q:?} is off x = ±{x0}"));
            }
        }
    }
    worst.check(LOCATED);
}

/// The plane z = 1 − δ cuts the unit sphere in the circle of radius √(1 − (1 − δ)²) about its pole.
#[test]
fn near_tangent_plane_cuts_a_sphere_on_its_analytic_circle() {
    let mut worst = Worst::new("near_tangent_plane_cuts_a_sphere_on_its_analytic_circle");
    for delta in [1e-2_f64, 1e-3, 1e-4] {
        let h = 1.0 - delta;
        let rho = (1.0 - h * h).sqrt();
        let (s, p) = (sphere(), plane_z(h));
        for k in 0..64 {
            let th = 0.3 + f64::from(k) * std::f64::consts::TAU / 64.0;
            for off in [0.002, 0.005] {
                let seed = Point3::new((rho + off) * th.cos(), (rho + off) * th.sin(), h - off);
                let tangent = Vector3::new(-th.sin(), th.cos(), 0.0);
                let (q, _, _) = double_projection(&s, None, &p, None, seed, tangent, 100)
                    .unwrap_or_else(|| panic!("no projection for delta {delta:e}, angle {th}, offset {off}"));
                let error = ((q.x * q.x + q.y * q.y).sqrt() - rho).abs().max((q.z - h).abs());
                worst.record(error, || format!("delta {delta:e}, angle {th}, offset {off}: {q:?} is off the circle of radius {rho}"));
            }
        }
    }
    worst.check(LOCATED);
}

/// The plane z = 1/2 − δ cuts the torus' top in the circles of radii 2 ± w about Z, with
/// w = √(1/4 − (1/2 − δ)²).
#[test]
fn near_tangent_plane_cuts_a_torus_on_its_analytic_circles() {
    let mut worst = Worst::new("near_tangent_plane_cuts_a_torus_on_its_analytic_circles");
    for delta in [1e-3_f64, 1e-4, 1e-5] {
        let h = 0.5 - delta;
        let w = (0.25 - h * h).sqrt();
        let (t, p) = (torus_top(), plane_z(h));
        for k in 0..32 {
            let th = 0.1 + f64::from(k) * std::f64::consts::TAU / 32.0;
            for (radius, off) in [(2.0 + w, 0.003), (2.0 - w, -0.003)] {
                let seed = Point3::new((radius + off) * th.cos(), (radius + off) * th.sin(), h - off.abs());
                let tangent = Vector3::new(-th.sin(), th.cos(), 0.0);
                let (q, _, _) = double_projection(&t, None, &p, None, seed, tangent, 100)
                    .unwrap_or_else(|| panic!("no projection for delta {delta:e}, angle {th}, radius {radius}"));
                let r = (q.x * q.x + q.y * q.y).sqrt();
                let error = ((r - 2.0).abs() - w).abs().max((q.z - h).abs());
                worst.record(error, || format!("delta {delta:e}, angle {th}: {q:?} is off the circles of radii 2 ± {w}"));
            }
        }
    }
    worst.check(LOCATED);
}

/// A boolean's intersection edge: a polyline leader a few thousandths off the line where the plane
/// y = 1 − 1e-5 grazes the cylinder, projected into an intersection curve. Its ends and the points
/// between them lie on the analytic line.
#[test]
fn grazing_intersection_curve_follows_the_analytic_line() {
    let mut worst = Worst::new("grazing_intersection_curve_follows_the_analytic_line");
    let h = 1.0_f64 - 1e-5;
    let x0 = (1.0 - h * h).sqrt();
    let leader = PolylineCurve(vec![Point3::new(x0 + 0.003, h + 0.002, -1.0), Point3::new(x0 + 0.003, h + 0.002, 1.0)]);
    let curve = IntersectionCurveWithParameters::try_new(cylinder(), plane_y(h), leader, 0.01).expect("the leader projects onto the line");
    let (lo, hi) = curve.range_tuple();
    for i in 0..=20 {
        let t = lo + (hi - lo) * f64::from(i) / 20.0;
        let q = curve.subs(t);
        let error = (q.x - x0).abs().max((q.y - h).abs());
        worst.record(error, || format!("t {t}: {q:?} is off x = {x0}"));
    }
    worst.check(LOCATED);
}

/// The plane y = 1 touches the cylinder along the line x = 0: there the two normals are parallel
/// and the Newton system singular. A projection may fail there, but a point it gives lies on both
/// surfaces (truck's `near` allows `TOLERANCE` in each coordinate, so within √3 · 1e-6 < `LOCATED`
/// of each), and it gives up in bounded time.
#[test]
fn tangent_contact_returns_a_point_on_both_surfaces_or_none() {
    let mut worst = Worst::new("tangent_contact_returns_a_point_on_both_surfaces_or_none");
    let (c, p) = (cylinder(), plane_y(1.0));
    let mut found = 0;
    for k in 0..40 {
        let z = -2.0 + f64::from(k) * 0.1;
        for (dx, dy) in [(0.0, 0.01), (0.003, 0.002), (0.01, -0.004), (1e-4, 1e-4), (0.0, 0.0)] {
            let seed = Point3::new(dx, 1.0 + dy, z);
            for direction in [Vector3::unit_z(), Vector3::new(1.0, 0.0, 1.0)] {
                let Some((q, _, _)) = double_projection(&c, None, &p, None, seed, direction, 100) else {
                    continue;
                };
                found += 1;
                let residual = ((q.x * q.x + q.y * q.y).sqrt() - 1.0).abs().max((q.y - 1.0).abs());
                worst.record(residual, || format!("z {z}, seed {seed:?}, direction {direction:?}: {q:?}"));
            }
        }
    }
    eprintln!("tangent contact: {found} of 400 seeds projected");
    worst.check(LOCATED);
}

/// Planes y = 1 − δ for δ down to 1e-9 graze the cylinder at angles down to about 4.5e-5, where
/// the Newton system's determinant is that small and a step from a seed a few thousandths off
/// overshoots by far more than the seed's own distance. Every seed still projects onto the
/// analytic line.
#[test]
fn nearly_tangent_plane_still_projects_onto_the_cylinder_lines() {
    let mut worst = Worst::new("nearly_tangent_plane_still_projects_onto_the_cylinder_lines");
    for delta in [1e-6_f64, 1e-7, 1e-8, 1e-9] {
        let h = 1.0 - delta;
        let x0 = (delta * (2.0 - delta)).sqrt();
        let (c, p) = (cylinder(), plane_y(h));
        for k in 0..20 {
            let z = -1.0 + f64::from(k) * 0.1;
            for off in [0.001, 0.003] {
                let seed = Point3::new(x0 + off, h + off, z);
                let (q, _, _) = double_projection(&c, None, &p, None, seed, Vector3::unit_z(), 100)
                    .unwrap_or_else(|| panic!("no projection for delta {delta:e}, z {z}, offset {off}"));
                let error = (q.x.abs() - x0).abs().max((q.y - h).abs()).max((q.z - z).abs());
                worst.record(error, || format!("delta {delta:e}, z {z}, offset {off}: {q:?} is off x = ±{x0}"));
            }
        }
    }
    worst.check(LOCATED);
}

/// The plane z = 1 touches the unit sphere only at its pole, where the normals are parallel and
/// the Newton system singular in every direction. A projection there either fails or gives a
/// point on both surfaces, never one off them, and stops within its trials.
#[test]
fn point_contact_returns_a_point_on_both_surfaces_or_none() {
    let mut worst = Worst::new("point_contact_returns_a_point_on_both_surfaces_or_none");
    let (s, p) = (sphere(), plane_z(1.0));
    let mut found = 0;
    for k in 0..16 {
        let th = 0.2 + f64::from(k) * std::f64::consts::TAU / 16.0;
        for (r, dz) in [(0.0, 0.01), (1e-4, 0.0), (0.003, -0.002), (0.01, 0.004)] {
            let seed = Point3::new(r * th.cos(), r * th.sin(), 1.0 + dz);
            let tangent = Vector3::new(-th.sin(), th.cos(), 0.0);
            let Some((q, _, _)) = double_projection(&s, None, &p, None, seed, tangent, 100) else {
                continue;
            };
            found += 1;
            let residual = ((q.x * q.x + q.y * q.y + q.z * q.z).sqrt() - 1.0).abs().max((q.z - 1.0).abs());
            worst.record(residual, || format!("seed {seed:?}, tangent {tangent:?}: {q:?}"));
        }
    }
    eprintln!("point contact: {found} of 64 seeds projected");
    worst.check(LOCATED);
}
