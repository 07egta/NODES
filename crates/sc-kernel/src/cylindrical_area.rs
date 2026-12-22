//! Exact area for bodies whose faces are planes or proven axial-extrusion cylinders.
//!
//! A general NURBS face is not certified. The only curved face admitted here is a rational
//! B-spline patch whose control net proves, without sampling, that it is a straight axial
//! extrusion of one circular arc: degree 2 in `u` with clamped knots, degree 1 in `v` with
//! exactly two control rows, every `u` row the same row translated along one vector, and every
//! Bﾃｩzier span of that row satisfying the circle equation over its whole span (a Bernstein
//! residual proof) with a consistent, monotone turn. That is exactly a right circular cylinder
//! patch, `S(u, v) = C(u) + vﾂｷt` for one arc `C`.
//!
//! The live trim loops are then read in the unrolled `(rﾂｷﾎｸ, z)` domain, where the cylinder's
//! surface area is the ordinary plane area: circular trims at one axial station become straight
//! lines, rulings along the axis become straight lines. Anything else (cones, spheres, NURBS
//! carriers that fail the proof, oblique trims that unroll to curves, periodic trims that cannot
//! be cut at a proven seam) declines, and the caller keeps its measured area.
use crate::body::from_p3;
use crate::{Body, guard};
use solidcraft_geom::{Loop2, Plane, Seg2, Vec2, Vec3};
use truck_modeling as mt;

/// Work budget for reading every face of a candidate exact area. Exhausting it declines.
const AREA_WORK: usize = 4_000_000;
/// Native face, edge, loop and segment limits one certified area may read.
const AREA_MAX_FACES: usize = 512;
const AREA_MAX_EDGES: usize = 200_000;
const AREA_MAX_LOOPS: usize = 16_384;
const AREA_MAX_SEGMENTS: usize = 400_000;
const TAU: f64 = std::f64::consts::TAU;

fn charge(work: &mut usize, n: usize) -> Option<()> {
    *work = work.checked_sub(n)?;
    Some(())
}

/// A proven right circular cylinder patch: the circle of its `u = 0` row, the signed sweep the
/// `u` parameter covers, and the frame used to read trim angles.
#[derive(Clone, Copy)]
struct Chart {
    center: Vec3,
    axis: Vec3,
    e1: Vec3,
    e2: Vec3,
    radius: f64,
    /// Angle of the curve's `u = 0` point.
    theta: f64,
    /// Signed turn from `u = 0` to `u = 1`, magnitude in `(0, 2ﾏ]`.
    sweep: f64,
    /// Sign of `sweep`.
    dir: f64,
    /// Axial length of the extrusion.
    height: f64,
}

impl Chart {
    fn width(&self) -> f64 {
        self.radius * self.sweep.abs()
    }
    fn axial(&self, p: Vec3) -> f64 {
        (p - self.center).dot(self.axis)
    }
    fn angle(&self, p: Vec3) -> f64 {
        let d = p - self.center;
        d.dot(self.e2).atan2(d.dot(self.e1))
    }
    fn radial_error(&self, p: Vec3) -> f64 {
        let d = p - self.center;
        (d - self.axis * d.dot(self.axis)).len() - self.radius
    }
    fn plane_at(&self, z: f64) -> Plane {
        Plane { origin: self.center + self.axis * z, x: self.e1, y: self.e2 }
    }
    /// The unrolled `x` of `angle`, in `[0, width]`; `snap` puts a rounding-sized distance at
    /// either seam onto the seam itself.
    fn unrolled_angle(&self, angle: f64, snap: f64) -> f64 {
        let limit = self.sweep.abs();
        let angular = snap / self.radius.max(f64::MIN_POSITIVE);
        let d = self.dir * (angle - self.theta);
        let t = if d >= -angular && d <= limit + angular { d.clamp(0.0, limit) } else { d.rem_euclid(TAU) };
        let x = self.radius * t;
        if x <= snap {
            0.0
        } else if (self.width() - x).abs() <= snap {
            self.width()
        } else {
            x
        }
    }
    fn unrolled_x(&self, p: Vec3, snap: f64) -> f64 {
        self.unrolled_angle(self.angle(p), snap)
    }
}

/// Exact area of a body whose faces are each a plane with a certified line/arc outline, or a
/// proven axial-extrusion cylinder patch whose trims unroll to straight lines. `None` for any
/// other surface, trim, topology or work condition: the caller keeps its measured area.
pub fn certified_area(body: &Body, stop: &dyn Fn() -> bool) -> Option<f64> {
    if body.is_mesh() {
        return None;
    }
    guard("certified cylinder area", || {
        let size = body.size();
        if !(size.is_finite() && size > 0.0) || stop() {
            return Ok(None);
        }
        let mut faces = 0usize;
        let mut any_curved = false;
        for face in body.solid.face_iter() {
            faces += 1;
            if faces > AREA_MAX_FACES || stop() {
                return Ok(None);
            }
            match face.surface() {
                mt::Surface::Plane(_) => {}
                mt::Surface::NurbsSurface(_) => any_curved = true,
                _ => return Ok(None),
            }
        }
        if faces == 0 {
            return Ok(None);
        }
        if !any_curved {
            return Ok(body.certified_planar_area(stop));
        }

        let mut work = AREA_WORK;
        let mut total = 0.0;
        let mut planar = Vec::new();
        let mut edges = 0usize;
        let mut loops = 0usize;
        let mut segments = 0usize;
        for face in body.solid.face_iter() {
            if stop() {
                return Ok(None);
            }
            match face.surface() {
                mt::Surface::Plane(_) => planar.push(face.clone()),
                mt::Surface::NurbsSurface(patch) => {
                    let Some(chart) = recognize(&patch, size) else {
                        return Ok(None);
                    };
                    let Some(area) = face_area(face, &chart, size, &mut work, &mut edges, &mut loops, &mut segments, stop, None) else {
                        return Ok(None);
                    };
                    total += area;
                    if !total.is_finite() {
                        return Ok(None);
                    }
                }
                _ => return Ok(None),
            }
        }
        if !planar.is_empty() {
            let sheet = crate::surfaces::surface_body(planar);
            let Some(area) = sheet.certified_planar_area(stop) else {
                return Ok(None);
            };
            total += area;
        }
        Ok((total.is_finite() && total >= 0.0).then_some(total))
    })
    .ok()
    .flatten()
}

/// Prove that a rational patch is a straight extrusion of one circular arc.
fn recognize(patch: &mt::NurbsSurface<mt::Vector4>, size: f64) -> Option<Chart> {
    let vk: &[f64] = patch.vknot_vec();
    let uk: &[f64] = patch.uknot_vec();
    let rows = patch.control_points();
    if vk != [0.0, 0.0, 1.0, 1.0] || rows.len() < 3 || rows.iter().any(|r| r.len() != 2) {
        return None;
    }
    if uk.len() != rows.len() + 3 {
        return None;
    }
    // Degree 2 in u, clamped at both ends.
    let n = uk.len();
    if uk[0] != uk[1] || uk[1] != uk[2] || uk[n - 3] != uk[n - 2] || uk[n - 2] != uk[n - 1] || uk[0] != 0.0 || uk[n - 1] != 1.0 {
        return None;
    }
    if uk.iter().any(|k| !k.is_finite()) || uk.windows(2).any(|w| w[1] < w[0]) {
        return None;
    }
    // A break in the u domain would be two pieces, not one arc.
    for i in 1..n - 3 {
        if uk[i] == uk[i + 1] && uk[i + 1] == uk[i + 2] {
            return None;
        }
    }

    let scale = size + rows.iter().flatten().map(|h| h.x.abs().max(h.y.abs()).max(h.z.abs()).max(h.w.abs())).fold(0.0, f64::max);
    let tol = (scale * f64::EPSILON * 8192.0).max(1e-12);
    let dehom = |h: &mt::Vector4| -> Option<Vec3> {
        if h.w > 0.0 && [h.x, h.y, h.z, h.w].iter().all(|v| v.is_finite()) { Some(Vec3::new(h.x / h.w, h.y / h.w, h.z / h.w)) } else { None }
    };

    // Every u row must be the same row translated by one vector, with the same weights.
    let mut translation: Option<Vec3> = None;
    for row in rows {
        let (a, b) = (&row[0], &row[1]);
        if (a.w - b.w).abs() > tol * a.w.abs().max(b.w.abs()).max(1.0) {
            return None;
        }
        let (p, q) = (dehom(a)?, dehom(b)?);
        let t = q - p;
        match translation {
            None => translation = Some(t),
            Some(want) if (t - want).len() > tol => return None,
            Some(_) => {}
        }
    }
    let t = translation?;
    let height = t.len();
    if !(height.is_finite() && height > tol) {
        return None;
    }
    let axis = t / height;

    // The u curve of the first row: one arc of one circle in a plane normal to the axis.
    let control: Vec<mt::Vector4> = rows.iter().map(|r| r[0]).collect();
    let points: Vec<Vec3> = control.iter().map(dehom).collect::<Option<_>>()?;
    // Work in a local chart before taking weighted sums and fitting the center.
    // A translation does not change the proof, but a large world origin would
    // otherwise contribute rounding error to the rational midpoint.
    let anchor = points[0];
    if points.iter().any(|p| (*p - anchor).dot(axis).abs() > tol) {
        return None;
    }
    let frame = Plane::from_normal(Vec3::ZERO, axis)?;
    let flat = |p: Vec3| {
        let local = p - anchor;
        Vec2::new(local.dot(frame.x), local.dot(frame.y))
    };
    let curve = mt::BSplineCurve::new(mt::KnotVec::from(uk.to_vec()), control);
    let spans = curve.bezier_decomposition();
    if spans.is_empty() || spans.len() > 256 {
        return None;
    }
    let mut pieces = Vec::with_capacity(spans.len());
    for span in &spans {
        let c = span.control_points();
        let [c0, c1, c2] = c.as_slice() else { return None };
        if !(c0.w > 0.0 && c1.w > 0.0 && c2.w > 0.0) {
            return None;
        }
        let (p0, p1, p2) = (dehom(c0)?, dehom(c1)?, dehom(c2)?);
        if [p0, p1, p2].iter().any(|p| (*p - anchor).dot(axis).abs() > tol) {
            return None;
        }
        pieces.push((flat(p0), flat(p1), flat(p2), [c0.w, c1.w, c2.w]));
    }

    // The circle comes from the span with the widest chord, using its exact midpoint.
    let widest = pieces.iter().enumerate().max_by(|a, b| a.1.0.dist(a.1.2).total_cmp(&b.1.0.dist(b.1.2)))?.0;
    let (q0, q1, q2, w) = pieces[widest];
    if q0.dist(q2) <= tol {
        return None;
    }
    let den = w[0] + 2.0 * w[1] + w[2];
    if !(den > 0.0) {
        return None;
    }
    let mid = (q0 * w[0] + q1 * (2.0 * w[1]) + q2 * w[2]) / den;
    // Every proposed center goes through the same proof for the entire curve.
    let validate = |(center, radius): (Vec2, f64)| {
        let theta = (pieces[0].0 - center).angle();
        // Every span must satisfy the circle equation over its whole parameter range, and turn the
        // same way, so the chart's angle is monotone and the unrolling does not fold.
        let mut total_sweep = 0.0;
        let mut direction: Option<bool> = None;
        let mut previous_end: Option<Vec2> = None;
        for &(p0, p1, p2, w) in &pieces {
            if let Some(prev) = previous_end
                && prev.dist(p0) > tol
            {
                return None;
            }
            previous_end = Some(p2);
            let (a, b) = circle_polynomials(p0, p1, p2, w, center);
            circle_residual(&a, &b, &w, radius)?;
            let positive = turning_sign(&a, &b)?;
            match direction {
                None => direction = Some(positive),
                Some(want) if want != positive => return None,
                Some(_) => {}
            }
            let (from, to) = ((p0 - center).angle(), (p2 - center).angle());
            let sweep = if positive {
                let d = angle_delta(from, to);
                if d <= 0.0 { return None } else { d }
            } else {
                let d = angle_delta(to, from);
                if d <= 0.0 { return None } else { -d }
            };
            total_sweep += sweep;
        }
        let angular_tol = tol / radius.max(tol);
        if total_sweep.abs() <= angular_tol || total_sweep.abs() > TAU + angular_tol {
            return None;
        }
        Some((center, radius, theta, total_sweep))
    };
    let primary = circumcenter(q0, mid, q2, tol).and_then(validate);
    let (center, radius, theta, total_sweep) = primary.or_else(|| {
        // Our own half-turn representation (two rational quadratic spans)
        // has dyadic weights and antipodal endpoints. Its endpoint-based
        // candidate avoids a second rounded midpoint. We do not infer a circle
        // from weights: the unchanged residual and turn proof must still pass.
        let [left, right] = pieces.as_slice() else { return None };
        let end_weight = left.3[0];
        let half = end_weight * 0.5;
        if half <= 0.0 || left.3 != [end_weight, half, half] || right.3 != [half, half, end_weight] {
            return None;
        }
        let chord = right.2 - left.0;
        let radius = chord.len() * 0.5;
        if !radius.is_finite() || radius <= tol {
            return None;
        }
        validate((left.0 + chord * 0.5, radius))
    })?;
    let center3d = anchor + frame.x * center.x + frame.y * center.y;
    Some(Chart { center: center3d, axis, e1: frame.x, e2: frame.y, radius, theta, sweep: total_sweep, dir: total_sweep.signum(), height })
}

/// The homogeneous numerator coefficients of a span relative to `center`, and its weights.
fn circle_polynomials(p0: Vec2, p1: Vec2, p2: Vec2, w: [f64; 3], center: Vec2) -> ([f64; 3], [f64; 3]) {
    let a = [w[0] * (p0.x - center.x), w[1] * (p1.x - center.x), w[2] * (p2.x - center.x)];
    let b = [w[0] * (p0.y - center.y), w[1] * (p1.y - center.y), w[2] * (p2.y - center.y)];
    (a, b)
}

/// Prove `A(t)ﾂｲ + B(t)ﾂｲ = rﾂｲﾂｷW(t)ﾂｲ` for all `t`, where the curve is `A/W, B/W` and `W` is the
/// span's weight polynomial. Bernstein coefficients bound the whole polynomial; no sample is
/// used, so a control point even a few ulps off the circle is refused.
fn circle_residual(a: &[f64], b: &[f64], w: &[f64], radius: f64) -> Option<()> {
    let aa = bezier_product(a, a)?;
    let bb = bezier_product(b, b)?;
    let rw: Vec<f64> = w.iter().map(|v| radius * v).collect();
    let rr = bezier_product(&rw, &rw)?;
    let residual: Vec<f64> = aa.iter().zip(&bb).zip(&rr).map(|((x, y), z)| x + y - z).collect();
    let scale = max_abs(&aa) + max_abs(&bb) + max_abs(&rr);
    if !scale.is_finite() {
        return None;
    }
    let error = scale * f64::EPSILON * 512.0 * (residual.len() * residual.len()) as f64;
    residual.iter().all(|v| v.abs() <= error).then_some(())
}

/// The sign of the span's angular derivative, proven over the whole span.
fn turning_sign(a: &[f64], b: &[f64]) -> Option<bool> {
    let da = bernstein_derivative(a);
    let db = bernstein_derivative(b);
    let ab = bezier_product(a, &db)?;
    let ba = bezier_product(b, &da)?;
    let turn: Vec<f64> = ab.iter().zip(&ba).map(|(x, y)| x - y).collect();
    let scale = max_abs(a) * max_abs(&db) + max_abs(b) * max_abs(&da);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let error = scale * f64::EPSILON * 512.0 * (turn.len() * turn.len()) as f64;
    let positive = turn.iter().all(|v| *v > error);
    let negative = turn.iter().all(|v| *v < -error);
    match (positive, negative) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

fn max_abs(v: &[f64]) -> f64 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// Product of two Bernstein-basis polynomials, in the Bernstein basis of the sum degree.
fn bezier_product(a: &[f64], b: &[f64]) -> Option<Vec<f64>> {
    let m = a.len().checked_sub(1)?;
    let n = b.len().checked_sub(1)?;
    let mut out = vec![0.0; m + n + 1];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            out[i + j] += x * y * binomial(m, i) * binomial(n, j) / binomial(m + n, i + j);
        }
    }
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn binomial(n: usize, k: usize) -> f64 {
    let mut value = 1.0;
    for i in 0..k {
        value = value * (n - i) as f64 / (i + 1) as f64;
    }
    value
}

fn bernstein_derivative(a: &[f64]) -> Vec<f64> {
    let degree = (a.len() - 1) as f64;
    a.windows(2).map(|w| degree * (w[1] - w[0])).collect()
}

/// Circumcenter of three finite planar points; `None` when they are too close to a line.
fn circumcenter(a: Vec2, b: Vec2, c: Vec2, tol: f64) -> Option<(Vec2, f64)> {
    let (u, v) = (b - a, c - a);
    let d = 2.0 * u.cross(v);
    let scale = u.len().max(v.len()).max(tol);
    if !d.is_finite() || d.abs() <= scale * scale * 1e-12 {
        return None;
    }
    let offset = Vec2::new((u.len2() * v.y - v.len2() * u.y) / d, (u.x * v.len2() - v.x * u.len2()) / d);
    let center = a + offset;
    let radius = offset.len();
    (center.is_finite() && radius.is_finite() && radius > tol).then_some((center, radius))
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let mut d = b - a;
    while d <= -std::f64::consts::PI {
        d += TAU;
    }
    while d > std::f64::consts::PI {
        d -= TAU;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(x: f64, y: f64, w: f64) -> mt::Vector4 {
        // `x, y` are the control point's Cartesian position; the curve stores `wﾂｷP`.
        mt::Vector4::new(x * w, y * w, 0.0, w)
    }

    /// A straight extrusion of one u-row of homogeneous controls, `10` long along Z.
    fn extruded(row: Vec<mt::Vector4>, knots: Vec<f64>) -> mt::NurbsSurface<mt::Vector4> {
        let controls = row.into_iter().map(|p| vec![p, mt::Vector4::new(p.x, p.y, p.z + p.w * 10.0, p.w)]).collect();
        mt::NurbsSurface::new(mt::BSplineSurface::new((mt::KnotVec::from(knots), mt::KnotVec::bezier_knot(1)), controls))
    }

    fn quarter(apex: Vec2, weight: f64) -> mt::NurbsSurface<mt::Vector4> {
        let row = vec![h(10.0, 0.0, 1.0), h(apex.x, apex.y, weight.max(0.0)), h(0.0, 10.0, 1.0)];
        extruded(row, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
    }

    #[test]
    fn a_quarter_circle_extrusion_is_a_cylinder_patch() {
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let chart = recognize(&quarter(Vec2::new(10.0, 10.0), c), 40.0).expect("a genuine arc");
        assert!((chart.radius - 10.0).abs() < 1e-9, "{}", chart.radius);
        assert!((chart.height - 10.0).abs() < 1e-9, "{}", chart.height);
        assert!((chart.sweep - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "{}", chart.sweep);
        assert!((chart.width() - 5.0 * std::f64::consts::PI).abs() < 1e-9);
    }

    #[test]
    fn a_bowed_control_point_is_not_a_circle() {
        let c = std::f64::consts::FRAC_1_SQRT_2;
        // The middle control sits 1e-7 off the true tangent intersection.
        assert!(recognize(&quarter(Vec2::new(10.0, 10.0 + 1e-7), c), 40.0).is_none());
    }

    #[test]
    fn a_near_circle_weight_is_not_standard() {
        let c = std::f64::consts::FRAC_1_SQRT_2;
        assert!(recognize(&quarter(Vec2::new(10.0, 10.0), c * (1.0 + 1e-6)), 40.0).is_none());
    }

    #[test]
    fn a_far_translated_noncircular_patch_is_still_not_certified() {
        let c = std::f64::consts::FRAC_1_SQRT_2;
        for patch in [quarter(Vec2::new(10.0, 10.0 + 1e-7), c), quarter(Vec2::new(10.0, 10.0), c * (1.0 + 1e-6))] {
            for sign in [-1.0, 1.0] {
                let rows = patch
                    .control_points()
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|v| mt::Vector4::new(v.x + sign * 65536.0 * v.w, v.y - sign * 32768.0 * v.w, v.z + sign * 16384.0 * v.w, v.w))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                let shifted = mt::NurbsSurface::new(mt::BSplineSurface::new(
                    (mt::KnotVec::from(patch.uknot_vec().to_vec()), mt::KnotVec::from(patch.vknot_vec().to_vec())),
                    rows,
                ));
                assert!(recognize(&shifted, 40.0).is_none(), "a displaced near-circle passed the proof");
            }
        }
    }

    #[test]
    fn dyadic_half_turn_weights_do_not_establish_a_circle() {
        for shift in [Vec2::ZERO, Vec2::new(65536., -32768.), Vec2::new(-65536., 32768.)] {
            let plane = |x, y, w| h(x + shift.x, y + shift.y, w);
            let row = vec![plane(5., 0., 1.), plane(5., 5., 0.5), plane(0., 5., 0.5), plane(-5., 5. + 1e-6, 0.5), plane(-5., 0., 1.)];
            let patch = extruded(row, vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.]);
            assert!(recognize(&patch, 40.).is_none(), "weights and diameter did not prove the bowed curve");
        }
    }

    #[test]
    fn a_corner_notch_inside_trim_snap_is_not_a_rectangle_for_the_centroid() {
        let chart = recognize(&quarter(Vec2::new(10.0, 10.0), std::f64::consts::FRAC_1_SQRT_2), 40.0).unwrap();
        let outline = |points: &[(f64, f64)]| Loop2::polygon(&points.iter().map(|&(x, y)| Vec2::new(x, y)).collect::<Vec<_>>());
        // Split both adjacent sides, including the run straddling the seam in the loop list.
        let rectangle = outline(&[(5.0, 1.0), (11.0, 1.0), (11.0, 3.0), (11.0, 6.0), (1.0, 6.0), (1.0, 1.0)]);
        assert!(rectangular_strip_centroid(&chart, &rectangle, 0.029, &|| false).is_some());
        let notch = outline(&[(1.0, 1.0), (11.0, 1.0), (11.0, 5.99), (10.99, 5.99), (10.99, 6.0), (1.0, 6.0)]);
        // The ordinary area path supports this simple stepped outline. Its first
        // moment cannot use the rectangular shortcut, even though the notch fits snap.
        let mut work = AREA_WORK;
        let area = crate::body::certified_loop_area(&[notch.clone()], &[notch.signed_area()], 0.00002, &mut work, &|| false)
            .expect("simple notch retains exact scalar area");
        assert!((area - 49.9999).abs() < 1e-9);
        assert!(rectangular_strip_centroid(&chart, &notch, 0.029, &|| false).is_none());
        let gapped = Loop2 {
            segs: vec![
                Seg2::Line { a: Vec2::new(1., 1.), b: Vec2::new(10.99, 1.) },
                Seg2::Line { a: Vec2::new(11., 1.01), b: Vec2::new(11., 6.) },
                Seg2::Line { a: Vec2::new(11., 6.), b: Vec2::new(1., 6.) },
                Seg2::Line { a: Vec2::new(1., 6.), b: Vec2::new(1., 1.) },
            ],
        };
        assert!(rectangular_strip_centroid(&chart, &gapped, 0.029, &|| false).is_none());
    }

    /// Rhino's full-turn cylinder patch: 9 poles, 12 knots, weights `1, c, 1, c, ...`.
    fn rhino_turn() -> mt::NurbsSurface<mt::Vector4> {
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let row = vec![
            h(10.0, 0.0, 1.0),
            h(10.0, 10.0, c),
            h(0.0, 10.0, 1.0),
            h(-10.0, 10.0, c),
            h(-10.0, 0.0, 1.0),
            h(-10.0, -10.0, c),
            h(0.0, -10.0, 1.0),
            h(10.0, -10.0, c),
            h(10.0, 0.0, 1.0),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0];
        extruded(row, knots)
    }

    #[test]
    fn a_full_turn_nurbs_patch_is_one_circle() {
        let chart = recognize(&rhino_turn(), 40.0).expect("a full turn");
        assert!((chart.radius - 10.0).abs() < 1e-9, "{}", chart.radius);
        assert!((chart.sweep.abs() - TAU).abs() < 1e-9, "{}", chart.sweep);
        assert!((chart.width() - TAU * 10.0).abs() < 1e-8);
    }

    #[test]
    fn a_seam_edge_full_turn_sheet_has_its_area() {
        let control: Vec<mt::Vector4> = rhino_turn().control_points().iter().map(|r| r[0]).collect();
        let knots = mt::KnotVec::from(vec![0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0]);
        let curve = mt::Curve::NurbsCurve(mt::NurbsCurve::new(mt::BSplineCurve::new(knots, control)));
        let start = mt::builder::vertex(mt::Point3::new(10.0, 0.0, 0.0));
        let end = mt::builder::vertex(mt::Point3::new(10.0, 0.0, 0.0));
        let edge = mt::Edge::new(&start, &end, curve);
        let wire = mt::Wire::from(vec![edge]);
        let shell = mt::builder::tsweep(&wire, mt::Vector3::new(0.0, 0.0, 10.0));
        let body = crate::surfaces::surface_body(shell.face_iter().cloned().collect());
        let area = body.certified_area(&|| false).expect("a full turn sheet");
        assert!((area - TAU * 100.0).abs() < 1e-7, "{area}");
        assert!(body.certified_cylindrical_strip_area_centroid(&|| false).is_none());
    }

    /// Diagnostic for #407: this measures the native trimmed wall, not the caps,
    /// a viewport mesh, or STEP's refit of the trim. Do not use the open body's
    /// volume or volume centroid.
    #[test]
    fn tilted_cylinder_wall_area_at_origin_and_translation() {
        use crate::FaceSurface;
        use solidcraft_geom::Plane;
        use std::f64::consts::PI;
        use truck_modeling::{BoundedCurve, ParametricCurve};

        let r = 5.0;
        let h = 6.0;
        let k = 0.5;
        let volume = PI * r * r * h;
        let expected = 2.0 * PI * r * h;
        let cut_plane = Plane::from_normal(Vec3::Z * h, Vec3::new(-k, 0.0, 1.0)).unwrap();
        let normal = cut_plane.normal();
        let stock = crate::cylinder(Vec3::ZERO, Vec3::Z, r, 10.0).unwrap();
        let trimmed = crate::ops::half_space(&stock, &cut_plane, false).unwrap().0.expect("fixture: lower portion missing");
        assert!(crate::boolean_checked::has_closed_native_shells(&trimmed), "fixture: half-space did not leave a closed cylinder");
        let fitted_volume = crate::measure_volume(&trimmed).unwrap();
        assert!((fitted_volume - volume).abs() < 1.0, "fixture: wrong closed part {fitted_volume} vs {volume}");

        let wall = |body: &Body, tilted: bool| {
            let mut caps = Vec::new();
            let mut tilted_index = None;
            for i in 0..body.face_count() {
                match crate::face_surface(body, i) {
                    Some(FaceSurface::Plane { normal: n, .. }) => {
                        caps.push(i);
                        if tilted && n.vec().dot(normal).abs() > 1.0 - 1e-9 {
                            assert!(tilted_index.replace(i).is_none(), "fixture: multiple tilted faces");
                        } else {
                            assert!(n.vec().dot(Vec3::Z).abs() > 1.0 - 1e-9, "fixture: unexpected plane");
                        }
                    }
                    Some(FaceSurface::Cylinder { axis, radius, .. }) => {
                        assert!(axis.vec().dot(Vec3::Z).abs() > 1.0 - 1e-9 && (radius - r).abs() < 1e-5, "fixture: wrong cylinder");
                    }
                    other => panic!("fixture: unexpected carrier {other:?}"),
                }
            }
            assert_eq!(caps.len(), 2, "fixture: wrong cap count");
            if tilted {
                let face = body.solid.face_iter().nth(tilted_index.expect("fixture: no tilted cap")).unwrap();
                let mut count = 0;
                let mut low = f64::INFINITY;
                let mut high = f64::NEG_INFINITY;
                for edge in face.absolute_boundaries().iter().flatten() {
                    let c = edge.oriented_curve();
                    let (lo, hi) = c.range_tuple();
                    for i in 0..=16 {
                        let p = c.subs(lo + (hi - lo) * f64::from(i) / 16.0);
                        assert!((p.x.hypot(p.y) - r).abs() < 1e-3, "fixture: cap curve is off the cylinder");
                        assert!((p.z - h - k * p.x).abs() < 1e-3, "fixture: cap curve is off the analytic plane");
                        low = low.min(p.z);
                        high = high.max(p.z);
                        count += 1;
                    }
                }
                assert!(count >= 17 && low < h - 2.4 && high > h + 2.4, "fixture: incomplete oblique intersection");
            }
            let result = crate::remove_faces(body, &caps).unwrap();
            assert!(result.face_count() > 0 && !crate::boolean_checked::has_closed_native_shells(&result));
            result
        };

        let sloped_wall = wall(&trimmed, true);
        let level_stock = crate::cylinder(Vec3::ZERO, Vec3::Z, r, h).unwrap();
        let level_wall = wall(&level_stock, false);
        let trace = |label: &str, body: &Body| {
            let size = body.size();
            for (index, face) in body.solid.face_iter().enumerate() {
                if let mt::Surface::NurbsSurface(patch) = face.surface() {
                    let chart = recognize(&patch, size);
                    let mut work = AREA_WORK;
                    let (mut edges, mut loops, mut segments) = (0, 0, 0);
                    let trimmed =
                        chart.as_ref().and_then(|chart| face_area(face, chart, size, &mut work, &mut edges, &mut loops, &mut segments, &|| false));
                    eprintln!("level_certificate {label}: face={index} carrier={} trim={trimmed:?} edges_read={edges}", chart.is_some());
                }
            }
        };
        for (label, shift) in [
            ("origin", Vec3::ZERO),
            ("near", Vec3::X),
            ("translated", Vec3::new(65536., -32768., 16384.)),
            ("mirrored-offset", Vec3::new(-65536., 32768., -16384.)),
        ] {
            let moved_tilt;
            let moved_level;
            let (tilt, level) = if shift == Vec3::ZERO {
                (&sloped_wall, &level_wall)
            } else {
                moved_tilt = crate::ops::transform(&sloped_wall, shift, Vec3::ZERO, Vec3::Z, 0.).unwrap();
                moved_level = crate::ops::transform(&level_wall, shift, Vec3::ZERO, Vec3::Z, 0.).unwrap();
                (&moved_tilt, &moved_level)
            };
            let control = level.certified_area(&|| false);
            let control_fallback = crate::measure_mass(level).unwrap().area;
            let proof = tilt.certified_area(&|| false);
            let area = crate::measure_mass(tilt).unwrap().area;
            eprintln!("level_wall_area {label}: certificate={control:?} fallback={control_fallback:.15} analytic={expected:.15}");
            trace(label, level);
            if label == "origin" {
                let original = control.expect("fixture: origin level cylindrical wall should certify");
                assert!((original - expected).abs() < 1e-7, "horizontal control {original} vs {expected}");
            }
            assert!((control_fallback - expected).abs() < 0.1, "{label}: wrong physical level wall measurement {control_fallback}");
            assert!(!crate::boolean_checked::has_closed_native_shells(level), "{label}: level wall unexpectedly closed");
            let control = control.unwrap_or_else(|| panic!("{label}: valid horizontal cylinder no longer certifies under rigid translation"));
            assert!((control - expected).abs() < 1e-7, "{label}: incorrect certified value {control}");
            eprintln!(
                "tilted_wall_area {label}: certificate={proof:?} fallback={area:.15} analytic={expected:.15} absolute_error={:.12}",
                (area - expected).abs()
            );
            assert!(area.is_finite() && area > 0.0, "{label}: invalid area");
            // Explicitly qualify the current fallback; the measured error itself
            // is reported, not predeclared as a defect or fixed tolerance.
            assert!(proof.is_none(), "{label}: this exact trim no longer takes the fallback");
        }
    }

    /// A full-turn patch bounded by two closed circles alone (no seam edges), as Rhino's
    /// RevSurface codec synthesizes it. This is the periodic band case.
    #[test]
    fn a_seamless_full_turn_sheet_has_its_band_area() {
        let surface = rhino_turn();
        // Each circle boundary is two half arcs meeting at the same two vertices; there is no
        // seam edge along the axis.
        let wire = |z: f64| {
            let a = mt::builder::vertex(mt::Point3::new(10.0, 0.0, z));
            let b = mt::builder::vertex(mt::Point3::new(-10.0, 0.0, z));
            let lower = mt::builder::circle_arc(&a, &b, mt::Point3::new(0.0, 10.0, z));
            let upper = mt::builder::circle_arc(&b, &a, mt::Point3::new(0.0, -10.0, z));
            mt::Wire::from(vec![lower, upper])
        };
        let face = mt::Face::new(vec![wire(0.0), wire(10.0)], mt::Surface::NurbsSurface(surface));
        let body = crate::surfaces::surface_body(vec![face]);
        let area = body.certified_area(&|| false).expect("a seamless full turn");
        assert!((area - TAU * 100.0).abs() < 1e-7, "{area}");
        assert!(body.certified_cylindrical_strip_area_centroid(&|| false).is_none());
    }
}

/// Centroid of one proven rectilinearly trimmed strip in the unrolled chart.
fn rectangular_strip_centroid(chart: &Chart, loop_: &Loop2, close: f64, stop: &dyn Fn() -> bool) -> Option<Vec3> {
    let (mut min, mut max) = (Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
    for segment in &loop_.segs {
        let Seg2::Line { a, b } = segment else { return None };
        if stop() || ![a.x, a.y, b.x, b.y].into_iter().all(f64::is_finite) {
            return None;
        }
        min = Vec2::new(min.x.min(a.x).min(b.x), min.y.min(a.y).min(b.y));
        max = Vec2::new(max.x.max(a.x).max(b.x), max.y.max(a.y).max(b.y));
    }
    let span = max - min;
    if span.x <= 2.0 * close || span.y <= 2.0 * close {
        return None;
    }
    // Trim snap scales with the world position. A first moment requires the
    // segment endpoints to join at chart precision, not merely at that larger
    // recognition tolerance. Refuse ambiguous gaps instead of inventing fill.
    let scale = [min.x, min.y, max.x, max.y, chart.radius].into_iter().map(f64::abs).fold(0.0_f64, f64::max);
    let join = close.min(2048.0 * f64::EPSILON * scale);
    let mut ends = None;
    for segment in &loop_.segs {
        let Seg2::Line { a, b } = segment else { return None };
        let (_, last) = ends.get_or_insert((*a, *a));
        if stop() || (last.x - a.x).abs() > join || (last.y - a.y).abs() > join {
            return None;
        }
        *last = *b;
    }
    let (begin, end) = ends?;
    if (end.x - begin.x).abs() > join || (end.y - begin.y).abs() > join {
        return None;
    }
    let mut sides = 0u8;
    let mut direction = None;
    let mut fixed = [None; 4];
    let mut lengths = [0.0; 4];
    let (mut first, mut previous, mut transitions) = (None, None, 0);
    for segment in &loop_.segs {
        let Seg2::Line { a, b } = segment else { return None };
        if stop() {
            return None;
        }
        // The unroller produces axis-aligned pieces. Require a simple certified
        // outline, consistent traversal, and full coverage of each rectangle side.
        let (side, along) = if a.y == b.y && a.x != b.x && (a.y - min.y).abs() <= close {
            (0, b.x - a.x)
        } else if a.y == b.y && a.x != b.x && (a.y - max.y).abs() <= close {
            (1, a.x - b.x)
        } else if a.x == b.x && a.y != b.y && (a.x - min.x).abs() <= close {
            (2, a.y - b.y)
        } else if a.x == b.x && a.y != b.y && (a.x - max.x).abs() <= close {
            (3, b.y - a.y)
        } else {
            return None;
        };
        let forward = along > 0.0;
        if *direction.get_or_insert(forward) != forward {
            return None;
        }
        let fixed_coordinate = if side < 2 { a.y } else { a.x };
        if *fixed[side].get_or_insert(fixed_coordinate) != fixed_coordinate {
            return None;
        }
        first.get_or_insert(side);
        if let Some(last) = previous
            && last != side
        {
            transitions += 1;
        }
        previous = Some(side);
        lengths[side] += along.abs();
        sides |= 1 << side;
    }
    // A small step can sit within the world-space recognition tolerance of
    // two sides. Require exactly four runs, including the wrap at the start.
    transitions += usize::from(previous != first);
    if sides != 15
        || transitions != 4
        || !lengths.into_iter().zip([span.x, span.x, span.y, span.y]).all(|(actual, expected)| (actual - expected).abs() <= 2.0 * close)
    {
        return None;
    }
    let half_turn = 0.5 * (span.x / chart.radius);
    // Complete periodic bands have different trim topology. Leave that case unsupported.
    if !(half_turn > 0.0 && half_turn < std::f64::consts::PI - close / chart.radius) {
        return None;
    }
    let middle = chart.theta + chart.dir * (min.x / chart.radius + half_turn);
    let (sin, cos) = middle.sin_cos();
    // Integrate radius·cos/sin over the angular interval, using its midpoint
    // and sinc of the half-width rather than subtracting nearly equal endpoints.
    let radial = chart.radius * (half_turn.sin() / half_turn);
    let point = chart.center + chart.axis * (min.y + 0.5 * span.y) + (chart.e1 * cos + chart.e2 * sin) * radial;
    [point.x, point.y, point.z].into_iter().all(f64::is_finite).then_some(point)
}

/// Area of one proven cylinder patch, from its live boundary read in the unrolled domain.
#[allow(clippy::too_many_arguments)]
fn face_area(
    face: &mt::Face,
    chart: &Chart,
    size: f64,
    work: &mut usize,
    edges: &mut usize,
    loops: &mut usize,
    segments: &mut usize,
    stop: &dyn Fn() -> bool,
    centroid: Option<&mut Option<Vec3>>,
) -> Option<f64> {
    let tol = ((size + chart.center.len() + chart.radius) * f64::EPSILON * 8192.0).max(1e-12);
    let close = tol * 16.0;
    let width = chart.width();
    if !(width.is_finite() && width > close) {
        return None;
    }
    let mut wires: Vec<Vec<(f64, f64, f64, f64)>> = Vec::new();
    for wire in face.absolute_boundaries() {
        if stop() {
            return None;
        }
        *loops += 1;
        if *loops > AREA_MAX_LOOPS {
            return None;
        }
        let mut pieces = Vec::new();
        for edge in wire.edge_iter() {
            *edges += 1;
            if *edges > AREA_MAX_EDGES || stop() {
                return None;
            }
            let part = unroll_edge(edge, chart, tol, close, work)?;
            *segments = segments.checked_add(part.len())?;
            if *segments > AREA_MAX_SEGMENTS {
                return None;
            }
            pieces.extend(part);
        }
        if pieces.is_empty() {
            return None;
        }
        wires.push(pieces);
    }
    if wires.is_empty() {
        return None;
    }
    // Unroll each wire across the periodic seam by whole circumferences, keeping every piece
    // in the same chart. A trim that crosses the seam inside one arc cannot be represented
    // without cutting it, and is declined by the range check below.
    for segs in &mut wires {
        let mut previous: Option<f64> = None;
        for s in segs.iter_mut() {
            if let Some(previous) = previous {
                let shift = ((previous - s.0) / width).round() * width;
                s.0 += shift;
                s.2 += shift;
            }
            previous = Some(s.2);
        }
    }

    let closed: Vec<bool> = wires
        .iter()
        .map(|segs| {
            let joined = segs.windows(2).all(|w| (w[0].2 - w[1].0).abs() <= close && (w[0].3 - w[1].1).abs() <= close);
            let (first, last) = (segs[0], segs[segs.len() - 1]);
            joined && (last.2 - first.0).abs() <= close && (last.3 - first.1).abs() <= close
        })
        .collect();

    if closed.iter().all(|c| *c) {
        if wires.iter().flatten().any(|s| s.0 < -close || s.0 > width + close || s.2 < -close || s.2 > width + close) {
            return None;
        }
        let mut unrolled = Vec::with_capacity(wires.len());
        let mut areas = Vec::with_capacity(wires.len());
        for segs in wires {
            let loop_ = Loop2 { segs: segs.iter().map(|s| Seg2::Line { a: Vec2::new(s.0, s.1), b: Vec2::new(s.2, s.3) }).collect() };
            let area = loop_.signed_area();
            if !area.is_finite() {
                return None;
            }
            unrolled.push(loop_);
            areas.push(area);
        }
        // The same validated-outline machinery the planar certificate uses: one outermost loop,
        // disjoint holes, no self-intersections or folds.
        let validation = (size * 1e-7).max(1e-9) * 10.0;
        let area = crate::body::certified_loop_area(&unrolled, &areas, validation, work, stop)?;
        if let (Some(centroid), [outline]) = (centroid, unrolled.as_slice()) {
            *centroid = rectangular_strip_centroid(chart, outline, close, stop);
        }
        return Some(area);
    }

    // An unbroken full turn has no seam edges: its two boundary circles each unroll to one
    // horizontal run of the whole circumference, and the face is the band between them. The
    // turn was proven to be exactly one full circle by the surface recognition.
    if wires.len() != 2 || (chart.sweep.abs() - TAU).abs() > tol / chart.radius.max(tol) * 4.0 {
        return None;
    }
    let mut stations = Vec::with_capacity(2);
    for segs in &wires {
        let y = segs[0].1;
        if segs.iter().any(|s| (s.1 - y).abs() > close || (s.3 - y).abs() > close) {
            return None;
        }
        let span: f64 = segs.iter().map(|s| s.2 - s.0).sum();
        if (span.abs() - width).abs() > close * 8.0 {
            return None;
        }
        for w in segs.windows(2) {
            let gap = (w[1].0 - w[0].2).rem_euclid(width);
            if gap > close * 8.0 && width - gap > close * 8.0 {
                return None;
            }
        }
        let (first, last) = (segs[0], segs[segs.len() - 1]);
        let gap = (last.2 - first.0).rem_euclid(width);
        if gap > close * 8.0 && width - gap > close * 8.0 {
            return None;
        }
        stations.push(y);
    }
    let height = (stations[0] - stations[1]).abs();
    if height <= close {
        return None;
    }
    Some(width * height)
}

/// One trim edge in the unrolled domain, as `(x0, y0, x1, y1)` straight pieces.
fn unroll_edge(edge: &mt::Edge, chart: &Chart, tol: f64, close: f64, work: &mut usize) -> Option<Vec<(f64, f64, f64, f64)>> {
    charge(work, 1)?;
    let front = from_p3(edge.front().point());
    let back = from_p3(edge.back().point());
    if chart.radial_error(front).abs() > tol || chart.radial_error(back).abs() > tol {
        return None;
    }
    let curve = edge.curve();

    // A ruling: every control point on one axial line. With positive weights the curve lies in
    // their convex hull, and nondecreasing axial controls make it a monotone straight segment.
    if let Some(controls) = curve_points(&curve)
        && controls.len() >= 2
    {
        let angle = chart.angle(controls[0]);
        let on_ruling = controls.iter().all(|p| {
            let turn = (chart.angle(*p) - angle).rem_euclid(TAU);
            chart.radial_error(*p).abs() <= tol && chart.radius * turn.min(TAU - turn) <= close
        });
        let axial: Vec<f64> = controls.iter().map(|p| chart.axial(*p)).collect();
        let monotone = axial.windows(2).all(|w| w[1] >= w[0]) || axial.windows(2).all(|w| w[1] <= w[0]);
        let (lo, hi) = axial.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| (lo.min(*y), hi.max(*y)));
        if on_ruling && monotone && hi - lo > close {
            let x = chart.unrolled_x(front, close);
            if x > chart.width() + close {
                return None;
            }
            // Follow the edge's own direction, as the arc reader does, so the wire's pieces join
            // in the order the boundary is stored.
            let (ya, yb) = (chart.axial(front), chart.axial(back));
            if (yb - ya).abs() <= close {
                return None;
            }
            return Some(vec![(x, ya, x, yb)]);
        }
    }

    // Otherwise a circular trim at one axial station: the exact arc reader the planar
    // certificate uses, read in the plane normal to the axis at that station.
    let z = chart.axial(front);
    if !(z >= -tol && z <= chart.height + tol) {
        return None;
    }
    let plane = chart.plane_at(z);
    let read = match crate::prism_curve::projected(edge, &plane, tol, work) {
        Some(read) => read,
        None => {
            return None;
        }
    };
    let mut out = Vec::with_capacity(read.len());
    for segment in read {
        let Seg2::Arc { center, radius, start, sweep } = segment else {
            return None;
        };
        if !(center.len() <= tol && (radius - chart.radius).abs() <= tol && sweep.is_finite() && sweep != 0.0) {
            return None;
        }
        let x0 = chart.unrolled_angle(start, close);
        let x1 = x0 + chart.dir * chart.radius * sweep;
        out.push((x0, z, x1, z));
    }
    (!out.is_empty()).then_some(out)
}

/// Exact surface area: planes with straight or circular trims, plus proven cylinder patches.
impl Body {
    pub fn certified_area(&self, stop: &dyn Fn() -> bool) -> Option<f64> {
        certified_area(self, stop)
    }

    /// Exact area and surface centroid of one certified rectangular partial cylinder wall.
    ///
    /// No centroid is produced for a periodic band, holes, multi-face body, unsupported
    /// carrier or trim. The ordinary scalar area certificate remains available separately.
    pub fn certified_cylindrical_strip_area_centroid(&self, stop: &dyn Fn() -> bool) -> Option<(f64, Vec3)> {
        if self.is_mesh() || stop() {
            return None;
        }
        guard("certified cylinder strip area centroid", || {
            let size = self.size();
            let mut faces = self.solid.face_iter();
            let Some(face) = faces.next() else { return Ok(None) };
            if faces.next().is_some() || !(size.is_finite() && size > 0.0) || stop() {
                return Ok(None);
            }
            let mt::Surface::NurbsSurface(patch) = face.surface() else { return Ok(None) };
            let Some(chart) = recognize(&patch, size) else { return Ok(None) };
            let (mut work, mut edges, mut loops, mut segments) = (AREA_WORK, 0, 0, 0);
            let mut centroid = None;
            let area = face_area(face, &chart, size, &mut work, &mut edges, &mut loops, &mut segments, stop, Some(&mut centroid));
            Ok(if stop() { None } else { area.zip(centroid) })
        })
        .ok()
        .flatten()
    }
}

/// Control points in space: a line's ends, or a B-spline's dehomogenised control net.
fn curve_points(curve: &mt::Curve) -> Option<Vec<Vec3>> {
    match curve {
        mt::Curve::Line(line) => Some(vec![from_p3(line.0), from_p3(line.1)]),
        mt::Curve::BSplineCurve(curve) => Some(curve.control_points().iter().map(|p| Vec3::new(p.x, p.y, p.z)).collect()),
        mt::Curve::NurbsCurve(curve) => {
            let mut points = Vec::with_capacity(curve.control_points().len());
            for p in curve.control_points() {
                if !(p.w > 0.0) || ![p.x, p.y, p.z, p.w].iter().all(|v| v.is_finite()) {
                    return None;
                }
                points.push(Vec3::new(p.x / p.w, p.y / p.w, p.z / p.w));
            }
            Some(points)
        }
        _ => None,
    }
}
