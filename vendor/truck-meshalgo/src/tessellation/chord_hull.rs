//! A conservative whole-Bezier chord certificate. No basis evaluation changes.
//! For positive rational weights the curve is in the convex hull of its
//! Euclidean controls. A finite segment's tolerance neighbourhood is convex:
//! if every control is within it, every curve point is within it too. The
//! dominant-axis ordering also avoids collapsing backtracking or closed paths.

use super::*;
use truck_geometry::prelude::{BSplineCurve, NurbsCurve};

fn bezier_range(knots: &[f64], n: usize, range: (f64, f64)) -> bool {
    let (a, b) = range;
    let span = b - a;
    (2..=17).contains(&n)
        && knots.len() == 2 * n
        && a.is_finite()
        && b.is_finite()
        && span.is_finite()
        // Do not try to optimise a poorly resolved native parameter clock.
        && span > 1e-5
        && span > 64.0 * f64::EPSILON * a.abs().max(b.abs())
        && knots[..n].iter().all(|&k| k == a)
        && knots[n..].iter().all(|&k| k == b)
}

fn xyz(p: Point3) -> [f64; 3] { [p.x, p.y, p.z] }

// Enclose the L1 distance from a (possibly rounded dehomogenized) control
// to the point at a chosen ratio q on the exact chord. This bounds Euclidean
// distance without squared lengths, absolute-coordinate interpolation, or
// assuming the nearest-point parameter was computed exactly. All elementary
// arithmetic is widened outward; a non-finite enclosure refuses the shortcut.
fn control_error(p: [f64; 3], a: [f64; 3], b: [f64; 3], q: f64) -> Option<f64> {
    let mut upper = 0.0_f64;
    for k in 0..3 {
        let offset_lo = (p[k].next_down() - a[k]).next_down();
        let offset_hi = (p[k].next_up() - a[k]).next_up();
        let delta = b[k] - a[k];
        let chord_lo = (q * delta.next_down()).next_down();
        let chord_hi = (q * delta.next_up()).next_up();
        let lo = (offset_lo - chord_hi).next_down();
        let hi = (offset_hi - chord_lo).next_up();
        if !(lo.is_finite() && hi.is_finite()) { return None; }
        upper = (upper + lo.abs().max(hi.abs())).next_up();
    }
    upper.is_finite().then_some(upper)
}

fn certified_chord(
    controls: impl Iterator<Item = (Point3, f64)> + Clone,
    tol: f64,
) -> Option<[Point3; 2]> {
    if !(tol.is_finite() && tol > 0.0) { return None; }
    let start = controls.clone().next()?.0;
    let end = controls.clone().last()?.0;
    let (a, b) = (xyz(start), xyz(end));
    let delta = std::array::from_fn::<_, 3, _>(|k| b[k] - a[k]);
    if delta.iter().any(|x| !x.is_finite()) { return None; }
    let axis = (0..3).max_by(|&i, &j| delta[i].abs().total_cmp(&delta[j].abs()))?;
    if delta[axis] == 0.0 { return None; }
    let sign = delta[axis].signum();
    let mut prev_hi: Option<f64> = None;
    let (mut wmin, mut wmax) = (f64::INFINITY, 0.0_f64);
    for (p, w) in controls {
        // Extreme weights retain the original path, even if their mathematical
        // hull would be valid. No negative-weight convex-hull assumption.
        if !(1e-100..=1e100).contains(&w) { return None; }
        wmin = wmin.min(w);
        wmax = wmax.max(w);
        let p = xyz(p);
        if p.iter().any(|x| !x.is_finite()) { return None; }
        let coordinate = sign * p[axis];
        if prev_hi.is_some_and(|hi| coordinate.next_down() < hi) { return None; }
        prev_hi = Some(coordinate.next_up());
        let q = (p[axis] - a[axis]) / delta[axis];
        if !(0.0..=1.0).contains(&q) || control_error(p, a, b, q)? >= tol {
            return None;
        }
    }
    if wmax / wmin > 256.0 { return None; }
    Some([start, end])
}

pub(super) fn polynomial(c: &BSplineCurve<Point3>, range: (f64, f64), tol: f64) -> Option<[Point3; 2]> {
    let points = c.control_points();
    if !bezier_range(c.knot_vec().as_slice(), points.len(), range) { return None; }
    let ends = certified_chord(points.iter().copied().map(|p| (p, 1.0)), tol)?;
    // The old path exposes the evaluator's actual endpoint bits/values. Do
    // not substitute a hull endpoint if the evaluation disagrees.
    let actual = [c.subs(range.0), c.subs(range.1)];
    (actual == ends).then_some(actual)
}

pub(super) fn rational(c: &NurbsCurve<Vector4>, range: (f64, f64), tol: f64) -> Option<[Point3; 2]> {
    let points = c.control_points();
    if !bezier_range(c.knot_vec().as_slice(), points.len(), range) { return None; }
    let ends = certified_chord(
        points.iter().map(|h| (Point3::new(h.x / h.w, h.y / h.w, h.z / h.w), h.w)),
        tol,
    )?;
    let actual = [c.subs(range.0), c.subs(range.1)];
    (actual == ends).then_some(actual)
}
