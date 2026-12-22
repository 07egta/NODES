//! STEP geometry (ISO 10303-42 entities) to kernel curves and surfaces.
//!
//! Points, placements, lines, conics (ellipses, hyperbolas and parabolas), B-splines (plain and rational), elementary surfaces and
//! swept surfaces, with exact offsets of planes, cylinders, cones, spheres and regular tori.
//! Free-form offsets and offsets through collapsed radii remain explicit import warnings.
//! Edge curves are trimmed to their vertices here, so every kernel edge runs
//! exactly from its start vertex to its end vertex. Lengths are scaled to millimetres while
//! reading.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use mt::{BoundedCurve, Cut, InnerSpace, Invertible, MetricSpace, ParametricCurve, ParametricSurface3D, SearchNearestParameter};
use solidcraft_geom::Ring;
use truck_modeling as mt;

use super::Ctx;
use super::p21::{Entity, Param};

/// Geometry nesting we follow (trimmed curve of a surface curve of …).
const MAX_GEOM_DEPTH: usize = 8;
/// Most control points in one B-spline (per direction product for surfaces).
const MAX_CTRL: usize = 1_000_000;
const MAX_COORD: f64 = 1e9;

pub(crate) type R<T> = std::result::Result<T, String>;

/// An orthonormal frame (AXIS2_PLACEMENT_3D).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub o: mt::Point3,
    pub x: mt::Vector3,
    pub y: mt::Vector3,
    pub z: mt::Vector3,
}

impl Frame {
    pub fn matrix(&self) -> mt::Matrix4 {
        mt::Matrix4::from_cols(self.x.extend(0.0), self.y.extend(0.0), self.z.extend(0.0), self.o.to_homogeneous())
    }
    fn at(&self, cx: f64, cy: f64, cz: f64) -> mt::Point3 {
        self.o + self.x * cx + self.y * cy + self.z * cz
    }
}

/// A curve before trimming.
#[derive(Clone, Debug)]
pub(crate) enum CurveGeo {
    Line {
        p: mt::Point3,
        d: mt::Vector3,
    },
    /// Ellipse (`a == b` for circles) in the frame's XY plane.
    Conic {
        f: Frame,
        a: f64,
        b: f64,
    },
    /// Hyperbola branch `o + a·cosh t·x + b·sinh t·y` in the frame's XY plane.
    Hyperbola {
        f: Frame,
        a: f64,
        b: f64,
    },
    /// Parabola `o + focal·(t²·x + 2t·y)` in the frame's XY plane.
    Parabola {
        f: Frame,
        focal: f64,
    },
    BSpline(mt::BSplineCurve<mt::Point3>),
    Nurbs(mt::NurbsCurve<mt::Vector4>),
}

pub(crate) fn entity<'a>(cx: &Ctx<'a>, id: u64) -> R<&'a Entity> {
    cx.ex.get(id).ok_or_else(|| format!("missing entity #{id}"))
}

fn ent_of<'a>(cx: &Ctx<'a>, p: Option<&Param>, what: &str) -> R<(u64, &'a Entity)> {
    let id = p.and_then(Param::as_ref_id).ok_or_else(|| format!("{what}: expected a reference"))?;
    Ok((id, entity(cx, id)?))
}

fn num(p: Option<&Param>, what: &str) -> R<f64> {
    let x = p.and_then(Param::as_f64).ok_or_else(|| format!("{what}: expected a number"))?;
    if x.is_finite() && x.abs() < MAX_COORD { Ok(x) } else { Err(format!("{what}: {x} out of range")) }
}

/// `x` in the file's length unit, as millimetres, bounded like a raw coordinate: a huge
/// conversion factor must not carry in-range numbers past what a model can hold.
fn scaled(cx: &Ctx, x: f64, what: &str) -> R<f64> {
    let mm = x * cx.len;
    if mm.is_finite() && mm.abs() < MAX_COORD { Ok(mm) } else { Err(format!("{what}: {x} × {} mm length unit out of range", cx.len)) }
}

fn length(cx: &Ctx, p: Option<&Param>, what: &str) -> R<f64> {
    scaled(cx, num(p, what)?, what)
}

pub(crate) fn point(cx: &Ctx, id: u64) -> R<mt::Point3> {
    let e = entity(cx, id)?;
    if e.name() != "CARTESIAN_POINT" {
        return Err(format!("#{id}: expected CARTESIAN_POINT, found {}", e.name()));
    }
    let c = e.params().get(1).and_then(Param::as_list).ok_or("CARTESIAN_POINT without coordinates")?;
    let g = |i: usize| -> R<f64> { if i < c.len() { num(c.get(i), "coordinate") } else { Ok(0.0) } };
    if c.is_empty() || c.len() > 3 {
        return Err(format!("#{id}: point with {} coordinates", c.len()));
    }
    Ok(mt::Point3::new(scaled(cx, g(0)?, "coordinate")?, scaled(cx, g(1)?, "coordinate")?, scaled(cx, g(2)?, "coordinate")?))
}

pub(super) fn direction(cx: &Ctx, id: u64) -> R<mt::Vector3> {
    let e = entity(cx, id)?;
    if e.name() != "DIRECTION" {
        return Err(format!("#{id}: expected DIRECTION, found {}", e.name()));
    }
    let c = e.params().get(1).and_then(Param::as_list).ok_or("DIRECTION without ratios")?;
    if !(2..=3).contains(&c.len()) {
        return Err(format!("#{id}: direction with {} ratios", c.len()));
    }
    let g = |i: usize| -> R<f64> {
        if i == c.len() {
            return Ok(0.0);
        }
        c.get(i).and_then(Param::as_f64).filter(|x| x.is_finite()).ok_or_else(|| format!("#{id}: non-finite or invalid direction ratio"))
    };
    let (x, y, z) = (g(0)?, g(1)?, g(2)?);
    // DIRECTION stores dimensionless ratios, not coordinates or a length.
    // Scale the largest ratio to one *before* computing the squared norm.
    let scale = x.abs().max(y.abs()).max(z.abs());
    if scale == 0.0 {
        return Err(format!("#{id}: zero direction"));
    }
    let v = mt::Vector3::new(x / scale, y / scale, z / scale);
    Ok(v / v.magnitude())
}

/// ISO 10303-42 base_axis for a 3D Cartesian transformation operator.
/// The direction ratios are hints for an orthonormal basis, not affine columns.
pub(super) fn transformation_basis(
    axis1: Option<mt::Vector3>,
    axis2: Option<mt::Vector3>,
    axis3: Option<mt::Vector3>,
) -> R<(mt::Vector3, mt::Vector3, mt::Vector3)> {
    let z = axis3.unwrap_or_else(mt::Vector3::unit_z);
    let hint_x = axis1.unwrap_or_else(|| {
        let ex = mt::Vector3::unit_x();
        if z.cross(ex).magnitude2() == 0.0 { mt::Vector3::unit_y() } else { ex }
    });
    // Two cross products project onto Z's normal plane without subtracting
    // nearly equal parallel components.
    let normal = z.cross(hint_x);
    let normal_len = normal.magnitude();
    if !normal_len.is_finite() || normal_len <= 1e-12 {
        return Err("transformation axis 1 is parallel to axis 3".into());
    }
    let y = normal / normal_len;
    let x = y.cross(z);
    // The orthogonal complement of X and Z is one-dimensional. Projecting
    // axis 2 therefore selects a sign, including an explicitly mirrored basis.
    let side = axis2.unwrap_or_else(mt::Vector3::unit_y).dot(y);
    // For two orthogonal, exactly cardinal authored axes, y is also cardinal.
    // Its projection reads a single authored ratio with no cancellation. Keep
    // the existing ambiguity guard for default or non-cardinal axes.
    let cardinal = |v: mt::Vector3| [mt::Vector3::unit_x(), mt::Vector3::unit_y(), mt::Vector3::unit_z()].into_iter().any(|a| v == a || v == -a);
    let exact_projection = || axis2.is_some() && axis1.is_some_and(cardinal) && axis3.is_some_and(cardinal);
    if !side.is_finite() || side == 0.0 || (side.abs() <= 1e-12 && !exact_projection()) {
        return Err("transformation axis 2 is in the plane of axes 1 and 3".into());
    }
    Ok((x, if side < 0.0 { -y } else { y }, z))
}

fn any_perpendicular(z: mt::Vector3) -> mt::Vector3 {
    let a = if z.x.abs() < 0.9 { mt::Vector3::unit_x() } else { mt::Vector3::unit_y() };
    let x = a - z * a.dot(z);
    x / x.magnitude()
}

/// ISO 10303-42 first_proj_axis for an omitted placement reference.
fn default_placement_x(z: mt::Vector3) -> mt::Vector3 {
    // Only an exact ±X axis defaults to world +Y; otherwise project world +X.
    let reference = if z.y == 0.0 && z.z == 0.0 { mt::Vector3::unit_y() } else { mt::Vector3::unit_x() };
    // The cross products avoid cancellation close to ±X. A scaled norm
    // (hypot) avoids squaring very small, but nonzero, transverse components.
    let n = z.cross(reference);
    let norm = n.x.hypot(n.y).hypot(n.z);
    mt::Vector3::new(n.x / norm, n.y / norm, n.z / norm).cross(z)
}

/// AXIS2_PLACEMENT_3D (or 2D, as a frame in the XY plane).
pub(crate) fn frame(cx: &Ctx, id: u64) -> R<Frame> {
    let e = entity(cx, id)?;
    let p = e.params();
    let o = point(cx, p.get(1).and_then(Param::as_ref_id).ok_or("placement without location")?)?;
    let (z, rf) = match e.name() {
        "AXIS2_PLACEMENT_3D" => {
            let z = match p.get(2).and_then(Param::as_ref_id) {
                Some(d) => direction(cx, d)?,
                None => mt::Vector3::unit_z(),
            };
            (z, p.get(3).and_then(Param::as_ref_id))
        }
        "AXIS2_PLACEMENT_2D" => (mt::Vector3::unit_z(), p.get(2).and_then(Param::as_ref_id)),
        n => return Err(format!("#{id}: expected AXIS2_PLACEMENT_3D, found {n}")),
    };
    let x = match rf {
        Some(d) => {
            let r = direction(cx, d)?;
            // A nonzero projected reference is meaningful even very close to
            // the Z axis. Resolve the perpendicular via cross products instead
            // of subtracting nearly equal vectors and guessing a fallback.
            let n = z.cross(r);
            let norm = n.x.hypot(n.y).hypot(n.z);
            if norm == 0.0 {
                return Err(format!("#{id}: parallel placement axis and reference direction"));
            }
            mt::Vector3::new(n.x / norm, n.y / norm, n.z / norm).cross(z)
        }
        None => default_placement_x(z),
    };
    Ok(Frame { o, x, y: z.cross(x), z })
}

/// AXIS1_PLACEMENT: origin and unit axis.
pub(crate) fn axis1(cx: &Ctx, id: u64) -> R<(mt::Point3, mt::Vector3)> {
    let e = entity(cx, id)?;
    let p = e.params();
    let o = point(cx, p.get(1).and_then(Param::as_ref_id).ok_or("axis without location")?)?;
    let d = match p.get(2).and_then(Param::as_ref_id) {
        Some(d) => direction(cx, d)?,
        None => mt::Vector3::unit_z(),
    };
    Ok((o, d))
}

/// `expected` is the knot count the control points and degree imply. Multiplicities are
/// expanded into one value each, so the sum has to be checked before the expansion: 20 million
/// knots of multiplicity 64 would build a 10 GB vector that the length check then rejects, and
/// an allocation failure aborts the process where an error does not.
fn knot_vec(mults: Option<&Param>, knots: Option<&Param>, expected: usize) -> R<mt::KnotVec> {
    let m: Vec<usize> = mults
        .and_then(Param::as_list)
        .ok_or("B-spline without knot multiplicities")?
        .iter()
        .map(|x| x.as_i64().filter(|v| (1..=64).contains(v)).map(|v| v as usize).ok_or_else(|| "bad knot multiplicity".to_string()))
        .collect::<R<_>>()?;
    let k: Vec<f64> = knots.and_then(Param::as_list).ok_or("B-spline without knots")?.iter().map(|x| num(Some(x), "knot")).collect::<R<_>>()?;
    if m.len() != k.len() || k.is_empty() || k.windows(2).any(|w| w.first() > w.get(1)) {
        return Err("inconsistent knot vector".into());
    }
    if m.len() > expected || m.iter().try_fold(0usize, |a, v| a.checked_add(*v)) != Some(expected) {
        return Err("knot multiplicities do not match the control points".into());
    }
    mt::KnotVec::from_single_multi(spanning_one(k), m).map_err(|e| format!("knot vector: {e}"))
}

/// Shortest parameter range a spline is read with.
const MIN_KNOT_RANGE: f64 = 1.0;

/// `knots` stretched, when they span less than [`MIN_KNOT_RANGE`], to span exactly that from the
/// same first knot. A STEP writer may parameterize a spline over any range (some write a few
/// millionths, as if in metres of a part drawn in millimetres), and the kernel tells parameters
/// apart only to a fixed tolerance (1e-6): over such a range it took distinct knots for one, and
/// trimming an edge to its vertices dropped a control point. Stretching the knots changes the
/// parameters, never the curve (every point is where it was), and nothing read from the file
/// refers to them: edges are trimmed by their vertices.
fn spanning_one(knots: Vec<f64>) -> Vec<f64> {
    let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else {
        return knots;
    };
    let range = last - first;
    if !(range > 0.0 && range < MIN_KNOT_RANGE) {
        return knots;
    }
    let scale = MIN_KNOT_RANGE / range;
    let mut out: Vec<f64> = knots.iter().map(|k| first + (k - first) * scale).collect();
    // The last knot exactly at the end of the range (the product can miss it by a rounding).
    if let Some(k) = out.last_mut() {
        *k = first + MIN_KNOT_RANGE;
    }
    out
}

fn generated_knots(kind: &str, n_ctrl: usize, degree: usize) -> R<mt::KnotVec> {
    if n_ctrl <= degree {
        return Err("too few control points".into());
    }
    let n = n_ctrl + degree + 1;
    let v: Vec<f64> = match kind {
        "BEZIER" => {
            if n_ctrl != degree + 1 {
                // Piecewise Bézier: segments of `degree` with full interior multiplicity.
                let segs = (n_ctrl - 1) / degree.max(1);
                if segs * degree + 1 != n_ctrl {
                    return Err("Bezier control point count".into());
                }
                let mut v = vec![0.0; degree + 1];
                for s in 1..segs {
                    v.extend(std::iter::repeat_n(s as f64, degree));
                }
                v.extend(std::iter::repeat_n(segs as f64, degree + 1));
                v
            } else {
                let mut v = vec![0.0; degree + 1];
                v.extend(std::iter::repeat_n(1.0, degree + 1));
                v
            }
        }
        "UNIFORM" => (0..n).map(|i| i as f64 - degree as f64).collect(),
        _ => {
            // Quasi-uniform: clamped ends, uniform interior.
            let inner = n_ctrl - degree;
            let mut v = vec![0.0; degree + 1];
            v.extend((1..inner).map(|i| i as f64));
            v.extend(std::iter::repeat_n(inner as f64, degree + 1));
            v
        }
    };
    Ok(mt::KnotVec::from(v))
}

/// The ends of the part of a knot vector where a B-spline of `degree` is defined, when its end
/// knots repeat fewer than `degree + 1` times (an unclamped or periodic knot vector, as
/// OpenCascade writes closed B-splines and `UNIFORM_*` curves and surfaces have): only between
/// knot `degree` and knot `len - degree - 1` do the basis functions sum to one. `None` for a
/// clamped vector, whose whole range is the domain, and for one whose domain is a point.
fn unclamped_ends(kv: &mt::KnotVec, degree: usize) -> Option<(Option<f64>, Option<f64>)> {
    let n = kv.len();
    if n < 2 * (degree + 1) || !(kv[n - 1 - degree] - kv[degree] > mt::TOLERANCE) {
        return None;
    }
    let lo = (kv.multiplicity(0) <= degree).then(|| kv[degree]);
    let hi = (kv.multiplicity(n - 1) <= degree).then(|| kv[n - 1 - degree]);
    (lo.is_some() || hi.is_some()).then_some((lo, hi))
}

/// `c` restricted to its domain, with clamped ends (exact: knots are inserted at the domain's
/// ends and the control points beyond them dropped). The kernel takes a B-spline's whole knot
/// range as its parameter range, and an unclamped curve evaluated outside its domain leaves
/// its control polygon (a rational one divides by zero at the outermost knots).
fn clamped_curve<P: mt::control_point::ControlPoint<f64> + mt::Tolerance>(mut c: mt::BSplineCurve<P>) -> mt::BSplineCurve<P> {
    let Some((lo, hi)) = unclamped_ends(c.knot_vec(), c.degree()) else {
        return c;
    };
    if let Some(lo) = lo {
        c = c.cut(lo);
    }
    if let Some(hi) = hi {
        let _ = c.cut(hi);
    }
    c
}

/// [`clamped_curve`] for a surface, in each direction whose knot vector is unclamped.
fn clamped_surface<P: mt::control_point::ControlPoint<f64> + mt::Tolerance>(mut s: mt::BSplineSurface<P>) -> mt::BSplineSurface<P> {
    if let Some((lo, hi)) = unclamped_ends(s.uknot_vec(), s.udegree()) {
        if let Some(lo) = lo {
            s = s.ucut(lo);
        }
        if let Some(hi) = hi {
            let _ = s.ucut(hi);
        }
    }
    if let Some((lo, hi)) = unclamped_ends(s.vknot_vec(), s.vdegree()) {
        if let Some(lo) = lo {
            s = s.vcut(lo);
        }
        if let Some(hi) = hi {
            let _ = s.vcut(hi);
        }
    }
    s
}

fn weights_list(p: Option<&Param>) -> R<Vec<f64>> {
    p.and_then(Param::as_list)
        .ok_or("rational B-spline without weights")?
        .iter()
        .map(|w| num(Some(w), "weight").and_then(|w| if w > 0.0 { Ok(w) } else { Err("non-positive weight".into()) }))
        .collect()
}

fn bspline_curve(cx: &Ctx, e: &Entity) -> R<CurveGeo> {
    // Common part (B_SPLINE_CURVE): degree, control points, form, closed, self-intersect.
    let (base, knots, kind): (Vec<Param>, Option<(Option<&Param>, Option<&Param>)>, &str) = if e.is_complex() {
        let b = e.record("B_SPLINE_CURVE").ok_or("complex curve without B_SPLINE_CURVE")?;
        let mut base = vec![Param::Str(String::new())];
        base.extend(b.iter().cloned());
        let k = e.record("B_SPLINE_CURVE_WITH_KNOTS").map(|k| (k.first(), k.get(1)));
        let kind = if e.has("BEZIER_CURVE") {
            "BEZIER"
        } else if e.has("UNIFORM_CURVE") {
            "UNIFORM"
        } else {
            "QUASI"
        };
        (base, k, kind)
    } else {
        let p = e.params();
        let k = (e.name() == "B_SPLINE_CURVE_WITH_KNOTS").then(|| (p.get(6), p.get(7)));
        let kind = match e.name() {
            "BEZIER_CURVE" => "BEZIER",
            "UNIFORM_CURVE" => "UNIFORM",
            _ => "QUASI",
        };
        (p.to_vec(), k, kind)
    };
    let degree = base.get(1).and_then(Param::as_i64).filter(|d| (1..=32).contains(d)).ok_or("bad B-spline degree")? as usize;
    let ctrl_ids = base.get(2).and_then(Param::as_list).ok_or("B-spline without control points")?;
    if ctrl_ids.len() > MAX_CTRL {
        return Err("B-spline with too many control points".into());
    }
    let ctrl: Vec<mt::Point3> = ctrl_ids.iter().map(|c| point(cx, c.as_ref_id().ok_or("bad control point")?)).collect::<R<_>>()?;
    let kv = match knots {
        Some((m, k)) => knot_vec(m, k, ctrl.len() + degree + 1)?,
        None => generated_knots(kind, ctrl.len(), degree)?,
    };
    if kv.len() != ctrl.len() + degree + 1 {
        return Err(format!("B-spline knot count {} does not match {} control points of degree {degree}", kv.len(), ctrl.len()));
    }
    let bsp = mt::BSplineCurve::try_new(kv, ctrl).map_err(|e| format!("B-spline: {e}"))?;
    match e.record("RATIONAL_B_SPLINE_CURVE") {
        Some(r) => {
            let w = weights_list(r.first())?;
            let n = mt::NurbsCurve::<mt::Vector4>::try_from_bspline_and_weights(bsp, w).map_err(|e| format!("rational B-spline: {e}"))?;
            Ok(CurveGeo::Nurbs(mt::NurbsCurve::new(clamped_curve(n.into_non_rationalized()))))
        }
        None => Ok(CurveGeo::BSpline(clamped_curve(bsp))),
    }
}

/// A STEP curve entity (unbounded or bounded).
pub(crate) fn curve(cx: &Ctx, id: u64, depth: usize) -> R<CurveGeo> {
    if depth > MAX_GEOM_DEPTH {
        return Err("curve definitions nested too deeply".into());
    }
    let e = entity(cx, id)?;
    let p = e.params();
    if e.is_complex() {
        return bspline_curve(cx, e);
    }
    match e.name() {
        "LINE" => {
            let pt = point(cx, p.get(1).and_then(Param::as_ref_id).ok_or("LINE without point")?)?;
            let (_, v) = ent_of(cx, p.get(2), "LINE vector")?;
            let d = direction(cx, v.params().get(1).and_then(Param::as_ref_id).ok_or("VECTOR without direction")?)?;
            Ok(CurveGeo::Line { p: pt, d })
        }
        "CIRCLE" => {
            let f = frame(cx, p.get(1).and_then(Param::as_ref_id).ok_or("CIRCLE without placement")?)?;
            let r = length(cx, p.get(2), "radius")?;
            if r <= 0.0 {
                return Err("circle radius must be positive".into());
            }
            Ok(CurveGeo::Conic { f, a: r, b: r })
        }
        "ELLIPSE" => {
            let f = frame(cx, p.get(1).and_then(Param::as_ref_id).ok_or("ELLIPSE without placement")?)?;
            let (a, b) = (length(cx, p.get(2), "semi axis")?, length(cx, p.get(3), "semi axis")?);
            if a <= 0.0 || b <= 0.0 {
                return Err("ellipse axes must be positive".into());
            }
            Ok(CurveGeo::Conic { f, a, b })
        }
        "HYPERBOLA" => {
            let f = frame(cx, p.get(1).and_then(Param::as_ref_id).ok_or("HYPERBOLA without placement")?)?;
            let (a, b) = (length(cx, p.get(2), "semi axis")?, length(cx, p.get(3), "semi imaginary axis")?);
            if a <= 0.0 || b <= 0.0 {
                return Err("hyperbola axes must be positive".into());
            }
            Ok(CurveGeo::Hyperbola { f, a, b })
        }
        "PARABOLA" => {
            let f = frame(cx, p.get(1).and_then(Param::as_ref_id).ok_or("PARABOLA without placement")?)?;
            let focal = length(cx, p.get(2), "focal distance")?;
            if focal == 0.0 {
                return Err("parabola focal distance must not be zero".into());
            }
            Ok(CurveGeo::Parabola { f, focal })
        }
        "B_SPLINE_CURVE_WITH_KNOTS" | "BEZIER_CURVE" | "UNIFORM_CURVE" | "QUASI_UNIFORM_CURVE" => bspline_curve(cx, e),
        "POLYLINE" => {
            let pts: Vec<mt::Point3> = p
                .get(1)
                .and_then(Param::as_list)
                .ok_or("POLYLINE without points")?
                .iter()
                .map(|c| point(cx, c.as_ref_id().ok_or("bad polyline point")?))
                .collect::<R<_>>()?;
            if pts.len() < 2 || pts.len() > MAX_CTRL {
                return Err("polyline point count".into());
            }
            let mut k = vec![0.0];
            k.extend((0..pts.len()).map(|i| i as f64));
            k.push((pts.len() - 1) as f64);
            Ok(CurveGeo::BSpline(mt::BSplineCurve::try_new(mt::KnotVec::from(k), pts).map_err(|e| format!("polyline: {e}"))?))
        }
        "TRIMMED_CURVE" => trimmed_curve(cx, p, depth),
        "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" | "BOUNDED_SURFACE_CURVE" => {
            curve(cx, p.get(1).and_then(Param::as_ref_id).ok_or("surface curve without 3D curve")?, depth + 1)
        }
        n => Err(format!("unsupported curve {n}")),
    }
}

/// Resolve one STEP conic trimming selector. Cartesian selectors are in model
/// length units; parameter selectors use the representation's plane angle unit.
fn conic_trim_angle(cx: &Ctx, trim: Option<&Param>, master: &str, f: &Frame, a: f64, b: f64) -> R<f64> {
    let entries = trim.and_then(Param::as_list).filter(|p| (1..=2).contains(&p.len())).ok_or("invalid conic trimming selector")?;
    let mut angle = None;
    let mut cartesian = None;
    for entry in entries {
        match entry {
            Param::Ref(id) if cartesian.is_none() => {
                let p = point(cx, *id)?;
                let t = conic_angle(f, a, b, p);
                if p.distance(f.at(a * t.cos(), b * t.sin(), 0.0)) > cx.snap {
                    return Err("conic trim point is off its basis curve".into());
                }
                cartesian = Some(t);
            }
            Param::Typed(name, _) if name == "PARAMETER_VALUE" && angle.is_none() => {
                angle = entry.as_f64().map(|t| t * cx.ang).filter(|t| t.is_finite());
                if angle.is_none() {
                    return Err("invalid conic trim parameter".into());
                }
            }
            _ => return Err("invalid or repeated conic trimming selector".into()),
        }
    }
    if master == "CARTESIAN" { cartesian.or(angle) } else { angle.or(cartesian) }.ok_or_else(|| "conic trimming information missing".into())
}

fn trimmed_curve(cx: &Ctx, p: &[Param], depth: usize) -> R<CurveGeo> {
    let basis = curve(cx, p.get(1).and_then(Param::as_ref_id).ok_or("TRIMMED_CURVE without basis")?, depth + 1)?;
    // This slice covers circle/ellipse only. In particular, do not map spline
    // parameter values to conic angles or alter existing non-conic behavior.
    let CurveGeo::Conic { f, a, b } = basis else {
        return Ok(basis);
    };
    let sense = p.get(4).and_then(Param::as_bool).ok_or("conic trim without a sense")?;
    let master = p
        .get(5)
        .and_then(Param::as_enum)
        .filter(|m| matches!(*m, "CARTESIAN" | "PARAMETER" | "UNSPECIFIED"))
        .ok_or("conic trim without a valid master representation")?;
    let start = conic_trim_angle(cx, p.get(2), master, &f, a, b)?;
    let end = conic_trim_angle(cx, p.get(3), master, &f, a, b)?;
    let raw = (end - start) * if sense { 1.0 } else { -1.0 };
    if !raw.is_finite() {
        return Err("invalid conic trim interval".into());
    }
    let sweep = if (raw.abs() - TAU).abs() <= 1e-12 { TAU } else { raw.rem_euclid(TAU) };
    if sweep == 0.0 {
        return Err("conic trim interval has no extent".into());
    }
    let start = start.rem_euclid(TAU);
    let mut exact = conic_arc(&f, a, b, if sense { start } else { start - sweep }, sweep);
    if !sense {
        exact.invert();
    }
    Ok(CurveGeo::Nurbs(exact))
}

/// Rational quadratic NURBS arc of an ellipse from angle `t0` over `sweep > 0`.
pub(crate) fn conic_arc(f: &Frame, a: f64, b: f64, t0: f64, sweep: f64) -> mt::NurbsCurve<mt::Vector4> {
    let n = ((sweep / FRAC_PI_2).ceil() as usize).clamp(1, 8);
    let dt = sweep / n as f64;
    let w = (dt * 0.5).cos();
    let at = |c: f64, s: f64| f.at(a * c, b * s, 0.0);
    let mut ctrl = Vec::with_capacity(2 * n + 1);
    let p0 = at(t0.cos(), t0.sin());
    ctrl.push(p0.to_homogeneous());
    let mut knots = vec![0.0, 0.0, 0.0];
    for i in 0..n {
        let ta = t0 + dt * i as f64;
        let tm = ta + dt * 0.5;
        let tb = ta + dt;
        let m = at(tm.cos() / w, tm.sin() / w);
        ctrl.push(mt::Vector4::new(m.x * w, m.y * w, m.z * w, w));
        ctrl.push(at(tb.cos(), tb.sin()).to_homogeneous());
        let k = (i + 1) as f64 / n as f64;
        knots.push(k);
        knots.push(k);
    }
    // Last knot pair becomes the clamped end (multiplicity 3).
    knots.push(1.0);
    mt::NurbsCurve::new(mt::BSplineCurve::new(mt::KnotVec::from(knots), ctrl))
}

/// Largest hyperbola parameter step one rational quadratic piece spans (keeps its weight
/// `cosh(step / 2)` near 1).
const HYPERBOLA_STEP: f64 = 1.0;

/// Exact rational quadratic NURBS of the hyperbola branch from parameter `t0` to `t1` (either
/// order): pieces whose middle control point is the meeting point of the end tangents, weighted
/// `cosh` of the half step (the hyperbolic counterpart of [`conic_arc`]).
pub(crate) fn hyperbola_arc(f: &Frame, a: f64, b: f64, t0: f64, t1: f64) -> mt::NurbsCurve<mt::Vector4> {
    let n = (((t1 - t0).abs() / HYPERBOLA_STEP).ceil() as usize).clamp(1, 64);
    let dt = (t1 - t0) / n as f64;
    let w = (dt * 0.5).cosh();
    let at = |c: f64, s: f64| f.at(a * c, b * s, 0.0);
    let mut ctrl = Vec::with_capacity(2 * n + 1);
    ctrl.push(at(t0.cosh(), t0.sinh()).to_homogeneous());
    let mut knots = vec![0.0, 0.0, 0.0];
    for i in 0..n {
        let ta = t0 + dt * i as f64;
        let tm = ta + dt * 0.5;
        let tb = ta + dt;
        let m = at(tm.cosh() / w, tm.sinh() / w);
        ctrl.push(mt::Vector4::new(m.x * w, m.y * w, m.z * w, w));
        ctrl.push(at(tb.cosh(), tb.sinh()).to_homogeneous());
        let k = (i + 1) as f64 / n as f64;
        knots.push(k);
        knots.push(k);
    }
    knots.push(1.0);
    mt::NurbsCurve::new(mt::BSplineCurve::new(mt::KnotVec::from(knots), ctrl))
}

/// The parabola from parameter `t0` to `t1` (either order): one quadratic Bézier, exact.
pub(crate) fn parabola_arc(f: &Frame, focal: f64, t0: f64, t1: f64) -> mt::BSplineCurve<mt::Point3> {
    let at = |t: f64| f.at(focal * t * t, 2.0 * focal * t, 0.0);
    // The end tangents meet above the parameter midpoint: o + focal·(t0·t1, t0 + t1).
    let mid = f.at(focal * t0 * t1, focal * (t0 + t1), 0.0);
    mt::BSplineCurve::new(mt::KnotVec::bezier_knot(2), vec![at(t0), mid, at(t1)])
}

/// Parameter of the open conic at `p`, a point on (or within `tol` of) the curve.
fn open_conic_param(g: &CurveGeo, p: mt::Point3, tol: f64) -> R<f64> {
    let (t, q) = match g {
        CurveGeo::Hyperbola { f, a, b } => {
            let t = ((p - f.o).dot(f.y) / b).asinh();
            (t, f.at(a * t.cosh(), b * t.sinh(), 0.0))
        }
        CurveGeo::Parabola { f, focal } => {
            let t = (p - f.o).dot(f.y) / (2.0 * focal);
            (t, f.at(focal * t * t, 2.0 * focal * t, 0.0))
        }
        _ => return Err("not an open conic".into()),
    };
    let d = q.distance(p);
    if !t.is_finite() || !(d <= tol) {
        return Err(format!(
            "edge vertex is {d:.3e} mm off its {} curve",
            if matches!(g, CurveGeo::Parabola { .. }) { "parabola" } else { "hyperbola" }
        ));
    }
    Ok(t)
}

/// A Cartesian master can carry a point and a redundant finite parameter in
/// either order. Do not let the alternate parameter override the authored point.
fn explicit_cartesian_trim_ref(entry: Option<&Param>) -> Option<u64> {
    let parameter = |value: &Param| match value {
        Param::Typed(name, values) if name == "PARAMETER_VALUE" => match values.as_slice() {
            [Param::Int(_)] => true,
            [Param::Real(value)] => value.is_finite(),
            _ => false,
        },
        _ => false,
    };
    match entry?.as_list()? {
        [Param::Ref(id)] => Some(*id),
        [Param::Ref(id), other] | [other, Param::Ref(id)] if parameter(other) => Some(*id),
        _ => None,
    }
}

/// Resolve exactly one unambiguous 3D-master surface wrapper. Other wrapper
/// kinds, PCURVE masters and nested wrappers retain the previous route.
fn open_conic_explicit_trim_entity<'a>(cx: &Ctx<'a>, id: u64) -> R<&'a Entity> {
    let source = entity(cx, id)?;
    if source.name() == "SURFACE_CURVE"
        && source.params().get(3).and_then(Param::as_enum) == Some("CURVE_3D")
        && let Some(inner) = source.params().get(1).and_then(Param::as_ref_id)
    {
        return entity(cx, inner);
    }
    Ok(source)
}

/// A singleton STEP parameter selector is strictly a finite real or integer,
/// not a nested measure and not an alternate Cartesian/parameter pair.
fn explicit_single_parameter(entry: Option<&Param>) -> Option<f64> {
    let [Param::Typed(name, values)] = entry?.as_list()? else {
        return None;
    };
    if name != "PARAMETER_VALUE" {
        return None;
    }
    let parameter = match values.as_slice() {
        [Param::Int(n)] => *n as f64,
        [Param::Real(n)] => *n,
        _ => return None,
    };
    parameter.is_finite().then_some(parameter)
}

/// Respect the explicitly authored interval before building a legacy open-
/// parabola edge from its vertices. Other trim forms keep their old route;
/// this does not convert swept profiles or reinterpret an edge's direction.
pub(super) fn validate_explicit_parabola_edge_trim(cx: &Ctx, id: u64, basis: &CurveGeo, front: mt::Point3, back: mt::Point3) -> R<()> {
    let CurveGeo::Parabola { f, focal } = basis else {
        return Ok(());
    };
    let curve = open_conic_explicit_trim_entity(cx, id)?;
    let p = curve.params();
    if curve.name() != "TRIMMED_CURVE" {
        return Ok(());
    }
    let Some(inner) = p.get(1).and_then(Param::as_ref_id) else {
        return Ok(());
    };
    let master = p.get(5).and_then(Param::as_enum);
    let (start, end, sense) = match master {
        Some("CARTESIAN") => {
            let (Some(first), Some(second)) = (explicit_cartesian_trim_ref(p.get(2)), explicit_cartesian_trim_ref(p.get(3))) else {
                return Ok(());
            };
            if entity(cx, inner)?.name() != "PARABOLA" {
                return Ok(());
            }
            let sense = p.get(4).and_then(Param::as_bool).ok_or("parabola trim without a sense")?;
            let selector =
                |id| open_conic_param(basis, point(cx, id)?, cx.snap).map_err(|err| format!("parabola trim selector is off its basis: {err}"));
            (selector(first)?, selector(second)?, sense)
        }
        // A directly authored PARABOLA parameter is dimensionless in STEP:
        // P(u)=C+F(u²x+2uy). Do not convert it with the angle-unit scale.
        Some("PARAMETER") if entity(cx, id)?.name() == "TRIMMED_CURVE" => {
            let (Some(first), Some(second)) = (explicit_single_parameter(p.get(2)), explicit_single_parameter(p.get(3))) else {
                return Ok(());
            };
            if entity(cx, inner)?.name() != "PARABOLA" {
                return Ok(());
            }
            let sense = p.get(4).and_then(Param::as_bool).ok_or("parabola trim without a sense")?;
            (first, second, sense)
        }
        _ => return Ok(()),
    };
    if (sense && start >= end) || (!sense && start <= end) {
        return Err("parabola trim sense disagrees with its endpoints".into());
    }
    let (lo, hi) = (start.min(end), start.max(end));
    for vertex in [front, back] {
        let t = open_conic_param(basis, vertex, cx.snap)?;
        let bound = t.clamp(lo, hi);
        // Do not compare distances in dimensionless parameter units. Accept exporter
        // rounding only when the topological vertex stays within the existing
        // model-space snap of the endpoint, and preserve the original edge builder.
        if bound != t && !(vertex.distance(f.at(focal * bound * bound, 2.0 * focal * bound, 0.0)) <= cx.snap) {
            return Err("parabola edge vertex lies outside its declared trim interval".into());
        }
    }
    Ok(())
}

/// The open conic between parameters `t0` and `t1` as a kernel curve.
fn open_conic_curve(g: &CurveGeo, t0: f64, t1: f64) -> R<mt::Curve> {
    match g {
        CurveGeo::Hyperbola { f, a, b } => Ok(mt::Curve::NurbsCurve(hyperbola_arc(f, *a, *b, t0, t1))),
        CurveGeo::Parabola { f, focal } => Ok(mt::Curve::BSplineCurve(parabola_arc(f, *focal, t0, t1))),
        _ => Err("not an open conic".into()),
    }
}

/// Validate an explicit Cartesian or directly authored parameter trim of an open hyperbola edge.
/// Existing geometry stays vertex-built, and ORIENTED_EDGE use remains separate.
pub(super) fn validate_explicit_hyperbola_edge_trim(
    cx: &Ctx,
    id: u64,
    basis: &CurveGeo,
    front: mt::Point3,
    back: mt::Point3,
    edge_same_sense: bool,
) -> R<()> {
    let CurveGeo::Hyperbola { f, a, b } = basis else {
        return Ok(());
    };
    let curve = open_conic_explicit_trim_entity(cx, id)?;
    let p = curve.params();
    if curve.name() != "TRIMMED_CURVE" {
        return Ok(());
    }
    let Some(inner) = p.get(1).and_then(Param::as_ref_id) else {
        return Ok(());
    };
    let (start, end, trim_sense) = match p.get(5).and_then(Param::as_enum) {
        Some("CARTESIAN") => {
            let (Some(first), Some(second)) = (explicit_cartesian_trim_ref(p.get(2)), explicit_cartesian_trim_ref(p.get(3))) else {
                return Ok(());
            };
            if entity(cx, inner)?.name() != "HYPERBOLA" {
                return Ok(());
            }
            let sense = p.get(4).and_then(Param::as_bool).ok_or("hyperbola trim without a sense")?;
            let selector =
                |id| open_conic_param(basis, point(cx, id)?, cx.snap).map_err(|err| format!("hyperbola trim selector is off its basis: {err}"));
            (selector(first)?, selector(second)?, sense)
        }
        // The direct hyperbola uses x=a cosh(t), y=b sinh(t); t is
        // dimensionless. Preserve the existing fallback for wrappers.
        Some("PARAMETER") if entity(cx, id)?.name() == "TRIMMED_CURVE" => {
            let (Some(first), Some(second)) = (explicit_single_parameter(p.get(2)), explicit_single_parameter(p.get(3))) else {
                return Ok(());
            };
            if entity(cx, inner)?.name() != "HYPERBOLA" {
                return Ok(());
            }
            let sense = p.get(4).and_then(Param::as_bool).ok_or("hyperbola trim without a sense")?;
            (first, second, sense)
        }
        _ => return Ok(()),
    };
    if start == end || (start < end) != trim_sense {
        return Err("hyperbola trim sense disagrees with its endpoints".into());
    }
    let (lo, hi) = (start.min(end), start.max(end));
    let vertex_parameter = |vertex: mt::Point3| -> R<f64> {
        let t = open_conic_param(basis, vertex, cx.snap)?;
        let bound = t.clamp(lo, hi);
        // Allow exporter rounding in physical space without changing the existing
        // vertex or using a dimensionless parameter epsilon.
        if bound != t && !(vertex.distance(f.at(a * bound.cosh(), b * bound.sinh(), 0.0)) <= cx.snap) {
            return Err("hyperbola edge vertex lies outside its declared trim interval".into());
        }
        Ok(t)
    };
    let (front_t, back_t) = (vertex_parameter(front)?, vertex_parameter(back)?);
    if front_t == back_t || edge_same_sense != ((front_t < back_t) == trim_sense) {
        return Err("hyperbola edge sense disagrees with its trimmed geometry".into());
    }
    Ok(())
}

fn conic_angle(f: &Frame, a: f64, b: f64, p: mt::Point3) -> f64 {
    let d = p - f.o;
    (d.dot(f.y) / b).atan2(d.dot(f.x) / a)
}

/// Parameter of the curve point nearest to `p`, and its distance.
fn nearest_param<C>(c: &C, p: mt::Point3) -> Option<(f64, f64)>
where
    C: ParametricCurve<Point = mt::Point3> + BoundedCurve + SearchNearestParameter<mt::D1, Point = mt::Point3>,
{
    let (t0, t1) = c.range_tuple();
    let n = 256;
    let mut best = (t0, f64::INFINITY);
    for i in 0..=n {
        let t = t0 + (t1 - t0) * i as f64 / n as f64;
        let d = c.subs(t).distance(p);
        if d < best.1 {
            best = (t, d);
        }
    }
    if let Some(t) = c.search_nearest_parameter(p, best.0, 64) {
        let t = t.clamp(t0, t1);
        let d = c.subs(t).distance(p);
        if d < best.1 {
            best = (t, d);
        }
    }
    best.1.is_finite().then_some(best)
}

/// Sub-curve on `[a, b]` (inside the curve's range).
fn sub_curve<C: Cut + BoundedCurve + Clone>(c: &C, a: f64, b: f64) -> C {
    let (t0, t1) = c.range_tuple();
    let eps = (t1 - t0).abs() * 1e-9;
    let mut out = c.clone();
    if a > t0 + eps {
        out = out.cut(a);
    }
    if b < t1 - eps {
        let _ = out.cut(b);
    }
    out
}

/// Pieces of a spline edge from `ps` to `pe` (two pieces for a closed edge). The vertices may
/// be up to `snap` off the curve; `tol` decides whether the curve closes on itself.
fn spline_pieces<C>(c: &C, ps: mt::Point3, pe: mt::Point3, sense: bool, closed: bool, tol: f64, snap: f64) -> R<Vec<C>>
where
    C: ParametricCurve<Point = mt::Point3> + BoundedCurve + SearchNearestParameter<mt::D1, Point = mt::Point3> + Cut + Clone + Invertible,
{
    let (t0, t1) = c.range_tuple();
    let (ts, ds) = nearest_param(c, ps).ok_or("spline evaluation failed")?;
    let (te, de) = nearest_param(c, pe).ok_or("spline evaluation failed")?;
    if !(ds <= snap && de <= snap) {
        return Err(format!("edge vertices are {:.3e} mm off their curve", ds.max(de)));
    }
    let span = t1 - t0;
    let near = |a: f64, b: f64| (a - b).abs() <= span * 1e-7;
    let mut pieces = if closed {
        // Whole closed curve starting at the vertex.
        if near(ts, t0) || near(ts, t1) {
            let m = t0 + span * 0.5;
            vec![sub_curve(c, t0, m), sub_curve(c, m, t1)]
        } else {
            vec![sub_curve(c, ts, t1), sub_curve(c, t0, ts)]
        }
    } else {
        let (mut a, mut b) = if sense { (ts, te) } else { (te, ts) };
        // A closed curve traversed across its seam.
        if a >= b && c.subs(t0).distance(c.subs(t1)) <= tol {
            if near(b, t0) {
                b = t1;
            } else if near(a, t1) {
                a = t0;
            } else {
                let mut v = vec![sub_curve(c, a, t1), sub_curve(c, t0, b)];
                if !sense {
                    v.reverse();
                    v.iter_mut().for_each(|x| x.invert());
                }
                return Ok(v);
            }
        }
        if b - a <= span * 1e-9 {
            return Err("degenerate spline edge".into());
        }
        vec![sub_curve(c, a, b)]
    };
    if !sense {
        pieces.reverse();
        pieces.iter_mut().for_each(|x| x.invert());
    }
    Ok(pieces)
}

/// Moves one end of a spline piece (`back`: its end, else its start) onto its vertex `p` by
/// the control point that end sits on, so the piece meets the vertex exactly and keeps its
/// shape away from that end. A piece whose end is not a control point (an unclamped spline) is
/// left as it is.
fn pin_end(c: &mut mt::Curve, p: mt::Point3, back: bool) {
    let end = if back { c.back() } else { c.front() };
    let d = p - end;
    if !(d.magnitude2() > 0.0) {
        return;
    }
    let at_end = |q: mt::Point3| q.distance(end) <= mt::TOLERANCE;
    match c {
        mt::Curve::BSplineCurve(b) => {
            let cp = if back { b.control_points_mut().last() } else { b.control_points_mut().next() };
            if let Some(q) = cp.filter(|q| at_end(**q)) {
                *q += d;
            }
        }
        mt::Curve::NurbsCurve(n) => {
            let cp = if back { n.control_points_mut().last() } else { n.control_points_mut().next() };
            if let Some(q) = cp.filter(|q| q.w != 0.0 && at_end(mt::Point3::from_homogeneous(**q))) {
                *q = (mt::Point3::from_homogeneous(*q) + d).to_homogeneous() * q.w;
            }
        }
        _ => {}
    }
}

/// Kernel curves for an edge from `ps` to `pe`: one piece, or two for a closed edge (so no
/// kernel edge starts and ends at the same vertex). A spline or open-conic edge's ends are
/// moved onto vertices up to `snap` off its curve, so the pieces meet the vertices exactly.
pub(crate) fn edge_pieces(g: &CurveGeo, ps: mt::Point3, pe: mt::Point3, sense: bool, closed: bool, tol: f64, snap: f64) -> R<Vec<mt::Curve>> {
    let mut pieces = curve_pieces(g, ps, pe, sense, closed, tol, snap)?;
    if matches!(g, CurveGeo::BSpline(_) | CurveGeo::Nurbs(_) | CurveGeo::Hyperbola { .. } | CurveGeo::Parabola { .. }) {
        if let Some(c) = pieces.first_mut() {
            pin_end(c, ps, false);
        }
        if let Some(c) = pieces.last_mut() {
            pin_end(c, pe, true);
        }
    }
    Ok(pieces)
}

fn curve_pieces(g: &CurveGeo, ps: mt::Point3, pe: mt::Point3, sense: bool, closed: bool, tol: f64, snap: f64) -> R<Vec<mt::Curve>> {
    match g {
        CurveGeo::Line { .. } => {
            if closed {
                return Err("closed straight edge".into());
            }
            Ok(vec![mt::Curve::Line(mt::Line(ps, pe))])
        }
        CurveGeo::Conic { f, a, b } => {
            let (a, b) = (*a, *b);
            let ts = conic_angle(f, a, b, ps);
            let te = conic_angle(f, a, b, pe);
            let mut sweep = if sense { te - ts } else { ts - te };
            sweep = sweep.rem_euclid(TAU);
            if closed || sweep < 1e-12 {
                sweep = TAU;
            }
            let pieces: Vec<(f64, f64)> = if sweep > PI * 1.5 { vec![(0.0, sweep * 0.5), (sweep * 0.5, sweep)] } else { vec![(0.0, sweep)] };
            Ok(pieces
                .into_iter()
                .map(|(s0, s1)| {
                    if sense {
                        mt::Curve::NurbsCurve(conic_arc(f, a, b, ts + s0, s1 - s0))
                    } else {
                        let mut c = conic_arc(f, a, b, ts - s1, s1 - s0);
                        c.invert();
                        mt::Curve::NurbsCurve(c)
                    }
                })
                .collect())
        }
        CurveGeo::Hyperbola { .. } | CurveGeo::Parabola { .. } => {
            if closed {
                return Err("closed edge on an open conic".into());
            }
            // The curve is open, so the edge is the parameters between its vertices: rising
            // for the same sense, falling for the opposite one.
            let (ts, te) = (open_conic_param(g, ps, snap)?, open_conic_param(g, pe, snap)?);
            let scale = 1.0 + ts.abs().max(te.abs());
            if (te - ts).abs() <= 1e-9 * scale {
                return Err("degenerate conic edge".into());
            }
            Ok(vec![open_conic_curve(g, ts, te)?])
        }
        CurveGeo::BSpline(c) => Ok(spline_pieces(c, ps, pe, sense, closed, tol, snap)?.into_iter().map(mt::Curve::BSplineCurve).collect()),
        CurveGeo::Nurbs(c) => Ok(spline_pieces(c, ps, pe, sense, closed, tol, snap)?.into_iter().map(mt::Curve::NurbsCurve).collect()),
    }
}

/// A bounded kernel curve for a swept surface's profile (lines are bounded by `extent`).
fn bounded_curve(g: &CurveGeo, extent: &[mt::Point3]) -> R<mt::Curve> {
    Ok(match g {
        CurveGeo::Line { p, d } => {
            let (lo, hi) = span_along(extent, *p, *d);
            mt::Curve::Line(mt::Line(*p + *d * lo, *p + *d * hi))
        }
        CurveGeo::Conic { f, a, b } => mt::Curve::NurbsCurve(conic_arc(f, *a, *b, 0.0, TAU)),
        CurveGeo::Hyperbola { f, .. } | CurveGeo::Parabola { f, .. } => {
            // Bounded by the face's points (their parameters along the curve), with a margin.
            let along = |q: &mt::Point3| match g {
                CurveGeo::Hyperbola { b, .. } => ((q - f.o).dot(f.y) / b).asinh(),
                CurveGeo::Parabola { focal, .. } => (q - f.o).dot(f.y) / (2.0 * focal),
                _ => 0.0,
            };
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for t in extent.iter().map(along).filter(|t| t.is_finite()) {
                lo = lo.min(t);
                hi = hi.max(t);
            }
            let (lo, hi) = if lo < hi { (lo - (hi - lo) * 0.25 - 1e-3, hi + (hi - lo) * 0.25 + 1e-3) } else { (-1.0, 1.0) };
            open_conic_curve(g, lo, hi)?
        }
        CurveGeo::BSpline(c) => mt::Curve::BSplineCurve(c.clone()),
        CurveGeo::Nurbs(c) => mt::Curve::NurbsCurve(c.clone()),
    })
}

/// Range of `(q - o)·d` over the points, widened by a margin.
fn span_along(pts: &[mt::Point3], o: mt::Point3, d: mt::Vector3) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for q in pts {
        let t = (q - o).dot(d);
        lo = lo.min(t);
        hi = hi.max(t);
    }
    if !(lo.is_finite() && hi.is_finite()) {
        return (-1.0, 1.0);
    }
    let m = (hi - lo) * 0.25 + 1e-3;
    (lo - m, hi + m)
}

/// The angle shared by all the given angles (within 1e-4 rad), if there are any.
fn common_angle(angles: impl Iterator<Item = f64>) -> Option<f64> {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0usize);
    let mut all = Vec::new();
    for a in angles {
        sx += a.cos();
        sy += a.sin();
        n += 1;
        all.push(a);
    }
    if n == 0 {
        return None;
    }
    let m = sy.atan2(sx);
    let close = all.iter().all(|a| {
        let d = (a - m).rem_euclid(TAU);
        d.min(TAU - d) < 1e-4
    });
    close.then_some(m)
}

/// Middle and width of the largest gap between angles (radians, any range).
fn largest_gap(angles: &[f64]) -> Option<(f64, f64)> {
    let mut a: Vec<f64> = angles.iter().map(|x| x.rem_euclid(TAU)).filter(|x| x.is_finite()).collect();
    if a.is_empty() {
        return None;
    }
    a.sort_by(f64::total_cmp);
    let (mut best, mut mid) = (0.0, 0.0);
    let a = Ring::new(a);
    for (i, (&x, &y)) in a.edges().enumerate() {
        let gap = if i + 1 == a.len() { y + TAU - x } else { y - x };
        if gap > best {
            best = gap;
            mid = x + gap * 0.5;
        }
    }
    Some((mid, best))
}

/// The frame turned about its Z axis so that its X axis (the parameter seam of a revolved
/// surface) lies in the widest angular gap of the face boundary.
fn seam_frame(f: &Frame, extent: &[mt::Point3], seam: &[mt::Point3]) -> Frame {
    // A seam edge of the face along the rotation: the parameter seam must be there.
    if let Some(m) = common_angle(seam.iter().filter_map(|p| {
        let d = p - f.o;
        let (x, y) = (d.dot(f.x), d.dot(f.y));
        (x.hypot(y) > 1e-6 * (1.0 + d.magnitude())).then(|| y.atan2(x))
    })) {
        let x = f.x * m.cos() + f.y * m.sin();
        return Frame { o: f.o, x, y: f.z.cross(x), z: f.z };
    }
    let az: Vec<f64> = extent
        .iter()
        .filter_map(|p| {
            let d = p - f.o;
            let (x, y) = (d.dot(f.x), d.dot(f.y));
            (x.hypot(y) > 1e-9).then(|| y.atan2(x))
        })
        .collect();
    match largest_gap(&az) {
        Some((m, gap)) if gap > 1e-3 => {
            let x = f.x * m.cos() + f.y * m.sin();
            Frame { o: f.o, x, y: f.z.cross(x), z: f.z }
        }
        _ => *f,
    }
}

/// Length of the mean unit direction from the frame origin to the points (1: all in one
/// direction, 0: spread all round).
fn mean_direction(f: &Frame, pts: &[mt::Point3]) -> f64 {
    let dirs: Vec<mt::Vector3> = pts
        .iter()
        .filter_map(|p| {
            let d = p - f.o;
            let m = d.magnitude();
            (m > 1e-12).then(|| d / m)
        })
        .collect();
    if dirs.is_empty() {
        return 0.0;
    }
    (dirs.iter().fold(mt::Vector3::new(0.0, 0.0, 0.0), |a, d| a + d) / dirs.len() as f64).magnitude()
}

/// Polar axis for a sphere: far from every boundary point, and (for a face concentrated on
/// one side) with both poles outside the face, so every loop closes in parameter space.
fn sphere_axis(f: &Frame, extent: &[mt::Point3]) -> mt::Vector3 {
    let dirs: Vec<mt::Vector3> = extent
        .iter()
        .filter_map(|p| {
            let d = p - f.o;
            let m = d.magnitude();
            (m > 1e-12).then(|| d / m)
        })
        .collect();
    if dirs.is_empty() {
        return f.z;
    }
    let mean = dirs.iter().fold(mt::Vector3::new(0.0, 0.0, 0.0), |a, d| a + d) / dirs.len() as f64;
    let concentrated = mean.magnitude() > 0.3;
    let mhat = if concentrated { mean / mean.magnitude() } else { mean };
    let n = 400;
    let golden = PI * (3.0 - 5f64.sqrt());
    let mut best = (f64::NEG_INFINITY, f.z);
    // Half of a Fibonacci sphere (an axis and its opposite are the same poles).
    for i in 0..n {
        let z = 1.0 - (i as f64 + 0.5) / n as f64;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let t = golden * i as f64;
        let a = mt::Vector3::new(r * t.cos(), r * t.sin(), z);
        if concentrated && a.dot(mhat).abs() > 0.35 {
            continue;
        }
        let score = dirs.iter().map(|d| 1.0 - d.dot(a).abs()).fold(f64::INFINITY, f64::min);
        if score > best.0 {
            best = (score, a);
        }
    }
    best.1
}

/// Tube angle of a point on a torus.
fn tube_angle(f: &Frame, big: f64, p: mt::Point3) -> f64 {
    let d = p - f.o;
    let z = d.dot(f.z);
    let rho = (d - f.z * z).magnitude();
    z.atan2(rho - big)
}

/// A straight profile of a surface of revolution, bounded by the face: boundary points are
/// turned into the profile's meridian plane and projected onto the line, and the line stops at
/// the axis (beyond it the surface would fold over itself).
fn revolved_line(p: mt::Point3, d: mt::Vector3, o: mt::Point3, axis: mt::Vector3, extent: &[mt::Point3]) -> R<mt::Curve> {
    let radial = |q: mt::Point3| {
        let v = q - o;
        v - axis * v.dot(axis)
    };
    // The meridian half-plane of the profile.
    let e = {
        let r = radial(p);
        let r2 = radial(p + d);
        let r = if r.magnitude() >= r2.magnitude() { r } else { r2 };
        if r.magnitude() < 1e-12 {
            return Err("profile line on the axis".into());
        }
        r / r.magnitude()
    };
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for q in extent {
        let v = q - o;
        let h = v.dot(axis);
        let r = radial(*q).magnitude();
        let t = (o + axis * h + e * r - p).dot(d);
        lo = lo.min(t);
        hi = hi.max(t);
    }
    if !(lo.is_finite() && hi.is_finite()) {
        return Err("surface of revolution without extent".into());
    }
    let m = (hi - lo) * 0.02 + 1e-6;
    let (mut lo, mut hi) = (lo - m, hi + m);
    // Where the line meets the axis (radial component along e vanishes).
    let de = d.dot(e);
    if de.abs() > 1e-12 {
        let t_axis = -(p - o).dot(e) / de;
        // The meridian half-plane has a non-negative radius along `e`.
        if de > 0.0 {
            lo = lo.max(t_axis);
        } else {
            hi = hi.min(t_axis);
        }
    }
    if hi - lo <= 1e-12 {
        return Err("degenerate surface of revolution".into());
    }
    Ok(mt::Curve::Line(mt::Line(p + d * lo, p + d * hi)))
}

fn revolved(curve: mt::Curve, o: mt::Point3, axis: mt::Vector3) -> mt::Surface {
    mt::Surface::RevolutedCurve(mt::Processor::new(mt::RevolutedCurve::by_revolution(curve, o, axis)))
}

/// A surface of revolution whose normal at the profile point `(u, 0)` points along `expected`.
/// The rotation is reversed rather than the surface inverted: truck's inverted `Processor`
/// swaps the parameters but not the search hints, which breaks meshing.
pub(crate) fn revolved_oriented(curve: mt::Curve, o: mt::Point3, axis: mt::Vector3, u: f64, expected: mt::Vector3) -> mt::Surface {
    let s = revolved(curve.clone(), o, axis);
    if s.normal(u, 0.0).dot(expected) >= 0.0 {
        return s;
    }
    revolved(curve, o, -axis)
}

/// NURBS is projective: every homogeneous pole can share one scale.
/// Normalize only uniformly tiny STEP surface weights. Truck's rational
/// derivative uses w squared and cubed, even when the represented shape has
/// ordinary model-space coordinates. Preserve ordinary and broad-ratio nets.
fn stabilize_extreme_surface_weights(weights: &mut [Vec<f64>]) {
    const EXPONENT: u64 = 0x7ff << 52;
    const SAFE_LOW: f64 = f64::from_bits((1023 - 128) << 52);
    let (least, largest) = weights.iter().flatten().fold((f64::INFINITY, 0.0_f64), |(lo, hi), &w| (lo.min(w), hi.max(w)));
    if largest == 0.0 || largest >= SAFE_LOW {
        return;
    }
    // Use a finite power of two, including MIN_POSITIVE if the largest
    // input is subnormal. Scaling is exact when the results stay normal.
    let scale = f64::from_bits((largest.to_bits() & EXPONENT).max(f64::MIN_POSITIVE.to_bits()));
    if least / scale < SAFE_LOW {
        return; // Do not collapse tiny relative weights in a broad-ratio net.
    }
    for weight in weights.iter_mut().flatten() {
        *weight /= scale;
    }
}

pub(crate) fn bspline_surface(cx: &Ctx, e: &Entity) -> R<mt::Surface> {
    let (base, knots, kind): (Vec<Param>, Option<[Option<&Param>; 4]>, &str) = if e.is_complex() {
        let b = e.record("B_SPLINE_SURFACE").ok_or("complex surface without B_SPLINE_SURFACE")?;
        let mut base = vec![Param::Str(String::new())];
        base.extend(b.iter().cloned());
        let k = e.record("B_SPLINE_SURFACE_WITH_KNOTS").map(|k| [k.first(), k.get(1), k.get(2), k.get(3)]);
        let kind = if e.has("BEZIER_SURFACE") {
            "BEZIER"
        } else if e.has("UNIFORM_SURFACE") {
            "UNIFORM"
        } else {
            "QUASI"
        };
        (base, k, kind)
    } else {
        let p = e.params();
        let k = (e.name() == "B_SPLINE_SURFACE_WITH_KNOTS").then(|| [p.get(8), p.get(9), p.get(10), p.get(11)]);
        let kind = match e.name() {
            "BEZIER_SURFACE" => "BEZIER",
            "UNIFORM_SURFACE" => "UNIFORM",
            _ => "QUASI",
        };
        (p.to_vec(), k, kind)
    };
    let deg = |i: usize| base.get(i).and_then(Param::as_i64).filter(|d| (1..=32).contains(d)).map(|d| d as usize).ok_or("bad B-spline degree");
    let (du, dv) = (deg(1)?, deg(2)?);
    let rows = base.get(3).and_then(Param::as_list).ok_or("B-spline surface without control points")?;
    let mut ctrl: Vec<Vec<mt::Point3>> = Vec::with_capacity(rows.len());
    let mut total = 0usize;
    for r in rows {
        let r = r.as_list().ok_or("bad control point row")?;
        total += r.len();
        if total > MAX_CTRL {
            return Err("B-spline surface with too many control points".into());
        }
        ctrl.push(r.iter().map(|c| point(cx, c.as_ref_id().ok_or("bad control point")?)).collect::<R<_>>()?);
    }
    let nu = ctrl.len();
    let nv = ctrl.first().map(Vec::len).unwrap_or(0);
    if nu == 0 || ctrl.iter().any(|r| r.len() != nv) {
        return Err("ragged B-spline control net".into());
    }
    let (ku, kv) = match knots {
        Some([mu, mv, ku, kv]) => (knot_vec(mu, ku, nu + du + 1)?, knot_vec(mv, kv, nv + dv + 1)?),
        None => (generated_knots(kind, nu, du)?, generated_knots(kind, nv, dv)?),
    };
    if ku.len() != nu + du + 1 || kv.len() != nv + dv + 1 {
        return Err("B-spline surface knot counts do not match the control net".into());
    }
    let bsp = mt::BSplineSurface::try_new((ku, kv), ctrl).map_err(|e| format!("B-spline surface: {e}"))?;
    match e.record("RATIONAL_B_SPLINE_SURFACE") {
        Some(r) => {
            let mut w: Vec<Vec<f64>> = r
                .first()
                .and_then(Param::as_list)
                .ok_or("rational surface without weights")?
                .iter()
                .map(|row| weights_list(Some(row)))
                .collect::<R<_>>()?;
            if w.len() != nu || w.iter().any(|r| r.len() != nv) {
                return Err("weights do not match the control net".into());
            }
            stabilize_extreme_surface_weights(&mut w);
            let n = mt::NurbsSurface::<mt::Vector4>::try_from_bspline_and_weights(bsp, w).map_err(|e| format!("rational surface: {e}"))?;
            Ok(mt::Surface::NurbsSurface(mt::NurbsSurface::new(clamped_surface(n.into_non_rationalized()))))
        }
        None => Ok(mt::Surface::BSplineSurface(clamped_surface(bsp))),
    }
}

#[cfg(test)]
mod nurbs_weight_scale_tests {
    use super::*;
    use mt::ParametricSurface;
    use solidcraft_geom::Vec3;

    #[test]
    fn common_weight_scale_preserves_a_rational_step_quarter_cylinder() {
        // A single quadratic rational quarter circle of radius 2 swept
        // over 3 mm. Only the common weight multiplier changes between files.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let source = |scale: f64| {
            let mid = scale * h;
            format!(
                "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Rational surface common weight scale witness'),'2;1');
FILE_NAME('rational-quarter-cylinder.step','',(''),(''),'','hand','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=DIRECTION('',(1.,0.,0.));
#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);
#5=CARTESIAN_POINT('',(2.,0.,0.));
#6=CARTESIAN_POINT('',(2.,2.,0.));
#7=CARTESIAN_POINT('',(0.,2.,0.));
#8=CARTESIAN_POINT('',(2.,0.,3.));
#9=CARTESIAN_POINT('',(2.,2.,3.));
#10=CARTESIAN_POINT('',(0.,2.,3.));
#11=CARTESIAN_POINT('',(0.,0.,3.));
#12=AXIS2_PLACEMENT_3D('',#11,#2,#3);
#13=CIRCLE('',#4,2.);
#14=CIRCLE('',#12,2.);
#15=VECTOR('',#2,1.);
#16=LINE('',#7,#15);
#17=LINE('',#5,#15);
#18=VERTEX_POINT('',#5);
#19=VERTEX_POINT('',#7);
#20=VERTEX_POINT('',#10);
#21=VERTEX_POINT('',#8);
#22=EDGE_CURVE('',#18,#19,#13,.T.);
#23=EDGE_CURVE('',#19,#20,#16,.T.);
#24=EDGE_CURVE('',#20,#21,#14,.F.);
#25=EDGE_CURVE('',#21,#18,#17,.F.);
#26=ORIENTED_EDGE('',*,*,#22,.T.);
#27=ORIENTED_EDGE('',*,*,#23,.T.);
#28=ORIENTED_EDGE('',*,*,#24,.T.);
#29=ORIENTED_EDGE('',*,*,#25,.T.);
#30=EDGE_LOOP('',(#26,#27,#28,#29));
#31=FACE_OUTER_BOUND('',#30,.T.);
#32=(BOUNDED_SURFACE()B_SPLINE_SURFACE(2,1,((#5,#8),(#6,#9),(#7,#10)),.UNSPECIFIED.,.F.,.F.,.F.)
B_SPLINE_SURFACE_WITH_KNOTS((3,3),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()
RATIONAL_B_SPLINE_SURFACE((({scale:.16E},{scale:.16E}),({mid:.16E},{mid:.16E}),({scale:.16E},{scale:.16E})))REPRESENTATION_ITEM('')SURFACE());
#33=ADVANCED_FACE('',(#31),#32,.T.);
#34=OPEN_SHELL('',(#33));
#35=SHELL_BASED_SURFACE_MODEL('Rational quarter cylinder',(#34));
#36=SHAPE_REPRESENTATION('',(#35),#37);
#37=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#38))GLOBAL_UNIT_ASSIGNED_CONTEXT((#39,#40))REPRESENTATION_CONTEXT('',''));
#38=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),#39,'','');
#39=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#40=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#41=APPLICATION_CONTEXT('configuration controlled 3d designs of mechanical parts and assemblies');
#42=PRODUCT_CONTEXT('',#41,'mechanical');
#43=PRODUCT('NURBS-WEIGHTS','Rational quarter cylinder','',(#42));
#44=PRODUCT_DEFINITION_FORMATION('','',#43);
#45=PRODUCT_DEFINITION_CONTEXT('part definition',#41,'design');
#46=PRODUCT_DEFINITION('design','',#44,#45);
#47=PRODUCT_DEFINITION_SHAPE('','',#46);
#48=SHAPE_DEFINITION_REPRESENTATION(#47,#36);
ENDSEC;
END-ISO-10303-21;
"
            )
        };
        let read_surface = |text: &str| {
            assert_eq!(crate::step_validate(text).unwrap(), 48);
            let ex = super::super::p21::parse(text).unwrap();
            let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
            let trim = [5, 7, 10, 8].map(|id| point(&cx, id).unwrap());
            let support = surface(&cx, 32, &trim, &[], true, 0).unwrap();
            assert!(matches!(support, mt::Surface::NurbsSurface(_)), "expected parsed rational surface");
            support
        };
        let finite = |v: mt::Vector3| [v.x, v.y, v.z].into_iter().all(f64::is_finite);
        let check_position = |s: &mt::Surface| {
            let z_middle = 1.5;
            let midpoint = mt::Point3::new(2.0 * h, 2.0 * h, z_middle);
            assert!(s.subs(0.5, 0.5).distance(midpoint) < 1e-10, "midpoint {:?}", s.subs(0.5, 0.5));
        };
        let check_derivatives = |s: &mt::Surface| {
            let d = 4.0 / (1.0 + h);
            let du = s.uder(0.5, 0.5);
            let dv = s.vder(0.5, 0.5);
            let normal = s.normal(0.5, 0.5);
            assert!(finite(du) && (du - mt::Vector3::new(-d, d, 0.0)).magnitude() < 1e-9, "du={du:?}");
            assert!(finite(dv) && (dv - mt::Vector3::new(0., 0., 3.)).magnitude() < 1e-9, "dv={dv:?}");
            assert!(finite(normal) && (normal - mt::Vector3::new(h, h, 0.)).magnitude() < 1e-9, "normal={normal:?}");
        };
        let check_import = |text: &str| {
            let doc = crate::step_import(text).unwrap();
            let [body] = doc.bodies.as_slice() else { panic!("expected one authored open NURBS face: {:?}", doc.warnings) };
            assert!(doc.warnings.is_empty() && !body.closed && body.file_faces == 1, "{:?}", doc.warnings);
            assert_eq!((body.body.face_count(), body.body.edge_count(), body.body.vertex_count()), (1, 4, 4));
            let m = crate::measure(&body.body).unwrap();
            assert!((m.area - 3.0 * PI).abs() < 1.5e-2, "quarter-cylinder area={}", m.area);
            assert!(m.bbox.min.dist(Vec3::ZERO) < 1e-5 && m.bbox.max.dist(Vec3::new(2., 2., 3.)) < 1e-5);
        };
        for scale in [1.0, 8.0] {
            let text = source(scale);
            let s = read_surface(&text);
            check_position(&s);
            check_derivatives(&s);
            check_import(&text);
        }

        let text = source(1e-200);
        let s = read_surface(&text);
        check_position(&s);
        // A homogeneous point still projects correctly in the old path,
        // but squaring its tiny weight underflows in the derivative quotient.
        let (du, dv, n) = (s.uder(0.5, 0.5), s.vder(0.5, 0.5), s.normal(0.5, 0.5));
        if !finite(du) && !finite(dv) && !finite(n) {
            let public_read = match crate::step_import(&text) {
                Ok(doc) => format!("bodies={} warnings={:?}", doc.bodies.len(), doc.warnings),
                Err(e) => e.to_string(),
            };
            panic!(
                "common tiny STEP NURBS weights made both tangents and normal nonfinite: du={du:?} dv={dv:?} normal={n:?}; public import: {public_read}"
            );
        }
        check_derivatives(&s);
        check_import(&text);
    }
}

/// Resolve exact analytic offsets. Each intermediate offset is checked: an invalid inner
/// offset must not become valid merely because an outer offset cancels its distance.
/// Entity attributes follow ISO 10303-42 (`basis_surface`, `distance`, `self_intersect`).
fn offset_basis(cx: &Ctx, id: u64, depth: usize) -> R<(u64, f64)> {
    if depth > MAX_GEOM_DEPTH {
        return Err("surface definitions nested too deeply".into());
    }
    let e = entity(cx, id)?;
    if e.name() != "OFFSET_SURFACE" {
        return Ok((id, 0.0));
    }
    let p = e.params();
    let basis = p.get(1).and_then(Param::as_ref_id).ok_or("offset surface without basis")?;
    let distance = length(cx, p.get(2), "offset distance")?;
    if !matches!(p.get(3).and_then(Param::as_enum), Some("T" | "F" | "U")) {
        return Err("offset surface without a logical self_intersect flag".into());
    }
    let (basis, inner) = offset_basis(cx, basis, depth + 1)?;
    let offset = inner + distance;
    if !offset.is_finite() || offset.abs() >= MAX_COORD {
        return Err("offset distance out of range after unit conversion".into());
    }
    let e = entity(cx, basis)?;
    let p = e.params();
    match e.name() {
        "PLANE" => {}
        "CYLINDRICAL_SURFACE" | "SPHERICAL_SURFACE" => {
            let radius = length(cx, p.get(2), "radius")?;
            if radius <= 0.0 || !(1e-9..MAX_COORD).contains(&(radius + offset)) {
                return Err("offset surface collapses or reverses its radius".into());
            }
        }
        "CONICAL_SURFACE" => {
            let radius = length(cx, p.get(2), "radius")?;
            let angle = num(p.get(3), "semi angle")? * cx.ang;
            if radius < 0.0 || !(angle.abs() > 1e-9 && angle.abs() < FRAC_PI_2 - 1e-9) || !(0.0..MAX_COORD).contains(&(radius + offset / angle.cos()))
            {
                return Err("offset cone has an invalid reference radius or angle".into());
            }
        }
        "TOROIDAL_SURFACE" => {
            let major = length(cx, p.get(2), "major radius")?;
            let minor = length(cx, p.get(3), "minor radius")?;
            if minor <= 0.0 || major <= minor || major >= MAX_COORD || !(1e-9..major).contains(&(minor + offset)) {
                return Err("offset torus collapses or becomes self-intersecting".into());
            }
        }
        _ if offset == 0.0 => {}
        n => return Err(format!("unsupported OFFSET_SURFACE basis surface {n}")),
    }
    Ok((basis, offset))
}

/// A STEP surface entity as a kernel surface whose normal is the STEP surface normal.
/// `extent` holds points of the face boundary (bounds the analytic surfaces' parameter ranges).
/// `sense` false gives the opposite normal (a face with `same_sense = .F.`).
/// `seam` holds points of the face's seam edges (edges its loops use twice).
pub(crate) fn surface(cx: &Ctx, id: u64, extent: &[mt::Point3], seam: &[mt::Point3], sense: bool, depth: usize) -> R<mt::Surface> {
    let sign = if sense { 1.0 } else { -1.0 };
    let flip = |mut s: mt::Surface| {
        if !sense {
            s.invert();
        }
        s
    };
    if depth > MAX_GEOM_DEPTH {
        return Err("surface definitions nested too deeply".into());
    }
    let source_id = id;
    let (id, offset) = offset_basis(cx, id, depth)?;
    let e = entity(cx, id)?;
    if e.is_complex() {
        return bspline_surface(cx, e).map(flip);
    }
    let p = e.params();
    let placement = || -> R<Frame> { frame(cx, p.get(1).and_then(Param::as_ref_id).ok_or("surface without placement")?) };
    match e.name() {
        "PLANE" => {
            let f = placement()?;
            let o = f.o + f.z * offset;
            Ok(flip(mt::Surface::Plane(mt::Plane::new(o, o + f.x, o + f.y))))
        }
        "CYLINDRICAL_SURFACE" => {
            let f = seam_frame(&placement()?, extent, seam);
            let r = length(cx, p.get(2), "radius")? + offset;
            if r <= 0.0 {
                return Err("cylinder radius must be positive".into());
            }
            let (lo, hi) = span_along(extent, f.o, f.z);
            let line = mt::Curve::Line(mt::Line(f.at(r, 0.0, lo), f.at(r, 0.0, hi)));
            Ok(revolved_oriented(line, f.o, f.z, 0.5, f.x * sign))
        }
        "CONICAL_SURFACE" => {
            let f = seam_frame(&placement()?, extent, seam);
            let basis_r = length(cx, p.get(2), "radius")?;
            let a = num(p.get(3), "semi angle")? * cx.ang;
            let r = basis_r + offset / a.cos();
            if r < 0.0 || !(a.abs() > 1e-9 && a.abs() < FRAC_PI_2 - 1e-9) {
                return Err("bad cone".into());
            }
            let t = a.tan();
            let (mut lo, mut hi) = span_along(extent, f.o, f.z);
            // ISO 10303-42 permits a signed radial law on either side of the apex.
            // Recognize the negative nappe only from the authored boundary, not
            // the padded profile range. Keep wrapped/offset and mixed cases on
            // the existing path.
            let negative_nappe = if depth == 0 && source_id == id && offset == 0.0 {
                let mut negative = false;
                let all_nonpositive = extent.iter().all(|q| {
                    let axial_radius = (q - f.o).dot(f.z) * t;
                    let signed_radius = r + axial_radius;
                    let rounding = 32.0 * f64::EPSILON * (r.abs() + axial_radius.abs());
                    negative |= signed_radius < -rounding;
                    signed_radius.is_finite() && signed_radius <= 0.0
                });
                all_nonpositive && negative
            } else {
                false
            };
            // Stop at the apex.
            let apex = -r / t;
            if (t > 0.0) != negative_nappe {
                lo = lo.max(apex);
            } else {
                hi = hi.min(apex);
            }
            if hi - lo <= 1e-9 {
                return Err("cone face has no extent".into());
            }
            let (radius_lo, radius_hi, normal_z) =
                if negative_nappe { ((-r - lo * t).max(0.0), (-r - hi * t).max(0.0), a.sin()) } else { (r + lo * t, r + hi * t, -a.sin()) };
            let line = mt::Curve::Line(mt::Line(f.at(radius_lo, 0.0, lo), f.at(radius_hi, 0.0, hi)));
            Ok(revolved_oriented(line, f.o, f.z, 0.5, (f.x * a.cos() + f.z * normal_z) * sign))
        }
        "SPHERICAL_SURFACE" => {
            let f = placement()?;
            let r = length(cx, p.get(2), "radius")? + offset;
            if r <= 0.0 {
                return Err("sphere radius must be positive".into());
            }
            // With seam edges the file's own parameterisation fits the loops; else pick poles
            // away from the boundary.
            // A small patch (a corner blend) gets poles away from it even when the file runs a
            // seam through it: a seam ending at a pole on the patch boundary leaves the mesher
            // no way to tell the patch from the rest of the sphere.
            let f = if seam.is_empty() || mean_direction(&f, extent) > 0.3 {
                let z = sphere_axis(&f, extent);
                let x = any_perpendicular(z);
                seam_frame(&Frame { o: f.o, x, y: z.cross(x), z }, extent, seam)
            } else {
                seam_frame(&f, extent, seam)
            };
            let half = Frame { o: f.o, x: f.x, y: f.z, z: -f.y };
            let arc = conic_arc(&half, r, r, -FRAC_PI_2, PI);
            let um = (arc.range_tuple().0 + arc.range_tuple().1) * 0.5;
            Ok(revolved_oriented(mt::Curve::NurbsCurve(arc), f.o, f.z, um, f.x * sign))
        }
        "TOROIDAL_SURFACE" => {
            let f = placement()?;
            let (big, small) = (length(cx, p.get(2), "major radius")?, length(cx, p.get(3), "minor radius")? + offset);
            if small <= 0.0 || big < 0.0 {
                return Err("bad torus radii".into());
            }
            // Seam edges either run around the axis (constant tube angle) or around the tube
            // (constant azimuth); each fixes one parameter seam.
            let tube_seam: Vec<mt::Point3> =
                seam.iter().copied().filter(|p| common_angle(std::iter::once(tube_angle(&f, big, *p))).is_some()).collect();
            let phis_seam = common_angle(tube_seam.iter().map(|p| tube_angle(&f, big, *p)));
            let az_seam: Vec<mt::Point3> = if phis_seam.is_some() { Vec::new() } else { seam.to_vec() };
            let f = seam_frame(&f, extent, &az_seam);
            let phis: Vec<f64> = extent.iter().map(|p| tube_angle(&f, big, *p)).collect();
            let phi0 = match (phis_seam, largest_gap(&phis)) {
                (Some(m), _) => m,
                (None, Some((m, _))) => m,
                (None, None) => 0.0,
            };
            let tube = Frame { o: f.at(big, 0.0, 0.0), x: f.x, y: f.z, z: -f.y };
            let circle = conic_arc(&tube, small, small, phi0, TAU);
            let u0 = circle.range_tuple().0;
            let outward = f.x * phi0.cos() + f.z * phi0.sin();
            Ok(revolved_oriented(mt::Curve::NurbsCurve(circle), f.o, f.z, u0, outward * sign))
        }
        "B_SPLINE_SURFACE_WITH_KNOTS" | "BEZIER_SURFACE" | "UNIFORM_SURFACE" | "QUASI_UNIFORM_SURFACE" => bspline_surface(cx, e).map(flip),
        "SURFACE_OF_REVOLUTION" => {
            let g = curve(cx, p.get(1).and_then(Param::as_ref_id).ok_or("revolution without profile")?, depth + 1)?;
            let (o, axis) = axis1(cx, p.get(2).and_then(Param::as_ref_id).ok_or("revolution without axis")?)?;
            let profile = match &g {
                CurveGeo::Line { p, d } => revolved_line(*p, *d, o, axis, extent)?,
                _ => bounded_curve(&g, extent)?,
            };
            // ISO 10303-42 parameterises a surface of revolution by the angle u and the profile
            // v, so its normal is ∂S/∂angle × ∂S/∂profile: the opposite of truck's revolution
            // (profile first). Strict readers take it this way. Reversed sense turns it back.
            Ok(revolved(profile, o, -axis * sign))
        }
        "SURFACE_OF_LINEAR_EXTRUSION" => {
            let g = curve(cx, p.get(1).and_then(Param::as_ref_id).ok_or("extrusion without profile")?, depth + 1)?;
            let (_, v) = ent_of(cx, p.get(2), "extrusion vector")?;
            let d = direction(cx, v.params().get(1).and_then(Param::as_ref_id).ok_or("VECTOR without direction")?)?;
            let profile = match &g {
                CurveGeo::Conic { f, a, b } if d.dot(f.z).abs() > 1e-12 => {
                    // Keep the closed profile's parameter seam outside the trim. Otherwise a
                    // tooth tip crossing it can mesh as almost the whole extruded ellipse.
                    let dz = d.dot(f.z);
                    let angle = |p: &mt::Point3| {
                        let q = p - f.o;
                        let q = q - d * (q.dot(f.z) / dz);
                        (q.dot(f.y) / b).atan2(q.dot(f.x) / a)
                    };
                    let start = common_angle(seam.iter().map(angle))
                        .or_else(|| largest_gap(&extent.iter().map(angle).collect::<Vec<_>>()).map(|(mid, _)| mid))
                        .unwrap_or(0.0);
                    mt::Curve::NurbsCurve(conic_arc(f, *a, *b, start, TAU))
                }
                _ => bounded_curve(&g, extent)?,
            };
            let nurbs: mt::NurbsCurve<mt::Vector4> = match profile {
                mt::Curve::Line(l) => mt::BSplineCurve::new(mt::KnotVec::bezier_knot(1), vec![l.0, l.1]).into(),
                mt::Curve::BSplineCurve(c) => c.into(),
                mt::Curve::NurbsCurve(c) => c,
                mt::Curve::IntersectionCurve(_) => {
                    return Err("unsupported extrusion profile".into());
                }
            };
            let (t0, t1) = nurbs.range_tuple();
            let profile: Vec<mt::Point3> = (0..=32).map(|i| nurbs.subs(t0 + (t1 - t0) * i as f64 / 32.0)).collect();
            let (plo, phi) = span_along(&profile, mt::Point3::new(0.0, 0.0, 0.0), d);
            let (elo, ehi) = span_along(extent, mt::Point3::new(0.0, 0.0, 0.0), d);
            let (lo, hi) = (elo - phi, ehi - plo);
            let bsp = nurbs.into_non_rationalized();
            let shift = |w: &mt::Vector4, s: f64| mt::Vector4::new(w.x + d.x * s * w.w, w.y + d.y * s * w.w, w.z + d.z * s * w.w, w.w);
            let ctrl: Vec<Vec<mt::Vector4>> = bsp.control_points().iter().map(|w| vec![shift(w, lo), shift(w, hi)]).collect();
            let s =
                mt::BSplineSurface::try_new((bsp.knot_vec().clone(), mt::KnotVec::bezier_knot(1)), ctrl).map_err(|e| format!("extrusion: {e}"))?;
            Ok(flip(mt::Surface::NurbsSurface(mt::NurbsSurface::new(s))))
        }
        "RECTANGULAR_TRIMMED_SURFACE" | "CURVE_BOUNDED_SURFACE" => {
            surface(cx, p.get(1).and_then(Param::as_ref_id).ok_or("trimmed surface without basis")?, extent, seam, sense, depth + 1)
        }
        n => Err(format!("unsupported surface {n}")),
    }
}

#[cfg(test)]
mod cone_nappe_tests {
    use super::*;
    use mt::ParametricSurface;
    use solidcraft_geom::Vec3;
    use std::f64::consts::FRAC_PI_4;

    #[test]
    fn conical_surface_preserves_a_quarter_frustum_on_the_negative_nappe() {
        let source = |side: i32, axis: i32| {
            let (z2, z4) = (2 * side, 4 * side);
            // For decreasing world Z the loop order is reversed, so the
            // exterior normal still points away from the axis.
            let (su, order) = if side > 0 { ("T", "#31,#32,#33,#34") } else { ("F", "#34,#33,#32,#31") };
            format!(
                "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('Conical surface nappe witness'),'2;1');
FILE_NAME('cone-quarter-frustum.step','',(''),(''),'','hand','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.));
#2=DIRECTION('',(0.,0.,1.));
#3=DIRECTION('',(1.,0.,0.));
#4=DIRECTION('',(0.,0.,{axis}.));
#5=AXIS2_PLACEMENT_3D('',#1,#4,#3);
#6=CONICAL_SURFACE('',#5,0.,{FRAC_PI_4:.16E});
#7=DIRECTION('',(0.,1.,{side}.));
#8=DIRECTION('',(1.,0.,{side}.));
#9=VECTOR('',#7,1.);
#10=VECTOR('',#8,1.);
#11=CARTESIAN_POINT('',(2.,0.,{z2}.));
#12=CARTESIAN_POINT('',(0.,2.,{z2}.));
#13=CARTESIAN_POINT('',(0.,4.,{z4}.));
#14=CARTESIAN_POINT('',(4.,0.,{z4}.));
#15=VERTEX_POINT('',#11);
#16=VERTEX_POINT('',#12);
#17=VERTEX_POINT('',#13);
#18=VERTEX_POINT('',#14);
#19=CARTESIAN_POINT('',(0.,0.,{z2}.));
#20=CARTESIAN_POINT('',(0.,0.,{z4}.));
#21=AXIS2_PLACEMENT_3D('',#19,#2,#3);
#22=AXIS2_PLACEMENT_3D('',#20,#2,#3);
#23=CIRCLE('',#21,2.);
#24=CIRCLE('',#22,4.);
#25=LINE('',#12,#9);
#26=LINE('',#11,#10);
#27=EDGE_CURVE('',#15,#16,#23,.T.);
#28=EDGE_CURVE('',#16,#17,#25,.T.);
#29=EDGE_CURVE('',#17,#18,#24,.F.);
#30=EDGE_CURVE('',#18,#15,#26,.F.);
#31=ORIENTED_EDGE('',*,*,#27,.{su}.);
#32=ORIENTED_EDGE('',*,*,#28,.{su}.);
#33=ORIENTED_EDGE('',*,*,#29,.{su}.);
#34=ORIENTED_EDGE('',*,*,#30,.{su}.);
#35=EDGE_LOOP('',({order}));
#36=FACE_OUTER_BOUND('',#35,.T.);
#37=ADVANCED_FACE('',(#36),#6,.T.);
#38=OPEN_SHELL('',(#37));
#39=SHELL_BASED_SURFACE_MODEL('Quarter cone',(#38));
#40=SHAPE_REPRESENTATION('',(#39),#41);
#41=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#42))GLOBAL_UNIT_ASSIGNED_CONTEXT((#43,#44))REPRESENTATION_CONTEXT('',''));
#42=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),#43,'','');
#43=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#44=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
#45=APPLICATION_CONTEXT('configuration controlled 3d designs of mechanical parts and assemblies');
#46=PRODUCT_CONTEXT('',#45,'mechanical');
#47=PRODUCT('CONE-NAPPE','Quarter cone','',(#46));
#48=PRODUCT_DEFINITION_FORMATION('','',#47);
#49=PRODUCT_DEFINITION_CONTEXT('part definition',#45,'design');
#50=PRODUCT_DEFINITION('design','',#48,#49);
#51=PRODUCT_DEFINITION_SHAPE('','',#50);
#52=SHAPE_DEFINITION_REPRESENTATION(#51,#40);
ENDSEC;
END-ISO-10303-21;
"
            )
        };
        let support = |text: &str| {
            assert_eq!(crate::step_validate(text).unwrap(), 52);
            let ex = super::super::p21::parse(text).unwrap();
            let cx = Ctx { ex: &ex, len: 1.0, ang: 1.0, tol: 1e-6, snap: 1e-6 };
            let trim = [11, 12, 13, 14].map(|id| point(&cx, id).unwrap());
            surface(&cx, 6, &trim, &[], true, 0)
        };
        let check_surface = |surface: &mt::Surface, side: f64| {
            let h = std::f64::consts::FRAC_1_SQRT_2;
            let q = mt::Point3::new(3.0 * h, 3.0 * h, 3.0 * side);
            let uv = truck_meshalgo::tessellation::project_trim_point(surface, q, None, 1e-6).unwrap();
            assert!(surface.subs(uv.0, uv.1).distance(q) < 1e-6);
            let normal = mt::Vector3::new(h, h, -side).normalize();
            assert!(surface.normal(uv.0, uv.1).dot(normal) > 0.99);
        };
        let check_import = |text: &str, side: i32| {
            let doc = crate::step_import(text).unwrap();
            let [body] = doc.bodies.as_slice() else { panic!("expected one conical sheet: {:?}", doc.warnings) };
            assert!(doc.warnings.is_empty() && !body.closed && body.file_faces == 1, "{:?}", doc.warnings);
            assert_eq!((body.body.face_count(), body.body.edge_count(), body.body.vertex_count()), (1, 4, 4));
            let m = crate::measure(&body.body).unwrap();
            // ∫[2,4] ∫[0,π/2] |z|√2 du d|z| = 3π√2.
            let area = 3.0 * PI * 2.0_f64.sqrt();
            assert!((m.area - area).abs() < 3e-2, "actual area={} expected={area}", m.area);
            let (lo, hi) = if side > 0 { (2., 4.) } else { (-4., -2.) };
            assert!(m.bbox.min.dist(Vec3::new(0., 0., lo)) < 1e-5 && m.bbox.max.dist(Vec3::new(4., 4., hi)) < 1e-5);
        };
        // Positive reference, and exactly the intended negative-world-Z
        // geometry on the positive nappe of an explicitly reversed axis.
        for (side, axis) in [(1, 1), (-1, -1)] {
            let text = source(side, axis);
            check_surface(&support(&text).unwrap(), f64::from(side));
            check_import(&text, side);
        }

        // With +Z authored, the ISO 10303-42 axial parameter v may be negative.
        // Radius R+v*tan(α) is then signed; u shifts by π, not the physical face.
        let text = source(-1, 1);
        check_surface(&support(&text).expect("valid lower-nappe conical support"), -1.);
        check_import(&text, -1);
    }
}
