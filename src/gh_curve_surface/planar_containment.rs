//! Opt-in point containment in the contour's own plane.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! The robust sign is exact for the represented projected coordinates, not a
//! certification of arbitrary NURBS, the inferred plane, or rounding in projection.

use super::{MAX_POINTS, P, R, cancelled, cross, dot, sub};
use crate::model::Curve;
use crate::robust_geometry::orient2d;
use std::cmp::Ordering;

type P2 = [f64; 2];

fn norm(v: P) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

fn finite(v: P) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn divide(v: P, by: f64) -> P {
    v.map(|x| x / by)
}

/// Read the active native line spans, not a possibly stale display polyline.
/// Degree-one rational spans with positive weights are straight segments.
/// Repeated interior knots may be discontinuities; do not bridge them.
fn contour(c: &Curve, tolerance: f64, stop: &dyn Fn() -> bool) -> R<Vec<P>> {
    let mut points = if let Some(gm) = &c.geometry {
        let nb = gm
            .as_nurbs()
            .filter(|nb| nb.degree() == 1)
            .ok_or("任意平面モードは折れ線・連続な次数 1 の曲線のみ対応します。")?;
        let [a, b] = gm.domain();
        let (lo, hi) = (a.min(b), a.max(b));
        let [native_lo, native_hi] = nb.domain();
        if lo < native_lo || hi > native_hi || lo == hi {
            return Err("曲線の有効区間が無効です。".into());
        }
        if nb.knots().windows(2).any(|w| {
            w[0] == w[1]
                && w[0] > native_lo
                && w[0] < native_hi
                && w[0] >= lo
                && w[0] <= hi
        }) {
            return Err("不連続な曲線は領域として判定できません。".into());
        }
        let mut parameters = vec![lo];
        parameters.extend(nb.knots().iter().copied().filter(|t| *t > lo && *t < hi));
        parameters.push(hi);
        if parameters.len() > MAX_POINTS * 2 {
            return Err("輪郭の点が多すぎます。".into());
        }
        if a > b {
            parameters.reverse();
        }
        let mut path = Vec::with_capacity(parameters.len());
        for t in parameters {
            cancelled(stop)?;
            path.push(nb.point(t)?);
        }
        let gap = norm(sub(path[0], path[path.len() - 1]));
        if !gap.is_finite() || gap > tolerance {
            return Err("曲線端の隙間が許容差を超えています。".into());
        }
        // A nonzero seam within tolerance is closed by the final-to-first edge.
        path
    } else {
        if c.points.len() > MAX_POINTS * 2 {
            return Err("輪郭の点が多すぎます。".into());
        }
        // Legacy closed polylines store the closing edge implicitly.
        c.points.clone()
    };
    if points.iter().any(|p| !finite(*p)) {
        return Err("輪郭に非有限座標があります。".into());
    }
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    if points.len() < 3 {
        return Err("領域には 3 点以上の輪郭が必要です。".into());
    }
    Ok(points)
}

struct Frame {
    origin: P,
    span: f64,
    x: P,
    y: P,
    normal: P,
    tol: f64,
}

impl Frame {
    /// Work relative to a contour vertex, with uniform scaling by the longest
    /// baseline. Select a second direction by maximum perpendicular distance,
    /// not signed polygon area (which can vanish for a valid bow-tie).
    fn new(points: &[P], tolerance: f64, stop: &dyn Fn() -> bool) -> R<Self> {
        let origin = points[0];
        let mut span = 0.;
        let mut baseline = [0.; 3];
        for &p in points {
            cancelled(stop)?;
            let d = sub(p, origin);
            let length = norm(d);
            if !length.is_finite() {
                return Err("輪郭の座標範囲が大きすぎます。".into());
            }
            if length > span {
                span = length;
                baseline = d;
            }
        }
        if span <= tolerance || span == 0. {
            return Err("輪郭が許容差内で退化しています。".into());
        }
        let x = divide(baseline, span);
        let tol = tolerance / span;
        let mut height = 0.;
        let mut normal = [0.; 3];
        for &p in points {
            cancelled(stop)?;
            let candidate = cross(x, divide(sub(p, origin), span));
            let h = norm(candidate);
            if h > height {
                height = h;
                normal = candidate;
            }
        }
        // Numerically ill-conditioned planes cannot support reliable projection.
        if height <= tol.max(32. * f64::EPSILON) {
            return Err("輪郭が一直線に近く、安定した平面を決められません。".into());
        }
        let normal = divide(normal, height);
        let y = cross(normal, x);
        Ok(Self {
            origin,
            span,
            x,
            y,
            normal,
            tol,
        })
    }

    fn project(&self, p: P) -> R<(P2, f64)> {
        let d = divide(sub(p, self.origin), self.span);
        let q = [dot(d, self.x), dot(d, self.y), dot(d, self.normal)];
        if !finite(q) {
            return Err("平面への投影が数値範囲を超えています。".into());
        }
        Ok(([q[0], q[1]], q[2].abs()))
    }
}

fn on_edge(a: P2, b: P2, q: P2, tol: f64, sign: Ordering) -> bool {
    // Exclude distant points before evaluating the closest-point distance.
    if (0..2).any(|i| q[i] < a[i].min(b[i]) - tol || q[i] > a[i].max(b[i]) + tol) {
        return false;
    }
    if sign == Ordering::Equal
        && (0..2).all(|i| q[i] >= a[i].min(b[i]) && q[i] <= a[i].max(b[i]))
    {
        return true;
    }
    if tol == 0. {
        return false;
    }
    let d = [b[0] - a[0], b[1] - a[1]];
    let r = [q[0] - a[0], q[1] - a[1]];
    let len = d[0].hypot(d[1]);
    if len == 0. {
        return r[0].hypot(r[1]) <= tol;
    }
    let u = [d[0] / len, d[1] / len];
    let t = (r[0] * u[0] + r[1] * u[1]).clamp(0., len);
    (r[0] - t * u[0]).hypot(r[1] - t * u[1]) <= tol
}

/// 0 outside, 1 on a traced edge, 2 inside. The winding rule handles
/// self-crossing and repeated traversals. Boundary classification intentionally
/// refers to the supplied contour, not the regularized boundary of a Boolean.
pub(super) fn locate(
    c: &Curve,
    point: P,
    tolerance: f64,
    nonzero: bool,
    stop: &dyn Fn() -> bool,
) -> R<u8> {
    if !tolerance.is_finite() || tolerance < 0. || !finite(point) {
        return Err("許容差または点の座標が無効です。".into());
    }
    let points = contour(c, tolerance, stop)?;
    let frame = Frame::new(&points, tolerance, stop)?;
    let mut polygon = Vec::with_capacity(points.len());
    for p in points {
        cancelled(stop)?;
        let (uv, height) = frame.project(p)?;
        if height > frame.tol {
            return Err("輪郭が平面許容差を超えています。".into());
        }
        polygon.push(uv);
    }
    let (q, height) = frame.project(point)?;
    if height > frame.tol {
        return Ok(0);
    }
    let mut winding = 0_i32;
    for (i, &a) in polygon.iter().enumerate() {
        cancelled(stop)?;
        let b = polygon[(i + 1) % polygon.len()];
        let crosses = (a[1] > q[1]) != (b[1] > q[1]);
        let near_box = (0..2).all(|k| {
            q[k] >= a[k].min(b[k]) - frame.tol && q[k] <= a[k].max(b[k]) + frame.tol
        });
        if !crosses && !near_box {
            continue;
        }
        let sign = orient2d(a, b, q)
            .ok_or("輪郭の向きを判定できません。")?
            .sign;
        if near_box && on_edge(a, b, q, frame.tol, sign) {
            return Ok(1);
        }
        // Half-open crossings count a vertex once; horizontal edges do not cross.
        if a[1] <= q[1] && b[1] > q[1] && sign == Ordering::Greater {
            winding += 1;
        } else if b[1] <= q[1] && a[1] > q[1] && sign == Ordering::Less {
            winding -= 1;
        }
    }
    let inside = if nonzero {
        winding != 0
    } else {
        winding % 2 != 0
    };
    Ok(if inside { 2 } else { 0 })
}
