//! 2D offset of planar curves (XY-parallel plane).
//!
//! Sign: a positive distance is to the left of the curve direction in XY, the same convention as
//! the existing 「XY 折れ線オフセット（近似）」 node.
//!
//! Inputs whose exact `CurveGeometry` is a circular arc or circle in an XY-parallel plane are
//! offset analytically and keep an exact rational quadratic arc/circle geometry. Other inputs are
//! offset as polylines with self-intersection removal by `cavalier_contours` (MIT OR
//! Apache-2.0, pure Rust). Exact non-circular NURBS geometry is first discretized with chord
//! deviation at most `max(1e-4 model units, 1e-9 * local span extent)` (subdivision tests the
//! midpoint and quarter points against half that limit). Outer corner joins are sampled round
//! arcs at most 1 degree apart (chord error below 0.0002 of the join radius); joins are not stored
//! as exact NURBS arcs. The returned `points` cache matches the polyline geometry; for exact arcs
//! the regression cache is a sampled view of the exact rational arc.
//!
//! For a closed loop, an offset that collapses the interior (non-positive signed radius) yields no
//! curve. An open circular arc offset past its centre maps pointwise to a circular arc of radius
//! `|r - d|` on the opposite side of the centre with the same oriented sweep; when the signed
//! radius is numerically zero (within `radius * 1e-8`) the point-size arc is omitted.
//!
//! `cavalier_contours` decides that two adjacent offset lines are collinear from an absolute
//! cross-product threshold, while the matching consistency check in its collinear join branch is a
//! distance comparison. For finely sampled curves the area threshold is reached long before the
//! distance one, so a real corner would be routed through that branch: a debug build panics and a
//! release build trims the join at a slightly wrong parameter without reporting anything. The
//! positional epsilon passed to the offset is therefore reduced (never raised) so every
//! non-degenerate corner keeps a cross product above it; inputs for which that is impossible at
//! their coordinate magnitude are rejected explicitly.
//!
//! Because `cavalier_contours` uses positional coincidence epsilon `1e-5` and slice validity
//! distance epsilon `1e-4`, nonzero offsets smaller than `1e-4` and input edges/radii smaller than
//! `1e-5` are rejected explicitly rather than silently producing an empty result. A documented
//! true collapse (a closed loop eroded past its interior, a full circle eroded to or past its
//! centre, or an open arc whose signed offset radius is within `radius * 1e-8` of zero) still
//! yields an empty output list; a larger nonzero output radius below `1e-5` is rejected
//! explicitly.

use crate::curve_geometry::{
    CurveGeometry, MAX_CONTROLS, NurbsCurve, Point3, add, cross, dot, norm, scale, sub, unit,
};
use crate::engine::cancelled;
use crate::model::{Curve, Value};
use cavalier_contours::polyline::{PlineOffsetOptions, PlineSource, PlineSourceMut, Polyline};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

type R<T> = Result<T, String>;

/// Largest number of offsets one node call produces.
pub const MAX_OFFSETS: usize = 64;
/// Largest number of input points accepted.
const MAX_INPUT_POINTS: usize = 100_000;
/// Aggregate preview-point budget for all offsets and all components of one node call.
/// Each individual output curve is separately capped to `MAX_CONTROLS` control points by
/// `to_curve`; this aggregate guard bounds work when self-intersection removal yields many loops.
const MAX_OUTPUT_POINTS: usize = 2_000_000;
/// Largest absolute distance, in the model's length unit.
const MAX_DISTANCE: f64 = 1e9;
/// Largest angle between neighbouring sampled points on a join arc (radians).
const ARC_STEP: f64 = PI / 180.;
/// Bulges smaller than this are straight segments.
const LINE_BULGE: f64 = 1e-12;
/// Largest height difference, in the plane's Z, for an input to count as planar.
const PLANE_EPS: f64 = 1e-8;
/// Upper bound for `cavalier_contours::PlineOffsetOptions::pos_equal_eps`.
///
/// A single offset uses this value or a smaller one derived from the input, because the dependency
/// tests collinearity with an absolute cross product but its collinear join branch checks a
/// distance against the same epsilon (`offset_pos_equal_eps` explains the reduction).
const POS_EQUAL_EPS: f64 = 1e-5;
/// `cavalier_contours::PlineOffsetOptions::offset_dist_eps` value used for every offset.
const OFFSET_DIST_EPS: f64 = 1e-4;
/// `cavalier_contours`' `Real::fuzzy_epsilon` for `f64`: at or below this sine of the turn between
/// adjacent tangents its join code takes the degenerate-gap path instead of a line intersection.
/// Keep in sync with `impl_fuzzy_eq!(f64, 1.0e-8)` in the dependency.
const DEGENERATE_TURN_EPS: f64 = 1e-8;
/// Bound factor for the round-off of an offset edge cross product, see `offset_pos_equal_eps`.
const CROSS_ROUNDING_FACTOR: f64 = 8.;
/// Smallest nonzero offset distance that has a positive slice-validity margin.
const MIN_OFFSET_DISTANCE: f64 = OFFSET_DIST_EPS;
/// Smallest accepted input feature (adjacent edge or circular radius) and nonzero output radius.
const MIN_INPUT_SIZE: f64 = POS_EQUAL_EPS;
/// Relative radius band treated as a numerically zero collapse radius.
const COLLAPSE_RADIUS_REL: f64 = 1e-8;
/// Absolute chord tolerance for discretizing exact non-circular curve geometry.
const SAMPLE_TOLERANCE_ABS: f64 = 1e-4;
/// Relative chord tolerance term for large exact curve spans.
const SAMPLE_TOLERANCE_REL: f64 = 1e-9;
/// Subdivision stops at half the documented chord tolerance so untested points between the
/// midpoint and quarter-point probes remain inside the documented bound.
const SAMPLE_TOLERANCE_SAFETY: f64 = 0.5;
/// Maximum adaptive subdivision depth for exact curve discretization.
const MAX_SAMPLE_DEPTH: usize = 20;

/// Offsets `curve` by `distance * k` for k = 1..=count. Output curves are ordered by k.
/// A zero distance returns the input unchanged, once.
pub fn offset_planar(
    curve: &Curve,
    distance: f64,
    count: f64,
    cancel: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    if !distance.is_finite() || distance.abs() > MAX_DISTANCE {
        return Err("オフセット距離は有限で、十分に小さい値にしてください。".into());
    }
    if count.fract() != 0. || !(1. ..=MAX_OFFSETS as f64).contains(&count) {
        return Err("オフセット数は 1 から 64 の整数にしてください。".into());
    }
    let input = prepare_input(curve, cancel)?;
    if distance == 0. {
        return Ok(vec![Value::Curve(Arc::new(curve.clone()))]);
    }
    if distance.abs() < MIN_OFFSET_DISTANCE {
        return Err(
            "オフセット距離が小さすぎます。0 以外の距離は絶対値 1e-4 以上にしてください。".into(),
        );
    }
    match input {
        OffsetInput::Circular { arc, z } => {
            if arc.radius < MIN_INPUT_SIZE {
                return Err(
                    "入力円・円弧の半径が小さすぎます。半径は 1e-5 以上にしてください。".into(),
                );
            }
            offset_circular(&arc, z, distance, count as usize, cancel)
        }
        OffsetInput::Polyline { points, closed, z } => {
            if has_degenerate_segment(&points, closed) {
                return Err(
                    "入力曲線が小さすぎます。隣接する点の間隔は 1e-5 以上にしてください。".into(),
                );
            }
            offset_polyline(&points, closed, z, distance, count as usize, cancel)
        }
    }
}

enum OffsetInput {
    Circular {
        arc: CircularArc,
        z: f64,
    },
    Polyline {
        points: Vec<Point3>,
        closed: bool,
        z: f64,
    },
}

fn prepare_input(curve: &Curve, cancel: &dyn Fn() -> bool) -> R<OffsetInput> {
    if let Some(geometry) = curve.geometry.as_ref() {
        return prepare_geometry(geometry, cancel);
    }
    let mut points = curve.points.clone();
    if points.len() > MAX_INPUT_POINTS {
        return Err("入力の点が多すぎます。間引いてください。".into());
    }
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return Err("曲線の座標が有限ではありません。".into());
    }
    if curve.closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let min = if curve.closed { 3 } else { 2 };
    if points.len() < min {
        return Err(
            "2D オフセットには、開いた曲線は 2 点以上、閉じた曲線は 3 点以上が必要です。".into(),
        );
    }
    let z = planar_z(&points)?;
    Ok(OffsetInput::Polyline {
        points,
        closed: curve.closed,
        z,
    })
}

fn prepare_geometry(geometry: &CurveGeometry, cancel: &dyn Fn() -> bool) -> R<OffsetInput> {
    cancelled(cancel)?;
    if let Some(arc) = recognize_circular_arc(geometry) {
        if !is_xy_planar_circle(&arc) {
            return Err("XYに平行な平面内の曲線だけに対応しています。".into());
        }
        let z = arc.center[2];
        for t in [0., 0.5, 1.] {
            let p = geometry.point(t)?;
            if !p.iter().all(|x| x.is_finite()) {
                return Err("曲線の座標が有限ではありません。".into());
            }
            if (p[2] - z).abs() > PLANE_EPS {
                return Err("XYに平行な平面内の曲線だけに対応しています。".into());
            }
        }
        return Ok(OffsetInput::Circular { arc, z });
    }
    let closed = geometry.closed()?;
    let mut points = sample_geometry(geometry, cancel)?;
    if closed && points.len() > 1 {
        points.pop();
    }
    if points.len() > MAX_INPUT_POINTS {
        return Err("入力の点が多すぎます。間引いてください。".into());
    }
    let min = if closed { 3 } else { 2 };
    if points.len() < min {
        return Err(
            "2D オフセットには、開いた曲線は 2 点以上、閉じた曲線は 3 点以上が必要です。".into(),
        );
    }
    let z = planar_z(&points)?;
    Ok(OffsetInput::Polyline { points, closed, z })
}

/// Checks the points are finite and lie in one plane parallel to XY; returns that Z.
fn planar_z(points: &[Point3]) -> R<f64> {
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return Err("曲線の座標が有限ではありません。".into());
    }
    let z = points[0][2];
    if points.iter().any(|p| (p[2] - z).abs() > PLANE_EPS) {
        return Err("XYに平行な平面内の曲線だけに対応しています。".into());
    }
    Ok(z)
}

/// True when an input edge is within `cavalier_contours`' coordinate-wise positional epsilon.
fn has_degenerate_segment(points: &[Point3], closed: bool) -> bool {
    let n = points.len();
    let segments = if closed { n } else { n.saturating_sub(1) };
    (0..segments).any(|i| {
        let a = points[i];
        let b = points[(i + 1) % n];
        (a[0] - b[0]).abs() < POS_EQUAL_EPS && (a[1] - b[1]).abs() < POS_EQUAL_EPS
    })
}

/// Chooses the positional epsilon for one polyline offset.
///
/// `cavalier_contours` calls two adjacent offset lines collinear when `|v x u| < pos_equal_eps`
/// (an absolute area comparison), but its collinear join branch (`line_line_join` ->
/// `parametric_from_point`) debug-asserts that the shared endpoint is within the same value as a
/// distance. Finely sampled curves have short segments, so a real corner reaches the area threshold
/// long before the distance one. Using at most half of the smallest corner cross product that
/// `cavalier_contours` itself intersects keeps every real corner on its true intersection path,
/// which also avoids the silent release-mode mis-trim of that branch.
///
/// Corners it treats as degenerate (a turn at its `Real::fuzzy_epsilon`) never reach the line join
/// and are ignored here. If the corner cross product is no larger than the round-off carried by the
/// offset coordinates, no epsilon can separate the corner from parallel, so the input is rejected.
fn offset_pos_equal_eps(points: &[Point3], closed: bool, max_offset: f64) -> R<f64> {
    let n = points.len();
    // Joins are between neighbouring edges; an open polyline has no join across its ends.
    let joins = if closed { n } else { n.saturating_sub(2) };
    if joins == 0 {
        return Ok(POS_EQUAL_EPS);
    }
    let mut min_cross = f64::INFINITY;
    let mut max_edge = 0_f64;
    for i in 0..joins {
        let a = points[i];
        let b = points[(i + 1) % n];
        let c = points[(i + 2) % n];
        let v = [b[0] - a[0], b[1] - a[1]];
        let u = [c[0] - b[0], c[1] - b[1]];
        let v_len = v[0].hypot(v[1]);
        let u_len = u[0].hypot(u[1]);
        max_edge = max_edge.max(v_len).max(u_len);
        let cross = (v[0] * u[1] - v[1] * u[0]).abs();
        // Half the dependency's degeneracy threshold leaves room for its own rounding to classify
        // the same turn as degenerate and bypass the line join.
        if cross <= 0.5 * DEGENERATE_TURN_EPS * v_len * u_len {
            continue;
        }
        min_cross = min_cross.min(cross);
    }
    if !min_cross.is_finite() {
        return Ok(POS_EQUAL_EPS);
    }
    let eps = (0.5 * min_cross).min(POS_EQUAL_EPS);
    let magnitude = points
        .iter()
        .flat_map(|p| &p[..2])
        .fold(max_offset, |m, x| m.max(x.abs()));
    // Each coordinate of an offset point is rounded within eps_machine * magnitude, so the cross
    // product of two adjacent offset edges carries about this much absolute error.
    let round_off = CROSS_ROUNDING_FACTOR * f64::EPSILON * magnitude * max_edge;
    if min_cross - round_off <= eps {
        return Err(
            "入力の隣接線分の角度が座標の丸め誤差に対して小さすぎるため、2D オフセットを安定して計算できません。曲線を簡略化するか、原点に近い座標で指定してください。"
                .into(),
        );
    }
    Ok(eps)
}

fn offset_polyline(
    points: &[Point3],
    closed: bool,
    z: f64,
    distance: f64,
    count: usize,
    cancel: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    let mut source = if closed {
        Polyline::new_closed()
    } else {
        Polyline::new()
    };
    for p in points {
        source.add(p[0], p[1], 0.);
    }
    let options = PlineOffsetOptions {
        handle_self_intersects: true,
        pos_equal_eps: offset_pos_equal_eps(points, closed, distance.abs() * count as f64)?,
        offset_dist_eps: OFFSET_DIST_EPS,
        ..Default::default()
    };
    let mut out = Vec::new();
    let mut total = 0usize;
    for k in 1..=count {
        cancelled(cancel)?;
        let offset = distance * k as f64;
        if !offset.is_finite() {
            return Err("オフセット距離は有限で、十分に小さい値にしてください。".into());
        }
        for pline in source.parallel_offset_opt(offset, &options) {
            cancelled(cancel)?;
            let sampled = sample(&pline, z, cancel)?;
            total += sampled.len();
            if total > MAX_OUTPUT_POINTS {
                return Err("オフセット結果の点が多すぎます。数を減らしてください。".into());
            }
            if let Some(value) = to_curve(sampled, pline.is_closed())? {
                out.push(value);
            }
        }
    }
    Ok(out)
}

/// Discretizes exact non-circular geometry with a bounded chord-deviation tolerance.
fn sample_geometry(g: &CurveGeometry, cancel: &dyn Fn() -> bool) -> R<Vec<Point3>> {
    let breaks = g.breaks();
    let first = breaks.first().copied().unwrap_or(0.);
    let mut out = vec![g.point(first)?];
    for pair in breaks.windows(2) {
        cancelled(cancel)?;
        let (t0, t1) = (pair[0], pair[1]);
        if t1 <= t0 {
            continue;
        }
        let p0 = g.point(t0)?;
        let p1 = g.point(t1)?;
        let tm = 0.5 * (t0 + t1);
        let pm = g.point(tm)?;
        let extent = norm(sub(p1, p0))
            .max(norm(sub(pm, p0)))
            .max(norm(sub(pm, p1)));
        let tolerance = SAMPLE_TOLERANCE_ABS.max(SAMPLE_TOLERANCE_REL * extent);
        let limit = tolerance * SAMPLE_TOLERANCE_SAFETY;
        emit_span(g, t0, t1, p0, p1, limit, 0, &mut out, cancel)?;
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn emit_span(
    g: &CurveGeometry,
    t0: f64,
    t1: f64,
    p0: Point3,
    p1: Point3,
    tolerance: f64,
    depth: usize,
    out: &mut Vec<Point3>,
    cancel: &dyn Fn() -> bool,
) -> R<()> {
    cancelled(cancel)?;
    let tm = 0.5 * (t0 + t1);
    if !(tm > t0 && tm < t1) {
        out.push(p1);
        return Ok(());
    }
    let pm = g.point(tm)?;
    let ta = 0.5 * (t0 + tm);
    let tb = 0.5 * (tm + t1);
    let pa = if ta > t0 && ta < tm { g.point(ta)? } else { pm };
    let pb = if tb > tm && tb < t1 { g.point(tb)? } else { pm };
    let error = point_segment_distance(pm, p0, p1)
        .max(point_segment_distance(pa, p0, p1))
        .max(point_segment_distance(pb, p0, p1));
    if error <= tolerance {
        out.push(p1);
        return Ok(());
    }
    if depth >= MAX_SAMPLE_DEPTH {
        return Err("入力曲線を許容差内で近似できません。曲線を分割してください。".into());
    }
    if out.len() >= MAX_INPUT_POINTS {
        return Err("入力曲線の近似点が多すぎます。曲線を分割してください。".into());
    }
    emit_span(g, t0, tm, p0, pm, tolerance, depth + 1, out, cancel)?;
    emit_span(g, tm, t1, pm, p1, tolerance, depth + 1, out, cancel)
}

fn point_segment_distance(p: Point3, a: Point3, b: Point3) -> f64 {
    let ab = sub(b, a);
    let ap = sub(p, a);
    let len2 = dot(ab, ab);
    if len2 <= 0. {
        return norm(ap);
    }
    let t = (dot(ap, ab) / len2).clamp(0., 1.);
    norm(sub(p, add(a, scale(ab, t))))
}

/// Exact analytic offset for a recognized XY circular arc or full circle.
fn offset_circular(
    arc: &CircularArc,
    z: f64,
    distance: f64,
    count: usize,
    cancel: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    let full_circle = arc.sweep.abs() == TAU;
    let sweep = arc.sweep.abs();
    let orientation = if arc.sweep * arc.normal[2] > 0. {
        1.
    } else {
        -1.
    };
    let dx = arc.start[0] - arc.center[0];
    let dy = arc.start[1] - arc.center[1];
    let radial = dx.hypot(dy);
    if !radial.is_finite() || radial <= 0. {
        return Err("円弧の開始方向が定義できません。".into());
    }
    let u0 = [dx / radial, dy / radial, 0.];
    // Unit tangent direction for increasing sweep about the traversal orientation.
    let w0 = [-orientation * u0[1], orientation * u0[0], 0.];
    let center = [arc.center[0], arc.center[1], z];
    let steps = if full_circle {
        360
    } else {
        ((sweep / ARC_STEP).ceil() as usize).max(1)
    };
    let collapse_eps = arc.radius * COLLAPSE_RADIUS_REL;
    let mut out = Vec::new();
    let mut total = 0usize;
    for k in 1..=count {
        cancelled(cancel)?;
        let offset = distance * k as f64;
        let signed_radius = arc.radius - orientation * offset;
        if full_circle {
            if signed_radius <= collapse_eps {
                continue;
            }
        } else if signed_radius.abs() <= collapse_eps {
            continue;
        }
        if signed_radius.abs() < MIN_INPUT_SIZE {
            return Err(format!(
                "オフセット結果の円半径が小さすぎます（1e-5 以上必要です。半径 {}）。",
                signed_radius.abs()
            ));
        }
        let x_out = scale(u0, signed_radius);
        let y_out = scale(w0, signed_radius);
        if !x_out.iter().chain(y_out.iter()).all(|x| x.is_finite()) {
            return Err("オフセット結果の座標が有限ではありません。".into());
        }
        let geometry = CurveGeometry::arc(center, x_out, y_out, 0., sweep)?;
        let npoints = if full_circle { steps } else { steps + 1 };
        total = total.saturating_add(npoints);
        if total > MAX_OUTPUT_POINTS {
            return Err("オフセット結果の点が多すぎます。数を減らしてください。".into());
        }
        let mut points = Vec::with_capacity(npoints);
        for j in 0..npoints {
            let angle = if full_circle {
                TAU * j as f64 / steps as f64
            } else {
                sweep * j as f64 / steps as f64
            };
            let (sin, cos) = angle.sin_cos();
            let p = add(center, add(scale(x_out, cos), scale(y_out, sin)));
            points.push([p[0], p[1], z]);
        }
        out.push(Value::Curve(Arc::new(Curve {
            points,
            closed: full_circle,
            geometry: Some(geometry),
        })));
    }
    Ok(out)
}

#[derive(Clone, Debug)]
struct CircularArc {
    center: Point3,
    normal: Point3,
    radius: f64,
    start: Point3,
    /// Signed sweep about `normal` in the active traversal direction of `CurveGeometry`.
    sweep: f64,
}

fn is_xy_planar_circle(arc: &CircularArc) -> bool {
    let n = arc.normal;
    n[0].abs() <= PLANE_EPS
        && n[1].abs() <= PLANE_EPS
        && n[2].abs() > 0.
        && (arc.start[2] - arc.center[2]).abs() <= PLANE_EPS
        && arc.radius.is_finite()
        && arc.radius > 0.
}

/// Recognizes a clamped quadratic rational Bezier spline whose exact locus is one circle.
/// Adapted from the snap adapter's coefficient-by-coefficient homogeneous circle test.
fn recognize_circular_arc(curve: &CurveGeometry) -> Option<CircularArc> {
    let n = curve.as_nurbs()?;
    if n.degree() != 2 || n.periodic() {
        return None;
    }
    let controls = n.control_points();
    let weights = n.weights();
    let knots = n.knots();
    let count = controls.len();
    if !(3..=33).contains(&count)
        || count.is_multiple_of(2)
        || knots.len() != count + 3
        || knots[0..3].iter().any(|k| *k != knots[2])
        || knots[count..].iter().any(|k| *k != knots[count])
    {
        return None;
    }
    let mut best = None;
    let mut longest = 0.;
    for i in (2..count).step_by(2) {
        if knots[i + 1] <= knots[i] || (i > 2 && knots[i - 1] != knots[i]) {
            return None;
        }
        let lo = knots[i];
        let hi = knots[i + 1];
        let a = n.point(lo).ok()?;
        let b = n.point(lo + (hi - lo) * 0.5).ok()?;
        let c = n.point(hi).ok()?;
        let size = norm(sub(c, a));
        if size > longest
            && let Some(circle) = circumcircle(a, b, c)
        {
            best = Some(circle);
            longest = size;
        }
    }
    let (center, normal, radius) = best?;
    let magnitude = controls
        .iter()
        .flat_map(|p| p.iter())
        .map(|x| x.abs())
        .fold(radius, f64::max);
    let roundoff = 128. * f64::EPSILON * magnitude / radius;
    if !roundoff.is_finite() || roundoff > 1e-8 {
        return None;
    }
    let eps = (roundoff * 8.).max(1e-11);
    let mut q = Vec::with_capacity(count);
    for (&point, &weight) in controls.iter().zip(&weights) {
        let r = scale(sub(point, center), 1. / radius);
        if !weight.is_finite() || weight <= 0. || dot(r, normal).abs() > eps * norm(r).max(1.) {
            return None;
        }
        q.push(scale(r, weight));
    }
    for i in (0..count - 2).step_by(2) {
        let f = |a: usize, b: usize| dot(q[i + a], q[i + b]) - weights[i + a] * weights[i + b];
        let coeff = [
            f(0, 0),
            f(0, 1),
            (f(0, 2) + 2. * f(1, 1)) / 3.,
            f(1, 2),
            f(2, 2),
        ];
        let w = weights[i..i + 3].iter().copied().fold(0., f64::max);
        if coeff
            .iter()
            .any(|v| !v.is_finite() || v.abs() > eps * w * w)
        {
            return None;
        }
    }
    let radial = |t| -> Option<Point3> { unit(sub(curve.point(t).ok()?, center)).ok() };
    let start_direction = radial(0.)?;
    let mut previous = start_direction;
    let mut sweep: f64 = 0.;
    let breaks = curve.breaks();
    for pair in breaks.windows(2) {
        for t in [pair[0] + (pair[1] - pair[0]) * 0.5, pair[1]] {
            let next = radial(t)?;
            let angle = dot(normal, cross(previous, next)).atan2(dot(previous, next));
            if angle.abs() > eps {
                if sweep != 0. && angle.signum() != sweep.signum() {
                    return None;
                }
                sweep += angle;
            }
            previous = next;
        }
    }
    if sweep.abs() <= eps || sweep.abs() > TAU + eps * 8. {
        return None;
    }
    if (sweep.abs() - TAU).abs() <= eps * 8. {
        sweep = sweep.signum() * TAU;
    }
    Some(CircularArc {
        center,
        normal,
        radius,
        start: curve.point(0.).ok()?,
        sweep,
    })
}

fn circumcircle(a: Point3, b: Point3, c: Point3) -> Option<(Point3, Point3, f64)> {
    let size = norm(sub(b, a)).max(norm(sub(c, a)));
    if size <= 0. || !size.is_finite() {
        return None;
    }
    let u = scale(sub(b, a), 1. / size);
    let v = scale(sub(c, a), 1. / size);
    let n = cross(u, v);
    let n2 = dot(n, n);
    if n2 < 1e-12 || !n2.is_finite() {
        return None;
    }
    let offset = scale(
        add(scale(cross(v, n), dot(u, u)), scale(cross(n, u), dot(v, v))),
        size / (2. * n2),
    );
    let center = add(a, offset);
    let radius = norm(offset);
    if !radius.is_finite() || radius <= 0. || !center.iter().all(|x| x.is_finite()) {
        return None;
    }
    Some((center, unit(n).ok()?, radius))
}

/// Turns one offset polyline into sampled points. Arc segments (bulge) are sampled; the closing
/// vertex of a closed loop is not repeated.
fn sample(pline: &Polyline<f64>, z: f64, cancel: &dyn Fn() -> bool) -> R<Vec<[f64; 3]>> {
    let n = pline.vertex_count();
    let mut out = Vec::with_capacity(n);
    if n == 0 {
        return Ok(out);
    }
    let segments = if pline.is_closed() { n } else { n - 1 };
    for i in 0..segments {
        cancelled(cancel)?;
        let a = pline.at(i);
        let b = pline.at((i + 1) % n);
        out.push([a.x, a.y, z]);
        if a.bulge.abs() <= LINE_BULGE {
            continue;
        }
        arc_points(a.x, a.y, b.x, b.y, a.bulge, z, &mut out);
        if out.len() > MAX_OUTPUT_POINTS {
            return Err("オフセット結果の点が多すぎます。数を減らしてください。".into());
        }
    }
    if !pline.is_closed() {
        let last = pline.at(n - 1);
        out.push([last.x, last.y, z]);
    }
    Ok(out)
}

/// Appends the interior points of the arc from (ax, ay) to (bx, by) with the given bulge
/// (tan of a quarter of the sweep; positive is counter-clockwise). The end point is not added.
fn arc_points(ax: f64, ay: f64, bx: f64, by: f64, bulge: f64, z: f64, out: &mut Vec<[f64; 3]>) {
    let (dx, dy) = (bx - ax, by - ay);
    let chord = dx.hypot(dy);
    if chord == 0. {
        return;
    }
    let sweep = 4. * bulge.atan();
    // Signed distance from the chord midpoint to the centre, along the left normal.
    let shift = chord * (1. - bulge * bulge) / (4. * bulge);
    let (mx, my) = ((ax + bx) / 2., (ay + by) / 2.);
    let (cx, cy) = (mx - dy / chord * shift, my + dx / chord * shift);
    let radius = (ax - cx).hypot(ay - cy);
    let start = (ay - cy).atan2(ax - cx);
    let steps = ((sweep.abs() / ARC_STEP).ceil() as usize).max(1);
    for k in 1..steps {
        let angle = start + sweep * k as f64 / steps as f64;
        out.push([cx + radius * angle.cos(), cy + radius * angle.sin(), z]);
    }
}

/// Drops consecutive duplicate points and builds an exact polyline geometry for the sample.
/// Returns None when fewer than two distinct points (or three, for a loop) remain.
fn to_curve(mut points: Vec<[f64; 3]>, closed: bool) -> R<Option<Value>> {
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    if points.iter().flatten().any(|x| !x.is_finite()) {
        return Err("オフセット結果の座標が有限ではありません。".into());
    }
    let min = if closed { 3 } else { 2 };
    if points.len() < min {
        return Ok(None);
    }
    let controls = points.len() + usize::from(closed && points.first() != points.last());
    if controls > MAX_CONTROLS {
        return Err(format!(
            "オフセット結果の制御点が多すぎます（1 曲線あたり最大 {MAX_CONTROLS} 点）。間隔または枚数を減らしてください。"
        ));
    }
    let nurbs = NurbsCurve::polyline(points.clone(), closed)?;
    Ok(Some(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(CurveGeometry::nurbs(nurbs)),
    }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_points(n: usize) -> Vec<[f64; 3]> {
        (0..n).map(|i| [i as f64, 0., 0.]).collect()
    }

    #[test]
    fn to_curve_control_limit_boundaries_are_exact_and_clear() {
        let open_ok = to_curve(line_points(MAX_CONTROLS), false).unwrap().unwrap();
        let curve = match open_ok {
            Value::Curve(c) => c,
            _ => panic!("expected curve"),
        };
        assert_eq!(curve.points.len(), MAX_CONTROLS);
        assert_eq!(
            curve
                .geometry
                .as_ref()
                .unwrap()
                .as_nurbs()
                .unwrap()
                .control_points()
                .len(),
            MAX_CONTROLS
        );

        let err = to_curve(line_points(MAX_CONTROLS + 1), false).unwrap_err();
        assert!(err.contains("制御点が多すぎます"), "{err}");
        assert!(!err.contains("次数より多く"), "{err}");

        let closed_ok = to_curve(line_points(MAX_CONTROLS - 1), true)
            .unwrap()
            .unwrap();
        let Value::Curve(closed_curve) = closed_ok else {
            panic!("expected curve");
        };
        assert_eq!(
            closed_curve
                .geometry
                .as_ref()
                .unwrap()
                .as_nurbs()
                .unwrap()
                .control_points()
                .len(),
            MAX_CONTROLS
        );

        let err = to_curve(line_points(MAX_CONTROLS), true).unwrap_err();
        assert!(err.contains("制御点が多すぎます"), "{err}");
        assert!(!err.contains("次数より多く"), "{err}");
    }

    #[test]
    fn uniform_reports_control_limit_separately_from_degree() {
        let err = NurbsCurve::uniform(line_points(MAX_CONTROLS + 1), 1, false).unwrap_err();
        assert!(err.contains("制御点数が多すぎます"), "{err}");
        assert!(!err.contains("次数より多く"), "{err}");
        assert!(NurbsCurve::uniform(line_points(MAX_CONTROLS), 1, false).is_ok());
        let err = NurbsCurve::uniform(line_points(MAX_CONTROLS), 1, true).unwrap_err();
        assert!(err.contains("制御点数が多すぎます"), "{err}");
        assert!(NurbsCurve::uniform(line_points(3), 0, false).is_err());
        let err = NurbsCurve::uniform(line_points(2), 2, false).unwrap_err();
        assert!(err.contains("次数より多く"), "{err}");
    }

    #[test]
    fn sampled_nurbs_geometry_respects_chord_tolerance_and_polyline_vertices() {
        let curve = CurveGeometry::nurbs(
            NurbsCurve::uniform(vec![[0., 0., 0.], [5., 10., 0.], [10., 0., 0.]], 2, false)
                .unwrap(),
        );
        let samples = sample_geometry(&curve, &|| false).unwrap();
        assert!(samples.len() >= 3);
        for i in 0..=2000 {
            let t = i as f64 / 2000.;
            let p = curve.point(t).unwrap();
            let best = samples
                .windows(2)
                .map(|pair| point_segment_distance(p, pair[0], pair[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(
                best <= SAMPLE_TOLERANCE_ABS,
                "sample {i} deviates by {best} (> {SAMPLE_TOLERANCE_ABS})"
            );
        }

        let vertices = [[0., 0., 0.], [3., 4., 0.], [10., 10., 0.]];
        let polyline =
            CurveGeometry::nurbs(NurbsCurve::polyline(vertices.to_vec(), false).unwrap());
        let sampled = sample_geometry(&polyline, &|| false).unwrap();
        assert_eq!(sampled.len(), vertices.len());
        for (actual, expected) in sampled.iter().zip(vertices) {
            assert!(
                norm(sub(*actual, expected)) <= 1e-12,
                "{actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn offset_epsilon_drops_below_fine_corner_cross_products_and_rejects_round_off() {
        // A corner whose cross product is exactly the default positional epsilon.
        let corner = [[0., 0., 0.], [10., 0., 0.], [20., 1e-6, 0.]];
        let eps = offset_pos_equal_eps(&corner, false, 1.).unwrap();
        let cross = 10. * 1e-6;
        assert!(eps < cross, "{eps} !< {cross}");
        assert!(eps < POS_EQUAL_EPS, "{eps}");

        // The same corner far from the origin is buried in the round-off of the offset coordinates.
        let far = [[1e12, 0., 0.], [1e12 + 10., 0., 0.], [1e12 + 20., 1e-6, 0.]];
        let err = offset_pos_equal_eps(&far, false, 1.).unwrap_err();
        assert!(err.contains("丸め誤差"), "{err}");
    }

    #[test]
    fn degenerate_segment_threshold_matches_positional_epsilon() {
        // Both coordinates must be strictly below the positional epsilon: the predicate is an AND,
        // so a segment that is short in x but not in y (or exactly at the epsilon in either axis)
        // is still a real segment.
        assert!(has_degenerate_segment(
            &[[0., 0., 0.], [POS_EQUAL_EPS * 0.5, 0., 0.]],
            false
        ));
        assert!(has_degenerate_segment(
            &[[0., 0., 0.], [0., POS_EQUAL_EPS * 0.5, 0.]],
            false
        ));
        assert!(!has_degenerate_segment(
            &[[0., 0., 0.], [POS_EQUAL_EPS, POS_EQUAL_EPS * 0.5, 0.]],
            false
        ));
        assert!(!has_degenerate_segment(
            &[[0., 0., 0.], [POS_EQUAL_EPS * 0.5, POS_EQUAL_EPS, 0.]],
            false
        ));
        assert!(!has_degenerate_segment(
            &[[0., 0., 0.], [POS_EQUAL_EPS, 0., 0.]],
            false
        ));
        assert!(has_degenerate_segment(
            &[
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [POS_EQUAL_EPS * 0.5, 0., 0.]
            ],
            true
        ));
    }
}
