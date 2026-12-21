//! Closed-curve `CurveSplitByPlane`.
//!
//! NODES policy for closed paths:
//! - on-plane visits are classified once per parameter visit, independently of
//!   which side the neighbouring segments occupy;
//! - one isolated contact, or fewer than two usable pieces, returns the original
//!   exact `Value` (this includes an analytic circle tangent to the plane);
//! - if any reconstructed fragment would be discarded at the 1e-9 resolution,
//!   the whole split returns the original exact `Value` instead of a partial one;
//! - usable pieces remove only exact adjacent repeats, so a distinct near-cut
//!   vertex and the exact cut point both survive;
//! - a fully coplanar closed path is a no-op, while a maximal on-plane run in an
//!   otherwise non-coplanar path is a coincident interval whose entry and exit
//!   visits are cut boundaries.
//!
//! This is a NODES decision, not a RhinoCommon parity claim. Sampling uses
//! `curve_plane_sample_path` (distinct vertices, exact-repeat removal) so a
//! near seam does not erase the appended closure. An inconsistent analytic Value
//! stays a no-op instead of receiving a synthetic closure. Cancellation and
//! point limits use the existing shared path.

use super::{MAX_POINTS, P, R, curve_plane_crossing_point, curve_plane_sample_path, dist};
use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::engine::{cancelled, finite_point};
use crate::model::{Curve, Value};
use std::sync::Arc;

pub(super) fn run(
    a: &[&Value],
    c: &Curve,
    axis: usize,
    position: f64,
    stop: &dyn Fn() -> bool,
) -> R<Vec<Value>> {
    cancelled(stop)?;
    let path = curve_plane_sample_path(c, stop)?;
    let original =
        || -> R<Vec<Value>> { Ok(a.first().map(|v| (*v).clone()).into_iter().collect()) };

    // curve_plane_sample_path appends the seam only when the geometry is
    // actually closed and removes only exact repeats. Do not synthesize a
    // closure for an inconsistent analytic Value.
    if path.len() < 3 || path.first() != path.last() {
        return original();
    }
    let m = path.len() - 1;

    let side = |i: usize| -> i8 {
        let d = path[i][axis] - position;
        (d > 0.) as i8 - (d < 0.) as i8
    };

    // Rotate the cyclic scan to an off-plane vertex. A fully coplanar path has
    // no such vertex and is the NODES no-op case.
    let Some(start) = (0..m).find(|&i| side(i) != 0) else {
        return original();
    };

    let mut events: Vec<(P, usize)> = Vec::new();

    // Strict crossings, including the closing segment. A segment with an
    // on-plane endpoint is owned by the visit classifier below, so it is not a
    // strict crossing here.
    for (k, w) in path.windows(2).enumerate() {
        let (fa, fb) = (w[0][axis] - position, w[1][axis] - position);
        if (fa < 0. && fb > 0.) || (fa > 0. && fb < 0.) {
            events.push((curve_plane_crossing_point(w[0], w[1], axis, position), k));
        }
    }

    // Maximal cyclic on-plane runs. Starting at an off-plane vertex makes a run
    // that spans the original seam contiguous in the rotated scan. The segment
    // entering vertex i is i-1 cyclically (m-1 at the seam).
    let entering = |i: usize| (i + m - 1) % m;
    let mut t = 0usize;
    while t < m {
        if side((start + t) % m) != 0 {
            t += 1;
            continue;
        }
        let run_start = t;
        while t < m && side((start + t) % m) == 0 {
            t += 1;
        }
        let run_end = t - 1;
        let first = (start + run_start) % m;
        let last = (start + run_end) % m;
        events.push((path[first], entering(first)));
        if run_end > run_start {
            events.push((path[last], entering(last)));
        }
    }

    // Distinct parameter visits, not coordinate dedup. Events are sorted by the
    // segment that enters the visit so the reconstruction keeps the established
    // 2/4-crossing order and the #1292 seam rejoin.
    events.sort_unstable_by_key(|e| e.1);
    events.dedup_by_key(|e| e.1);
    if events.len() < 2 {
        return original();
    }

    let mut pieces: Vec<Vec<P>> = Vec::new();
    let mut current = vec![path[0]];
    let mut next_hit = 0usize;
    for (k, w) in path.windows(2).enumerate() {
        if let Some((p, seg)) = events.get(next_hit)
            && *seg == k
        {
            current.push(*p);
            pieces.push(std::mem::replace(&mut current, vec![*p]));
            next_hit += 1;
        }
        current.push(w[1]);
    }
    pieces.push(current);

    // Rejoin the head and tail across the original seam. When the seam itself is
    // a cut visit, the final `[seam, seam]` fragment is merged into the head and
    // then removed by exact adjacent-repeat dedup, so the seam stays a boundary.
    let head = pieces.remove(0);
    if let Some(last) = pieces.last_mut() {
        last.extend(head.into_iter().skip(1));
    }

    let mut usable: Vec<Vec<P>> = Vec::new();
    let mut discarded = false;
    for piece in pieces {
        if piece.len() >= 2 && piece.windows(2).any(|w| dist(w[0], w[1]) > 1e-9) {
            usable.push(piece);
        } else {
            discarded = true;
        }
    }
    if discarded || usable.len() < 2 {
        return original();
    }

    let mut out = Vec::new();
    for piece in usable {
        // A piece that cannot be represented exactly (for example one that
        // grows past the point limit by adding its two cut points) must not
        // turn the whole split into a partial result or an error; keep the
        // original exact Value instead.
        let Ok(value) = exact_poly_value(piece) else {
            return original();
        };
        out.push(value);
    }

    // Completeness: consecutive pieces share the exact cut point cyclically, and
    // every piece boundary lies exactly on the plane.
    for (i, value) in out.iter().enumerate() {
        let next = (i + 1) % out.len();
        let Value::Curve(a) = value else {
            return original();
        };
        let Value::Curve(b) = &out[next] else {
            return original();
        };
        let (Some(end), Some(start)) = (a.points.last(), b.points.first()) else {
            return original();
        };
        if end != start
            || a.points.first().is_none_or(|p| p[axis] != position)
            || a.points.last().is_none_or(|p| p[axis] != position)
        {
            return original();
        }
    }
    Ok(out)
}

/// Open output piece with exact adjacent-repeat dedup, followed by the same
/// finite, length and point-count validation as `poly_value`.
fn exact_poly_value(mut points: Vec<P>) -> R<Value> {
    points.dedup();
    if points.iter().any(|p| !finite_point(*p)) {
        return Err("曲線の座標が大きすぎます。".into());
    }
    if points.len() < 2 {
        return Err("この設定では曲線が残りません。値を調整してください。".into());
    }
    if points.len() > MAX_POINTS * 2 {
        return Err("曲線の点が多すぎます。".into());
    }
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.clone(), false)?);
    Ok(Value::Curve(Arc::new(Curve {
        points,
        closed: false,
        geometry: Some(geometry),
    })))
}
