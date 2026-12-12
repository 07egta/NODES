//! Analytic curve shapes for geometry operations (profiles, trim, extend, fillet…).

use std::f64::consts::TAU;

use solidcraft_geom::{Seg2, Vec2};

use crate::model::{CurveKind, Sketch};

/// A curve of the sketch as an analytic shape for splitting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Line {
        a: Vec2,
        b: Vec2,
    },
    /// Circle (full when `sweep` is 2π) from `start` angle sweeping counter-clockwise.
    Round {
        c: Vec2,
        r: f64,
        start: f64,
        sweep: f64,
    },
}

impl Shape {
    /// Curve parameter of `p` if it lies on the curve's interior (line t in (0,1); round:
    /// angle offset from start in (0, sweep)).
    pub fn param_on(&self, p: Vec2, tol: f64) -> Option<f64> {
        match *self {
            Shape::Line { a, b } => {
                let d = b - a;
                let l2 = d.len2();
                if l2 < 1e-24 {
                    return None;
                }
                let t = (p - a).dot(d) / l2;
                let q = a + d * t;
                (q.dist(p) <= tol && t * l2.sqrt() > tol && (1.0 - t) * l2.sqrt() > tol).then_some(t)
            }
            Shape::Round { c, r, start, sweep } => {
                if (p.dist(c) - r).abs() > tol {
                    return None;
                }
                let off = ((p - c).angle() - start).rem_euclid(TAU);
                let ang_tol = tol / r.max(1e-12);
                let full = sweep >= TAU - 1e-12;
                if full {
                    return Some(off);
                }
                (off > ang_tol && off < sweep - ang_tol).then_some(off)
            }
        }
    }
    pub fn point(&self, t: f64) -> Vec2 {
        match *self {
            Shape::Line { a, b } => a.lerp(b, t),
            Shape::Round { c, r, start, .. } => c + Vec2::from_angle(start + t) * r,
        }
    }
}

// Order roots on either side of the axis from the larger centre toward the smaller one.
fn circle_crossings(small: Vec2, r: f64, large: Vec2, radius: f64, tol: f64) -> Vec<Vec2> {
    if !r.is_finite() || r < 0.0 || !radius.is_finite() {
        return Vec::new();
    }
    let delta = small - large;
    let distance = delta.len();
    if !distance.is_finite() || distance < 1e-12 || distance > radius + r + tol || distance < radius - r - tol {
        return Vec::new();
    }
    let u = delta / distance;
    if (distance - radius).abs() >= r {
        // Preserve the large-circle contact point for tolerated tangencies.
        let contact = large + u * radius;
        return vec![contact, contact];
    }

    // Measure the chord from the smaller centre. The large-circle expression
    // R²-a² loses the entire chord when a small circle lies near a much larger
    // circle. Factor the subtraction with the closer pair of large terms:
    // for almost concentric circles use r²-R², otherwise use d²-R².
    let along = if distance < 0.5 * radius {
        (r - radius).mul_add(r + radius, distance * distance)
    } else {
        (distance - radius).mul_add(distance + radius, r * r)
    } / (2.0 * distance);
    let along = along.clamp(-r, r);
    let height = ((r - along) * (r + along)).sqrt();
    let foot = small - u * along;
    vec![foot - u.perp() * height, foot + u.perp() * height]
}

/// Intersection points of two shapes (as circles/infinite lines; callers filter by range).
pub fn intersections(x: &Shape, y: &Shape) -> Vec<Vec2> {
    match (*x, *y) {
        (Shape::Line { a, b }, Shape::Line { a: c, b: d }) => {
            let (r, s) = (b - a, d - c);
            let den = r.cross(s);
            if den.abs() < 1e-12 * r.len() * s.len() {
                return Vec::new();
            }
            let t = (c - a).cross(s) / den;
            vec![a + r * t]
        }
        (Shape::Line { a, b }, Shape::Round { c, r, .. }) | (Shape::Round { c, r, .. }, Shape::Line { a, b }) => {
            let d = b - a;
            let length = d.len();
            if d.len2() < 1e-24 || !length.is_finite() {
                return Vec::new();
            }
            // Project in the circle's frame: the discriminant of the world
            // quadratic rounds away a small chord on a long line.
            let tangent = d / length;
            let normal = tangent.perp();
            let offset = (c - a).dot(normal);
            let distance = offset.abs();
            let r = r.abs();
            if !(distance <= r) {
                return Vec::new();
            }
            let foot = c - normal * offset;
            let half = ((r - distance) * (r + distance)).sqrt();
            vec![foot - tangent * half, foot + tangent * half]
        }
        (Shape::Round { c: c1, r: r1, .. }, Shape::Round { c: c2, r: r2, .. }) => {
            if r1 <= r2 {
                circle_crossings(c1, r1, c2, r2, 0.0)
            } else {
                let mut roots = circle_crossings(c2, r2, c1, r1, 0.0);
                roots.reverse();
                roots
            }
        }
    }
}

/// Where two unbounded curves meet, missing by no more than `tol`: a line or circle that touches
/// a circle within `tol` (outside or inside) meets it where it comes closest, as a double root.
/// [`intersections`] takes the roots of the quadratic as they come, and at a tangency these are
/// rounding noise: a line made tangent to a circle by the solver misses it whenever the noise
/// falls outside, so the regions it closes off are never found (#588). Here the root's square
/// root is clamped instead, and the touch comes back as two equal points (which profile
/// detection merges). Circles nearly on one another still cross where they cross. Computed in
/// the circle's own frame (no cancellation on long lines or small circles).
pub fn intersections_within(x: &Shape, y: &Shape, tol: f64) -> Vec<Vec2> {
    match (*x, *y) {
        (Shape::Line { a, b }, Shape::Round { c, r, .. }) | (Shape::Round { c, r, .. }, Shape::Line { a, b }) => {
            let Some(direction) = (b - a).normalized() else { return Vec::new() };
            let foot = a + direction * (c - a).dot(direction);
            let distance = foot.dist(c);
            if distance > r + tol {
                return Vec::new();
            }
            let half = ((r - distance).max(0.0) * (r + distance)).sqrt();
            vec![foot - direction * half, foot + direction * half]
        }
        (Shape::Round { c: c1, r: r1, .. }, Shape::Round { c: c2, r: r2, .. }) => {
            if r1 <= r2 {
                circle_crossings(c1, r1, c2, r2, tol)
            } else {
                circle_crossings(c2, r2, c1, r1, tol)
            }
        }
        _ => intersections(x, y),
    }
}

/// How close a computed crossing must lie to both bounded curves to count as on them.
const ON_CURVE: f64 = 1e-4;
/// Curves considered for a snap, so a hostile sketch cannot stall the pointer.
const MAX_INTERSECTION_CANDIDATES: usize = 256;

/// The crossing of `x` and `y` nearest `near` that lies on both bounded curves.
pub fn nearest_crossing(x: &Shape, y: &Shape, near: Vec2) -> Option<Vec2> {
    if !near.is_finite() {
        return None;
    }
    let mut best: Option<(f64, Vec2)> = None;
    for q in intersections_within(x, y, 1e-6) {
        if !q.is_finite() || x.dist(q) > ON_CURVE || y.dist(q) > ON_CURVE {
            continue;
        }
        let d = q.dist(near);
        if best.is_none_or(|prev| d < prev.0) {
            best = Some((d, q));
        }
    }
    best.map(|(_, q)| q)
}

/// The nearest crossing of two lines, circles or arcs of `sk` to `p` within `tol`.
///
/// Skips a crossing that already has a sketch point. Curves whose bounded distance from `p`
/// is greater than `tol` cannot meet near the cursor and are ignored.
pub fn nearest_curve_intersection(sk: &Sketch, p: Vec2, tol: f64) -> Option<(Vec2, usize, usize)> {
    if !p.is_finite() || !tol.is_finite() || tol <= 0.0 {
        return None;
    }
    let mut candidates: Vec<(usize, Shape)> = Vec::new();
    for i in 0..sk.curves.len() {
        if candidates.len() >= MAX_INTERSECTION_CANDIDATES {
            break;
        }
        let Some(sh) = sk.shape(i) else { continue };
        if sh.dist(p) <= tol {
            candidates.push((i, sh));
        }
    }
    let mut best: Option<(f64, Vec2, usize, usize)> = None;
    for a in 0..candidates.len() {
        for b in a + 1..candidates.len() {
            let Some((ia, sa)) = candidates.get(a) else { continue };
            let Some((ib, sb)) = candidates.get(b) else { continue };
            let Some(q) = nearest_crossing(sa, sb, p) else { continue };
            let d = q.dist(p);
            if d > tol {
                continue;
            }
            if sk.points.iter().any(|pt| pt.pos.dist(q) <= ON_CURVE) {
                continue;
            }
            if best.is_none_or(|prev| d < prev.0) {
                best = Some((d, q, *ia, *ib));
            }
        }
    }
    best.map(|(_, q, i, j)| (q, i, j))
}

impl Shape {
    /// Unbounded curve parameter of `p` (line: t along a→b; round: angle offset from start in
    /// [0, 2π)).
    pub fn param(&self, p: Vec2) -> f64 {
        match *self {
            Shape::Line { a, b } => {
                let d = b - a;
                let l2 = d.len2();
                if l2 < 1e-24 { 0.0 } else { (p - a).dot(d) / l2 }
            }
            Shape::Round { c, start, .. } => ((p - c).angle() - start).rem_euclid(TAU),
        }
    }
    /// Parameter range of the bounded curve.
    pub fn range(&self) -> (f64, f64) {
        match *self {
            Shape::Line { .. } => (0.0, 1.0),
            Shape::Round { sweep, .. } => (0.0, sweep),
        }
    }
    pub fn is_full(&self) -> bool {
        matches!(*self, Shape::Round { sweep, .. } if sweep >= TAU - 1e-12)
    }
    /// Unit tangent at parameter `t` in the direction of increasing `t`.
    pub fn tangent(&self, t: f64) -> Vec2 {
        match *self {
            Shape::Line { a, b } => (b - a).normalized().unwrap_or(Vec2::X),
            Shape::Round { start, .. } => Vec2::from_angle(start + t).perp(),
        }
    }
    /// Closest point on the unbounded curve.
    pub fn project(&self, p: Vec2) -> Vec2 {
        match *self {
            Shape::Line { a, b } => a.lerp(b, self.param(p)),
            Shape::Round { c, r, .. } => c + (p - c).normalized().unwrap_or(Vec2::X) * r,
        }
    }
    /// Distance from `p` to the bounded curve.
    pub fn dist(&self, p: Vec2) -> f64 {
        let (t0, t1) = self.range();
        let t = self.param(p);
        match *self {
            Shape::Line { .. } => p.dist(self.point(t.clamp(t0, t1))),
            Shape::Round { c, r, sweep, .. } => {
                if sweep >= TAU - 1e-12 || t <= sweep {
                    (p.dist(c) - r).abs()
                } else {
                    p.dist(self.point(0.0)).min(p.dist(self.point(sweep)))
                }
            }
        }
    }
}

impl Sketch {
    /// The analytic shape of a curve (arcs counter-clockwise from their stored start).
    pub fn shape(&self, ci: usize) -> Option<Shape> {
        match self.curves.get(ci)?.kind {
            CurveKind::Line { a, b } => Some(Shape::Line { a: self.point(a)?, b: self.point(b)? }),
            CurveKind::Circle { c, r } => Some(Shape::Round { c: self.point(c)?, r, start: 0.0, sweep: TAU }),
            CurveKind::Arc { .. } => match self.segs(ci).into_iter().next()? {
                Seg2::Arc { center, radius, start, sweep } => Some(Shape::Round { c: center, r: radius, start, sweep }),
                _ => None,
            },
            _ => None,
        }
    }
}

#[cfg(test)]
mod intersection_snap_tests {
    use super::*;
    use crate::model::Sketch;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn circle(c: Vec2, r: f64) -> Shape {
        Shape::Round { c, r, start: 0., sweep: TAU }
    }

    #[test]
    fn a_small_circle_crossing_a_large_one_has_two_snappable_roots() {
        let radius = 2_f64.powi(18);
        let r = 2_f64.powi(-10);
        let large = circle(Vec2::ZERO, radius);
        let small = circle(v(radius, 0.), r);
        let [lower, upper] = [v(radius, -r), v(radius, r)];
        // At d=R the analytic offset from the small centre is r²/(2R);
        // here its x contribution rounds to zero but the small chord height does not.
        assert_eq!(intersections(&large, &small), [upper, lower]);
        assert_eq!(intersections(&small, &large), [lower, upper]);
        assert_eq!(intersections_within(&large, &small, 1e-6), [lower, upper]);
        assert_eq!(nearest_crossing(&large, &small, upper), Some(upper));

        let mut sk = Sketch::new();
        let a = sk.add_circle(Vec2::ZERO, radius, None, None).unwrap();
        let b = sk.add_circle(v(radius, 0.), r, None, None).unwrap();
        assert_eq!(nearest_curve_intersection(&sk, upper, r / 4.), Some((upper, a, b)));
        assert_eq!(nearest_curve_intersection(&sk, lower, r / 4.), Some((lower, a, b)));
    }

    #[test]
    fn nearly_concentric_equal_circles_keep_the_midpoint_plane() {
        let r = 2_f64.powi(18);
        let d = 2_f64.powi(-10);
        let expected = [v(d / 2., -r), v(d / 2., r)];
        let a = circle(Vec2::ZERO, r);
        let b = circle(v(d, 0.), r);
        assert_eq!(intersections_within(&a, &b, 1e-6), expected.into_iter().rev().collect::<Vec<_>>());
        assert_eq!(intersections(&a, &b), expected.into_iter().rev().collect::<Vec<_>>());
        assert!(intersections(&a, &a).is_empty());
    }

    #[test]
    fn circle_contacts_keep_the_tolerance_and_ordinary_root_order() {
        let a = circle(Vec2::ZERO, 5.);
        let b = circle(v(4., 0.), 3.);
        let points = [v(4., 3.), v(4., -3.)];
        assert_eq!(intersections(&a, &b), points);
        assert_eq!(intersections_within(&b, &a, 1e-6), [points[1], points[0]]);

        let a = circle(Vec2::ZERO, 8.);
        let touch = [v(8., 0.); 2];
        let margin = 2_f64.powi(-20);
        for at in [6., 10.] {
            assert_eq!(intersections(&a, &circle(v(at, 0.), 2.)), touch);
        }
        for at in [6. - margin, 10. + margin] {
            let b = circle(v(at, 0.), 2.);
            assert!(intersections(&a, &b).is_empty());
            assert!(intersections_within(&a, &b, margin / 2.).is_empty());
            assert_eq!(intersections_within(&a, &b, margin * 2.), touch);
        }
    }

    #[test]
    fn nearest_curve_intersection_finds_crossing_lines() {
        let mut sk = Sketch::new();
        let a = sk.add_line(v(0.0, 0.0), v(20.0, 20.0), None, None, None).unwrap();
        let b = sk.add_line(v(0.0, 20.0), v(20.0, 0.0), None, None, None).unwrap();
        let (p, i, j) = nearest_curve_intersection(&sk, v(10.2, 9.8), 1.0).expect("crossing");
        assert!(p.dist(v(10.0, 10.0)) < 1e-9, "{p:?}");
        assert_eq!([i.min(j), i.max(j)], [a.min(b), a.max(b)]);
    }

    #[test]
    fn nearest_curve_intersection_skips_a_crossing_that_already_has_a_point() {
        let mut sk = Sketch::new();
        sk.add_line(v(0.0, 0.0), v(20.0, 20.0), None, None, None).unwrap();
        sk.add_line(v(0.0, 20.0), v(20.0, 0.0), None, None, None).unwrap();
        sk.add_point(v(10.0, 10.0), None).unwrap();
        assert!(nearest_curve_intersection(&sk, v(10.1, 10.0), 1.0).is_none());
    }

    #[test]
    fn nearest_curve_intersection_ignores_parallel_lines_and_extensions() {
        let mut sk = Sketch::new();
        sk.add_line(v(0.0, 0.0), v(10.0, 0.0), None, None, None).unwrap();
        sk.add_line(v(0.0, 5.0), v(10.0, 5.0), None, None, None).unwrap();
        assert!(nearest_curve_intersection(&sk, v(5.0, 2.5), 3.0).is_none());
        let mut far = Sketch::new();
        far.add_line(v(0.0, 0.0), v(10.0, 0.0), None, None, None).unwrap();
        far.add_line(v(0.0, 10.0), v(0.0, 20.0), None, None, None).unwrap();
        assert!(nearest_curve_intersection(&far, v(0.0, 0.0), 1.0).is_none(), "the unbounded lines meet at an endpoint off the second segment");
    }

    #[test]
    fn nearest_curve_intersection_picks_the_nearer_circle_crossing() {
        let mut sk = Sketch::new();
        sk.add_circle(v(0.0, 0.0), 10.0, None, None).unwrap();
        sk.add_circle(v(10.0, 0.0), 10.0, None, None).unwrap();
        let hi = v(5.0, 5.0 * 3.0f64.sqrt());
        let (p, _, _) = nearest_curve_intersection(&sk, v(5.0, 8.0), 2.0).expect("upper crossing");
        assert!(p.dist(hi) < 1e-6, "{p:?}");
    }

    #[test]
    fn nearest_curve_intersection_uses_an_arc_s_bounded_sweep() {
        let mut sk = Sketch::new();
        sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0), [None; 3], None).unwrap();
        sk.add_line(v(-15.0, 0.0), v(-5.0, 0.0), None, None, None).unwrap();
        assert!(nearest_curve_intersection(&sk, v(-10.0, 0.0), 1.0).is_none(), "the missing half of the circle is not a snap");
        let mut on = Sketch::new();
        on.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0), [None; 3], None).unwrap();
        on.add_line(v(0.0, 0.0), v(20.0, 20.0), None, None, None).unwrap();
        let (p, _, _) = nearest_curve_intersection(&on, v(7.0, 7.0), 2.0).expect("on the quarter");
        assert!((p.len() - 10.0).abs() < 1e-6 && p.x > 0.0 && p.y > 0.0, "{p:?}");
    }

    #[test]
    fn nearest_curve_intersection_refuses_hostile_cursor_and_tolerance() {
        let mut sk = Sketch::new();
        sk.add_line(v(0.0, 0.0), v(10.0, 0.0), None, None, None).unwrap();
        sk.add_line(v(0.0, 0.0), v(0.0, 10.0), None, None, None).unwrap();
        assert!(nearest_curve_intersection(&sk, Vec2::new(f64::NAN, 0.0), 1.0).is_none());
        assert!(nearest_curve_intersection(&sk, v(0.0, 0.0), 0.0).is_none());
        assert!(nearest_curve_intersection(&sk, v(0.0, 0.0), f64::INFINITY).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OffsetChain;

    fn line_end(sk: &mut Sketch, name: &str, p: Vec2, q: Vec2) -> usize {
        let i = sk.add_line(p, q, None, None, Some(name)).unwrap();
        let CurveKind::Line { b, .. } = sk.curves[i].kind else { panic!("line") };
        b
    }

    #[test]
    fn legacy_offset_rebuild_keeps_small_arc_radius_after_a_long_line() {
        let span = 2_f64.powi(19);
        let r = 2_f64.powi(-10);
        let d = r * 0.5;
        let mut sk = Sketch::new();
        let shared = line_end(&mut sk, "line", Vec2::new(-span, 0.), Vec2::new(r + d, 0.));
        sk.add_arc(Vec2::ZERO, Vec2::new(r + d, 0.), Vec2::new(0., r + d), [Some(0), Some(shared), None], Some("arc")).unwrap();
        let out_joint = line_end(&mut sk, "line-offset", Vec2::new(-span, d), Vec2::new(r, d));
        let arc = sk.add_arc(Vec2::ZERO, Vec2::new(r, d), Vec2::new(0., r), [Some(0), Some(out_joint), None], Some("arc-offset")).unwrap();
        sk.offsets.push(OffsetChain {
            sources: vec![("line".into(), true), ("arc".into(), true)],
            outputs: vec!["line-offset".into(), "arc-offset".into()],
            distance: d,
            closed: false,
            topology: None,
        });
        sk.refresh_offsets().unwrap();
        let want = Vec2::new((r * r - d * d).sqrt(), d);
        assert!(sk.point(out_joint).unwrap().dist(want) < 1e-16, "wrong arc joint {:?}", sk.point(out_joint));
        assert!((sk.radius(arc).unwrap() - r).abs() < 1e-16);
        let line = sk.curve_index("line-offset").unwrap();
        assert!(sk.shape(line).unwrap().point(1.).dist(sk.shape(arc).unwrap().point(0.)) < 1e-16);
    }

    #[test]
    fn strict_small_circle_keeps_root_order_tangent_and_miss_semantics() {
        let r = 2_f64.powi(-10);
        let span = 2_f64.powi(19);
        for center in [Vec2::ZERO, Vec2::new(131072., -65536.)] {
            let circle = Shape::Round { c: center, r, start: 0., sweep: TAU };
            let chord = |y| Shape::Line { a: center + Vec2::new(-span, y), b: center + Vec2::new(2. * r, y) };
            let d = r * 0.5;
            let line = chord(d);
            let h = (r * r - d * d).sqrt();
            let out = intersections(&line, &circle);
            assert_eq!(out.len(), 2);
            assert!(out[0].dist(center + Vec2::new(-h, d)) < 3e-11, "{out:?}");
            assert!(out[1].dist(center + Vec2::new(h, d)) < 3e-11, "{out:?}");
            let Shape::Line { a, b } = line else { unreachable!() };
            assert_eq!(intersections(&circle, &Shape::Line { a: b, b: a }), vec![out[1], out[0]]);
            assert_eq!(intersections(&chord(r), &circle), vec![center + Vec2::Y * r; 2]);
            assert!(intersections(&chord(r * (1. + 2_f64.powi(-18))), &circle).is_empty());
        }
    }
}
