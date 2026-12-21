//! 2D offset of planar curves (XY-parallel plane) with round joins and arcs.
//! Offsetting and self-intersection removal use cavalier_contours (MIT OR Apache-2.0, pure Rust).
//! Sign: a positive distance is to the left of the curve direction in XY, the same convention as
//! the existing 「XY 折れ線オフセット（近似）」 node. Output arcs are sampled at most 1 degree apart
//! (chord error below 0.0002 of the arc radius); the joins are not stored as exact NURBS arcs.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use crate::curve_geometry::{CurveGeometry, NurbsCurve};
use crate::engine::cancelled;
use crate::model::{Curve, Value};
use cavalier_contours::polyline::{PlineOffsetOptions, PlineSource, PlineSourceMut, Polyline};
use std::sync::Arc;

type R<T> = Result<T, String>;

/// Largest number of offsets one node call produces.
pub const MAX_OFFSETS: usize = 64;
/// Largest number of input points accepted.
const MAX_INPUT_POINTS: usize = 100_000;
/// Largest number of output points for all offsets together.
const MAX_OUTPUT_POINTS: usize = 2_000_000;
/// Largest absolute distance, in the model's length unit.
const MAX_DISTANCE: f64 = 1e9;
/// Largest angle between neighbouring sampled points on an arc (radians).
const ARC_STEP: f64 = std::f64::consts::PI / 180.;
/// Bulges smaller than this are straight segments.
const LINE_BULGE: f64 = 1e-12;
/// Largest height difference, in the plane's Z, for an input to count as planar.
const PLANE_EPS: f64 = 1e-8;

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
    let points = input_points(curve)?;
    if distance == 0. {
        return Ok(vec![Value::Curve(Arc::new(curve.clone()))]);
    }
    let z = points[0][2];
    let mut source = Polyline::new();
    if curve.closed {
        source = Polyline::new_closed();
    }
    for p in &points {
        source.add(p[0], p[1], 0.);
    }
    let options = PlineOffsetOptions {
        handle_self_intersects: true,
        ..Default::default()
    };
    let mut out = Vec::new();
    let mut total = 0usize;
    for k in 1..=count as usize {
        cancelled(cancel)?;
        let offset = distance * k as f64;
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

/// Checks the input is finite, has at least two points (three when closed), lies in one plane
/// parallel to XY, and drops a closing point that repeats the first one.
fn input_points(curve: &Curve) -> R<Vec<[f64; 3]>> {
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
    let z = points[0][2];
    if points.iter().any(|p| (p[2] - z).abs() > PLANE_EPS) {
        return Err("XYに平行な平面内の曲線だけに対応しています。".into());
    }
    Ok(points)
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
    let min = if closed { 3 } else { 2 };
    if points.len() < min {
        return Ok(None);
    }
    let nurbs = NurbsCurve::polyline(points.clone(), closed)?;
    Ok(Some(Value::Curve(Arc::new(Curve {
        points,
        closed,
        geometry: Some(CurveGeometry::nurbs(nurbs)),
    }))))
}
