//! A snap-specific recognizer for clamped quadratic rational Bezier spans.
//! Not a fit to sampled points: the homogeneous circle equation is checked
//! coefficient-by-coefficient on every span. Uncertain input is declined.
use nodes::curve_geometry::{CurveGeometry, Point3, add, cross, dot, norm, scale, sub, unit};
use nodes::object_snap::SnapGeometry;
use std::f64::consts::TAU;

pub(super) fn circular_arc(curve: &CurveGeometry) -> Option<SnapGeometry> {
    let n = curve.as_nurbs()?;
    if n.degree() != 2 || n.periodic() {
        return None;
    }
    let controls = n.control_points();
    let weights = n.weights();
    let knots = n.knots();
    let count = controls.len();
    // Restrict certification to modest, fully Bezier-extracted rational
    // conics. General splines, periodic bases and tiny ill-conditioned trims
    // retain their normal curve path rather than being called circles.
    if !(3..=33).contains(&count)
        || count.is_multiple_of(2)
        || knots.len() != count + 3
        || knots[0..3].iter().any(|k| *k != knots[2])
        || knots[count..].iter().any(|k| *k != knots[count])
    {
        return None;
    }
    let mut best = None;
    let mut longest = 0.0;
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
    let roundoff = 128.0 * f64::EPSILON * magnitude / radius;
    // At this conditioning the coordinates cannot establish a circle to
    // the stated relative precision. Do not invent an analytic feature.
    if !roundoff.is_finite() || roundoff > 1e-8 {
        return None;
    }
    let eps = (roundoff * 8.0).max(1e-11);
    let mut q = Vec::with_capacity(count);
    for (&point, &weight) in controls.iter().zip(&weights) {
        let r = scale(sub(point, center), 1.0 / radius);
        if !weight.is_finite() || weight <= 0.0 || dot(r, normal).abs() > eps * norm(r).max(1.0) {
            return None;
        }
        q.push(scale(r, weight));
    }
    for i in (0..count - 2).step_by(2) {
        let f = |a: usize, b: usize| dot(q[i + a], q[i + b]) - weights[i + a] * weights[i + b];
        // Bernstein coefficients of |Q(t)|^2 - W(t)^2, degree 4.
        // They vanish identically for a circle of normalized radius one.
        let coeff = [
            f(0, 0),
            f(0, 1),
            (f(0, 2) + 2.0 * f(1, 1)) / 3.0,
            f(1, 2),
            f(2, 2),
        ];
        let w = weights[i..i + 3].iter().copied().fold(0.0, f64::max);
        if coeff
            .iter()
            .any(|v| !v.is_finite() || v.abs() > eps * w * w)
        {
            return None;
        }
    }
    // The actual curve may be trimmed or reversed. Respect its active
    // normalized interval, not the full untrimmed circle.
    let radial = |t| -> Option<Point3> { unit(sub(curve.point(t).ok()?, center)).ok() };
    let start_direction = radial(0.0)?;
    let mut previous = start_direction;
    let mut sweep = 0.0_f64;
    let breaks = curve.breaks();
    for pair in breaks.windows(2) {
        for t in [pair[0] + (pair[1] - pair[0]) * 0.5, pair[1]] {
            let next = radial(t)?;
            let angle = dot(normal, cross(previous, next)).atan2(dot(previous, next));
            if angle.abs() > eps {
                if sweep != 0.0 && angle.signum() != sweep.signum() {
                    return None;
                }
                sweep += angle;
            }
            previous = next;
        }
    }
    if sweep.abs() <= eps || sweep.abs() > TAU + eps * 8.0 {
        return None;
    }
    if (sweep.abs() - TAU).abs() <= eps * 8.0 {
        sweep = sweep.signum() * TAU;
    }
    Some(SnapGeometry::CircularArc {
        center,
        normal,
        radius,
        start_direction,
        sweep,
    })
}

fn circumcircle(a: Point3, b: Point3, c: Point3) -> Option<(Point3, Point3, f64)> {
    let size = norm(sub(b, a)).max(norm(sub(c, a)));
    if size <= 0.0 || !size.is_finite() {
        return None;
    }
    let u = scale(sub(b, a), 1.0 / size);
    let v = scale(sub(c, a), 1.0 / size);
    let n = cross(u, v);
    let n2 = dot(n, n);
    if n2 < 1e-12 || !n2.is_finite() {
        return None;
    }
    let offset = scale(
        add(scale(cross(v, n), dot(u, u)), scale(cross(n, u), dot(v, v))),
        size / (2.0 * n2),
    );
    let center = add(a, offset);
    let radius = norm(offset);
    if !radius.is_finite() || radius <= 0.0 || !center.iter().all(|x| x.is_finite()) {
        return None;
    }
    Some((center, unit(n).ok()?, radius))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::curve_geometry::NurbsCurve;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn recognizes_exact_circle_and_trimmed_reversed_arc() {
        let center = [4., -3., 2.];
        let circle = CurveGeometry::circle(center, [0., 1., 0.], 5.).unwrap();
        let SnapGeometry::CircularArc {
            center: found,
            radius,
            sweep,
            ..
        } = circular_arc(&circle).unwrap()
        else {
            panic!("expected circle");
        };
        assert!(norm(sub(found, center)) < 1e-10);
        assert!((radius - 5.).abs() < 1e-10);
        assert!((sweep.abs() - TAU).abs() < 1e-10);
        let trim = circle.subcurve(0.0, 0.25).unwrap().reversed();
        let SnapGeometry::CircularArc {
            center: found,
            sweep,
            ..
        } = circular_arc(&trim).unwrap()
        else {
            panic!("expected arc");
        };
        assert!(norm(sub(found, center)) < 1e-10);
        assert!((sweep.abs() - FRAC_PI_2).abs() < 1e-10);
    }

    #[test]
    fn rejects_ellipse_and_nonrational_quadratic() {
        let ellipse = CurveGeometry::arc([0.; 3], [2., 0., 0.], [0., 1., 0.], 0., TAU).unwrap();
        assert!(circular_arc(&ellipse).is_none());
        let parabola = CurveGeometry::nurbs(
            NurbsCurve::bezier(vec![[0., 0., 0.], [1., 2., 0.], [2., 0., 0.]]).unwrap(),
        );
        assert!(circular_arc(&parabola).is_none());
    }
}
