//! Independent, constant-radius rolling-ball fillets between two mathematical surfaces.
//! The caller selects a branch with UV picks and normal sides, and a monotone
//! centre-rail guide. Output is a sampled-validated rational patch chain, not
//! a certified global intersection or a trimmed/stitched B-rep.
use super::{NurbsSurface, Point3, Surface, add, cross, dot, mul, norm, sub};

type Uv = [f64; 4];
type Row = [[f64; 4]; 3];

/// Explicit selection of the normal side of each input surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Positive,
    Negative,
}
impl Side {
    fn sign(self) -> f64 {
        match self {
            Self::Positive => 1.0,
            Self::Negative => -1.0,
        }
    }
}

/// Centre-rail slicing planes are perpendicular to end-start. The guide
/// positions need not lie on the centre rail itself. UV picks select a local
/// branch at the first plane; they are normalized and ordered A.u,A.v,B.u,B.v.
#[derive(Clone, Copy, Debug)]
pub struct FilletOptions {
    pub radius: f64,
    pub distance_tolerance: f64,
    pub angle_tolerance_radians: f64,
    pub start: Point3,
    pub end: Point3,
    pub seed: [f64; 4],
    pub sides: [Side; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Unwrapped normalized UVs (periodic axes can exceed [0,1]).
    pub uv: [f64; 4],
    pub center: Point3,
    pub points: [Point3; 2],
    pub offset_error: f64,
}

#[derive(Clone, Debug)]
pub struct Fillet {
    /// Ordered rational patches, U along the rail and V along the circular section.
    pub patches: Vec<Surface>,
    pub contacts: Vec<Contact>,
    /// Maximum measured errors at the finite verification probes, not bounds.
    pub max_position_error: f64,
    pub max_radius_error: f64,
    pub max_angle_error_radians: f64,
    pub max_offset_error: f64,
}

/// No partial successful geometry is returned on cancellation or failure.
#[derive(Clone, Debug, PartialEq)]
pub enum FilletError {
    InvalidOptions,
    Cancelled,
    Evaluation(String),
    Singular,
    ContactNotFound,
    BranchJump,
    DegenerateArc,
    FitTolerance,
}

impl std::fmt::Display for FilletError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidOptions => f.write_str("invalid fillet options"),
            Self::Cancelled => f.write_str("fillet cancelled"),
            Self::Evaluation(reason) => write!(f, "support/patch evaluation: {reason}"),
            Self::Singular => f.write_str("offset intersection is singular or tangent"),
            Self::ContactNotFound => f.write_str("no convergent contact in the bounded support/selected branch"),
            Self::BranchJump => f.write_str("selected contact branch could not be tracked without a parameter or orientation jump"),
            Self::DegenerateArc => f.write_str("contact normals do not define an unambiguous minor circular arc"),
            Self::FitTolerance => f.write_str("rational fillet fit exceeded its work budget or geometric tolerance"),
        }
    }
}
impl std::error::Error for FilletError {}

type Result<T> = std::result::Result<T, FilletError>;

fn finite(p: Point3) -> bool {
    p.iter().all(|x| x.is_finite())
}
fn unit(v: Point3) -> Result<Point3> {
    let l = norm(v);
    if l > 0.0 && l.is_finite() {
        Ok(mul(v, 1.0 / l))
    } else {
        Err(FilletError::Singular)
    }
}
fn cancel(stop: &dyn Fn() -> bool) -> Result<()> {
    if stop() {
        Err(FilletError::Cancelled)
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Offset {
    point: Point3,
    radial: Point3,
    delta: Point3,
    tangents: [Point3; 2],
}

/// Differentiate the normal analytically, leaving the shared evaluator untouched.
fn offset(
    s: &Surface,
    uv: [f64; 2],
    side: Side,
    r: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Offset> {
    cancel(stop)?;
    let j = s
        .derivatives2(uv[0], uv[1], stop)
        .map_err(FilletError::Evaluation)?;
    let n = j.first.normal().map_err(FilletError::Evaluation)?;
    let (a, b) = (j.first.du, j.first.dv);
    let length = norm(cross(a, b));
    let dnormal = |x: Point3| mul(sub(x, mul(n, dot(n, x))), side.sign() / length);
    let nu = dnormal(add(cross(j.duu, b), cross(a, j.duv)));
    let nv = dnormal(add(cross(j.duv, b), cross(a, j.dvv)));
    let delta = mul(n, side.sign() * r);
    let tangents = [add(a, mul(nu, r)), add(b, mul(nv, r))];
    if !finite(delta) || !tangents.iter().copied().all(finite) {
        return Err(FilletError::Singular);
    }
    Ok(Offset {
        point: j.first.point,
        radial: mul(n, -side.sign()),
        delta,
        tangents,
    })
}

struct Solver<'a> {
    surfaces: [&'a Surface; 2],
    options: FilletOptions,
    axis: Point3,
    periodic: [bool; 4],
    stop: &'a dyn Fn() -> bool,
}

#[derive(Clone, Copy)]
struct Section {
    contact: Contact,
    radial: [Point3; 2],
    branch_orientation: bool,
}

impl Solver<'_> {
    fn chart(&self, x: Uv) -> Uv {
        std::array::from_fn(|i| {
            if self.periodic[i] {
                x[i].rem_euclid(1.0)
            } else {
                x[i].clamp(0.0, 1.0)
            }
        })
    }

    fn state(&self, x: Uv, station: Point3) -> Result<([Offset; 2], Uv, [[f64; 4]; 4])> {
        let p = self.chart(x);
        let a = offset(
            self.surfaces[0],
            [p[0], p[1]],
            self.options.sides[0],
            self.options.radius,
            self.stop,
        )?;
        let b = offset(
            self.surfaces[1],
            [p[2], p[3]],
            self.options.sides[1],
            self.options.radius,
            self.stop,
        )?;
        // Subtract original points first, not two large world-space centres.
        let d = add(sub(a.point, b.point), sub(a.delta, b.delta));
        let h = dot(add(sub(a.point, station), a.delta), self.axis);
        let cols = [
            a.tangents[0],
            a.tangents[1],
            mul(b.tangents[0], -1.0),
            mul(b.tangents[1], -1.0),
        ];
        let jac = std::array::from_fn(|i| {
            std::array::from_fn(|k| {
                if i < 3 {
                    cols[k][i]
                } else if k < 2 {
                    dot(cols[k], self.axis)
                } else {
                    0.0
                }
            })
        });
        Ok(([a, b], [d[0], d[1], d[2], h], jac))
    }

    fn section(&self, t: f64, seed: Uv) -> Result<Section> {
        let station = add(
            self.options.start,
            mul(sub(self.options.end, self.options.start), t),
        );
        let tol = self.options.distance_tolerance * 0.1;
        let mut x = seed;
        for _ in 0..40 {
            cancel(self.stop)?;
            let ([a, b], f, jac) = self.state(x, station)?;
            let err = residual(f);
            if !err.is_finite() {
                return Err(FilletError::Singular);
            }
            // Also require full rank at convergence: do not report an
            // arbitrary section when there are infinitely many local roots.
            let dx = solve(jac, f.map(|v| -v)).ok_or(FilletError::Singular)?;
            if err <= tol {
                if uv_distance(seed, x) > 0.25 + 16.0 * f64::EPSILON {
                    return Err(FilletError::BranchJump);
                }
                let center = add(a.point, a.delta);
                let offset_error = norm(add(sub(a.point, b.point), sub(a.delta, b.delta)));
                if !finite(center) || !offset_error.is_finite() {
                    return Err(FilletError::Singular);
                }
                // A jump across a fold reverses the orientation of the
                // offset intersection relative to the guide plane.
                let na = unit(cross(a.tangents[0], a.tangents[1]))?;
                let nb = unit(cross(b.tangents[0], b.tangents[1]))?;
                let direction = dot(cross(na, nb), self.axis);
                if !direction.is_finite() || direction.abs() <= 1e-12 {
                    return Err(FilletError::Singular);
                }
                return Ok(Section {
                    contact: Contact {
                        uv: x,
                        center,
                        points: [a.point, b.point],
                        offset_error,
                    },
                    radial: [a.radial, b.radial],
                    branch_orientation: direction > 0.0,
                });
            }
            let scale = (0.125 / max_abs(dx)).min(1.0);
            let mut next = None;
            for k in 0..12 {
                let alpha = scale * 0.5_f64.powi(k);
                let trial = std::array::from_fn(|i| {
                    let y = x[i] + alpha * dx[i];
                    if self.periodic[i] {
                        y
                    } else {
                        y.clamp(0.0, 1.0)
                    }
                });
                match self.state(trial, station) {
                    Ok((_, q, _)) if residual(q) < err => {
                        next = Some(trial);
                        break;
                    }
                    Err(FilletError::Cancelled) => return Err(FilletError::Cancelled),
                    _ => {}
                }
            }
            x = next.ok_or(FilletError::ContactNotFound)?;
        }
        Err(FilletError::ContactNotFound)
    }
}

fn residual(v: Uv) -> f64 {
    norm([v[0], v[1], v[2]]).hypot(v[3])
}
fn max_abs(x: Uv) -> f64 {
    x.into_iter().map(f64::abs).fold(0.0, f64::max)
}
fn uv_distance(a: Uv, b: Uv) -> f64 {
    max_abs(std::array::from_fn(|i| a[i] - b[i]))
}

/// Column-scaled elimination with pivoting; singular or nonfinite systems fail.
fn solve(mut a: [[f64; 4]; 4], mut b: Uv) -> Option<Uv> {
    let scales: Uv = std::array::from_fn(|i| a.iter().map(|row| row[i].abs()).fold(0.0, f64::max));
    if scales.iter().any(|s| !s.is_finite() || *s <= 0.0) {
        return None;
    }
    for row in &mut a {
        for (v, s) in row.iter_mut().zip(scales) {
            *v /= s;
        }
    }
    for i in 0..4 {
        let p = (i..4).max_by(|&j, &k| a[j][i].abs().total_cmp(&a[k][i].abs()))?;
        a.swap(i, p);
        b.swap(i, p);
        let pivot = a[i][i];
        if !pivot.is_finite() || pivot.abs() <= 1e-12 {
            return None;
        }
        let row = a[i];
        let rhs = b[i];
        for (j, target) in a.iter_mut().enumerate().skip(i + 1) {
            let factor = target[i] / pivot;
            for (v, p) in target.iter_mut().zip(row) {
                *v -= factor * p;
            }
            b[j] -= factor * rhs;
        }
    }
    let mut x = [0.0; 4];
    for i in (0..4).rev() {
        let tail: f64 = a[i].iter().zip(x).skip(i + 1).map(|(a, x)| a * x).sum();
        x[i] = (b[i] - tail) / a[i][i];
    }
    for (x, s) in x.iter_mut().zip(scales) {
        *x /= s;
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

fn arc_row(s: Section, origin: Point3, radius: f64) -> Result<Row> {
    let [a, b] = s.radial;
    let d = dot(a, b).clamp(-1.0, 1.0);
    if 1.0 - d < 1e-10 || 1.0 + d < 1e-8 {
        return Err(FilletError::DegenerateArc);
    }
    let c = sub(s.contact.center, origin);
    let w = ((1.0 + d) * 0.5).sqrt();
    let points = [
        add(c, mul(a, radius)),
        add(c, mul(add(a, b), radius / (1.0 + d))),
        add(c, mul(b, radius)),
    ];
    Ok(std::array::from_fn(|i| {
        let weight = if i == 1 { w } else { 1.0 };
        [
            points[i][0] * weight,
            points[i][1] * weight,
            points[i][2] * weight,
            weight,
        ]
    }))
}

fn row_op(a: Row, b: Row, factor: f64) -> Row {
    std::array::from_fn(|i| std::array::from_fn(|j| a[i][j] + factor * b[i][j]))
}
fn slope(rows: &[Row], i: usize) -> Row {
    let last = rows.len() - 1;
    // Shared homogeneous derivatives at joins; second-order endpoint differences.
    if i == 0 {
        row_op(row_op(rows[1], rows[0], -0.75), rows[2], -0.25).map(|r| r.map(|v| v * 2.0))
    } else if i == last {
        row_op(
            row_op(rows[last - 1], rows[last], -0.75),
            rows[last - 2],
            -0.25,
        )
        .map(|r| r.map(|v| v * -2.0))
    } else {
        row_op(rows[i + 1], rows[i - 1], -1.0).map(|r| r.map(|v| v * 0.5))
    }
}

fn patch(rows: &[Row], i: usize, origin: Point3) -> Result<Surface> {
    let ctrl = [
        rows[i],
        row_op(rows[i], slope(rows, i), 1.0 / 3.0),
        row_op(rows[i + 1], slope(rows, i + 1), -1.0 / 3.0),
        rows[i + 1],
    ];
    let mut points = Vec::with_capacity(12);
    let mut weights = Vec::with_capacity(12);
    for [x, y, z, w] in ctrl.into_iter().flatten() {
        if !(1e-6..=1e6).contains(&w) {
            return Err(FilletError::FitTolerance);
        }
        points.push(add(origin, [x / w, y / w, z / w]));
        weights.push(w);
    }
    let n = NurbsSurface::new(
        4,
        3,
        3,
        2,
        vec![0., 0., 0., 0., 1., 1., 1., 1.],
        vec![0., 0., 0., 1., 1., 1.],
        points,
        weights,
    )
    .map_err(FilletError::Evaluation)?;
    Ok(Surface::nurbs(n))
}

fn arc_point(row: Row, t: f64, origin: Point3) -> Point3 {
    let b = [(1.0 - t).powi(2), 2.0 * t * (1.0 - t), t * t];
    let h: [f64; 4] = std::array::from_fn(|j| row.iter().zip(b).map(|(r, w)| r[j] * w).sum());
    add(origin, [h[0] / h[3], h[1] / h[3], h[2] / h[3]])
}

fn attempt(solver: &Solver<'_>, n: usize) -> Result<Fillet> {
    let opt = solver.options;
    let mut sections: Vec<Section> = Vec::with_capacity(n + 1);
    let mut rows = Vec::with_capacity(n + 1);
    let mut seed = opt.seed;
    for i in 0..=n {
        let s = solver.section(i as f64 / n as f64, seed)?;
        if sections
            .last()
            .is_some_and(|previous| previous.branch_orientation != s.branch_orientation)
        {
            return Err(FilletError::BranchJump);
        }
        seed = s.contact.uv;
        rows.push(arc_row(s, opt.start, opt.radius)?);
        sections.push(s);
    }
    let mut out = Fillet {
        patches: Vec::with_capacity(n),
        contacts: sections.iter().map(|s| s.contact).collect(),
        max_position_error: 0.0,
        max_radius_error: 0.0,
        max_angle_error_radians: 0.0,
        max_offset_error: 0.0,
    };
    let mut orientation = None;
    for i in 0..n {
        cancel(solver.stop)?;
        let p = patch(&rows, i, opt.start)?;
        for k in 0..=4 {
            let u = f64::from(k) / 4.0;
            let s = match k {
                0 => sections[i],
                4 => sections[i + 1],
                _ => {
                    let guess = std::array::from_fn(|j| {
                        sections[i].contact.uv[j] * (1.0 - u) + sections[i + 1].contact.uv[j] * u
                    });
                    solver.section((i as f64 + u) / n as f64, guess)?
                }
            };
            if s.branch_orientation != sections[i].branch_orientation {
                return Err(FilletError::BranchJump);
            }
            let row = arc_row(s, opt.start, opt.radius)?;
            out.max_offset_error = out.max_offset_error.max(s.contact.offset_error);
            for l in 0..=8 {
                let v = f64::from(l) / 8.0;
                let sample = p.evaluate(u, v).map_err(FilletError::Evaluation)?;
                let expected = arc_point(row, v, opt.start);
                let radial = sub(sample.point, s.contact.center);
                let radius_error = (norm(radial) - opt.radius).abs();
                let mut position_error = norm(sub(sample.point, expected));
                // Compare boundary points to the actual input support, not just
                // the circular arc reconstructed from the offset intersection.
                if l == 0 || l == 8 {
                    position_error = position_error.max(norm(sub(
                        sample.point,
                        s.contact.points[if l == 8 { 1 } else { 0 }],
                    )));
                }
                let normal = sample.normal().map_err(FilletError::Evaluation)?;
                let target = if l == 0 {
                    s.radial[0]
                } else if l == 8 {
                    s.radial[1]
                } else {
                    unit(sub(expected, s.contact.center))?
                };
                let alignment = dot(normal, target);
                let angle = norm(cross(normal, target))
                    .clamp(0.0, 1.0)
                    .atan2(alignment.abs());
                if !position_error.is_finite()
                    || !radius_error.is_finite()
                    || !angle.is_finite()
                    || !alignment.is_finite()
                    || position_error > opt.distance_tolerance
                    || radius_error > opt.distance_tolerance
                    || angle > opt.angle_tolerance_radians
                    || orientation.is_some_and(|sign: bool| sign != (alignment > 0.0))
                {
                    return Err(FilletError::FitTolerance);
                }
                orientation = Some(alignment > 0.0);
                out.max_position_error = out.max_position_error.max(position_error);
                out.max_radius_error = out.max_radius_error.max(radius_error);
                out.max_angle_error_radians = out.max_angle_error_radians.max(angle);
            }
        }
        out.patches.push(p);
    }
    Ok(out)
}

/// Trace and fit one locally selected, monotone branch on two untrimmed supports.
/// Uses finite probes, so neither global uniqueness nor absence of unseen
/// self-intersections is certified. Input surfaces are never modified.
pub fn fillet_surfaces(
    a: &Surface,
    b: &Surface,
    options: FilletOptions,
    stop: &dyn Fn() -> bool,
) -> Result<Fillet> {
    cancel(stop)?;
    if !options.radius.is_finite()
        || options.radius <= 0.0
        || !options.distance_tolerance.is_finite()
        || options.distance_tolerance <= 0.0
        || options.distance_tolerance >= options.radius * 0.1
        || !options.angle_tolerance_radians.is_finite()
        || !(0.0 < options.angle_tolerance_radians && options.angle_tolerance_radians <= 0.1)
        || !finite(options.start)
        || !finite(options.end)
        || !options.seed.iter().all(|x| (0.0..=1.0).contains(x))
    {
        return Err(FilletError::InvalidOptions);
    }
    let axis = unit(sub(options.end, options.start)).map_err(|_| FilletError::InvalidOptions)?;
    let (au, av) = a.periodic();
    let (bu, bv) = b.periodic();
    let solver = Solver {
        surfaces: [a, b],
        options,
        axis,
        periodic: [au, av, bu, bv],
        stop,
    };
    // A fresh trace at each resolution; a coarse failure does not authorize a
    // partial result or switching to a different sign combination.
    let mut last = FilletError::FitTolerance;
    for n in [4, 8, 16, 32, 64] {
        match attempt(&solver, n) {
            Ok(fillet) => return Ok(fillet),
            Err(
                e @ (FilletError::Cancelled
                | FilletError::InvalidOptions
                | FilletError::DegenerateArc),
            ) => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_kernel::PlaneSurface;

    fn planes() -> (Surface, Surface) {
        (
            Surface::from_plane(
                PlaneSurface::new([0., 0., 0.], [10., 0., 0.], [0., 8., 0.]).unwrap(),
            ),
            Surface::from_plane(
                PlaneSurface::new([0., 0., 0.], [0., 8., 0.], [0., 0., 10.]).unwrap(),
            ),
        )
    }

    fn options() -> FilletOptions {
        FilletOptions {
            radius: 1.,
            distance_tolerance: 1e-7,
            angle_tolerance_radians: 1e-6,
            start: [1., 0., 1.],
            end: [1., 8., 1.],
            seed: [0.1, 0., 0., 0.1],
            sides: [Side::Positive; 2],
        }
    }

    #[test]
    fn independent_planes_exact_quarter_cylinder_to_both_boundaries() {
        let (a, b) = planes();
        let f = fillet_surfaces(&a, &b, options(), &|| false).unwrap();
        assert_eq!(
            f.contacts.first().unwrap().points,
            [[1., 0., 0.], [0., 0., 1.]]
        );
        assert!((f.contacts.last().unwrap().center[1] - 8.).abs() < 1e-7);
        for p in &f.patches {
            for i in 0..=13 {
                for j in 0..=17 {
                    let u = f64::from(i) / 13.;
                    let v = f64::from(j) / 17.;
                    let q = p.evaluate(u, v).unwrap();
                    let radial = [q.point[0] - 1., 0., q.point[2] - 1.];
                    assert!((norm(radial) - 1.).abs() < 1e-7);
                    assert!(norm(cross(radial, q.normal().unwrap())) < 1e-6);
                    assert!((0.0..=8.0 + 1e-7).contains(&q.point[1]));
                }
            }
        }
        assert!(f.max_radius_error < 1e-7 && f.max_angle_error_radians < 1e-6);
    }

    #[test]
    fn independent_curved_nurbs_supports_have_analytic_contact_lines() {
        // A: z = 0.1*(x-1)^2, B: x = 0.1*(z-1)^2, both extruded
        // along Y. At x=1 or z=1 their normals are +Z or +X.
        let a = Surface::nurbs(
            NurbsSurface::new(
                3,
                2,
                2,
                1,
                vec![0., 0., 0., 1., 1., 1.],
                vec![0., 0., 1., 1.],
                vec![
                    [0., 0., 0.1],
                    [0., 8., 0.1],
                    [1., 0., -0.1],
                    [1., 8., -0.1],
                    [2., 0., 0.1],
                    [2., 8., 0.1],
                ],
                vec![1.; 6],
            )
            .unwrap(),
        );
        let b = Surface::nurbs(
            NurbsSurface::new(
                2,
                3,
                1,
                2,
                vec![0., 0., 1., 1.],
                vec![0., 0., 0., 1., 1., 1.],
                vec![
                    [0.1, 0., 0.],
                    [-0.1, 0., 1.],
                    [0.1, 0., 2.],
                    [0.1, 8., 0.],
                    [-0.1, 8., 1.],
                    [0.1, 8., 2.],
                ],
                vec![1.; 6],
            )
            .unwrap(),
        );
        let mut o = options();
        o.seed = [0.5, 0., 0., 0.5];
        let f = fillet_surfaces(&a, &b, o, &|| false).unwrap();
        for c in &f.contacts {
            assert!(norm(sub(c.center, [1., c.center[1], 1.])) < 1e-7);
            assert!(norm(sub(c.points[0], [1., c.center[1], 0.])) < 1e-7);
            assert!(norm(sub(c.points[1], [0., c.center[1], 1.])) < 1e-7);
        }
        assert!(f.max_radius_error < 1e-7 && f.max_angle_error_radians < 1e-6);
    }

    #[test]
    fn rejects_outside_support_parallel_invalid_and_cancelled() {
        let (a, b) = planes();
        let mut o = options();
        o.end[1] = 9.;
        assert!(fillet_surfaces(&a, &b, o, &|| false).is_err());
        assert!(matches!(
            fillet_surfaces(&a, &a, options(), &|| false),
            Err(FilletError::Singular)
        ));
        o = options();
        o.radius = f64::NAN;
        assert!(matches!(
            fillet_surfaces(&a, &b, o, &|| false),
            Err(FilletError::InvalidOptions)
        ));
        assert!(matches!(
            fillet_surfaces(&a, &b, options(), &|| true),
            Err(FilletError::Cancelled)
        ));
    }

    #[test]
    fn cylinder_plane_pick_selects_two_distinct_branches() {
        let a = Surface::frustum(5., 5., 8.).unwrap();
        let b = Surface::plane(20., 20.).unwrap();
        let mut o = options();
        o.start = [3., 0., 1.];
        o.end = [5., 0., 1.];
        o.distance_tolerance = 0.002;
        o.angle_tolerance_radians = 0.01;
        let mut results = Vec::new();
        for sign in [1., -1.] {
            let y = sign * 27_f64.sqrt();
            o.seed = [
                if sign > 0. { 1. / 6. } else { 5. / 6. },
                0.125,
                0.65,
                0.5 + y / 20.,
            ];
            let f = fillet_surfaces(&a, &b, o, &|| false).unwrap();
            for c in &f.contacts {
                assert!(c.center[1] * sign > 0.);
                assert!((c.center[0].hypot(c.center[1]) - 6.).abs() < 0.0002);
                assert!((c.center[2] - 1.).abs() < 0.0002);
            }
            assert!(f.max_radius_error <= o.distance_tolerance);
            assert!(f.max_angle_error_radians <= o.angle_tolerance_radians);
            results.push(f.contacts[0].center);
        }
        assert!(norm(sub(results[0], results[1])) > 10.);
    }

    #[test]
    fn periodic_chart_crosses_cylinder_seam_without_a_jump() {
        let a = Surface::frustum(5., 5., 8.).unwrap();
        let b = Surface::plane(20., 20.).unwrap();
        let mut o = options();
        o.start = [0., -1., 1.];
        o.end = [0., 1., 1.];
        o.seed = [
            1. - (1_f64 / 6.).asin() / std::f64::consts::TAU,
            0.125,
            0.8,
            0.45,
        ];
        o.distance_tolerance = 0.002;
        o.angle_tolerance_radians = 0.01;
        let f = fillet_surfaces(&a, &b, o, &|| false).unwrap();
        assert!(f.contacts.last().unwrap().uv[0] > 1.);
        assert!(f.contacts.iter().all(|c| c.center[0] > 5.));
    }
}
