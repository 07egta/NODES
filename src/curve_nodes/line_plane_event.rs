//! Node-local, oriented-plane Line | Plane compatibility output contract.
//! The existing finite CurveLinePlane node is deliberately not redirected here:
//! it has a persisted origin/normal input and cannot represent plane roll.

use super::straight;
use crate::curve_geometry::{self as cg, Point3};
use crate::model::{Curve, Value};

/// A single infinite-line crossing, with Grasshopper PLX output order P, t, uv.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinePlaneEvent {
    pub point: Point3,
    pub t: f64,
    pub uv: Point3,
}

impl LinePlaneEvent {
    /// Separate typed outputs, not three items in one Point tree.
    pub fn values(self) -> [Value; 3] {
        [
            Value::Point(self.point),
            Value::Number(self.t),
            Value::Point(self.uv),
        ]
    }
}

fn finite(p: Point3) -> bool {
    p.into_iter().all(f64::is_finite)
}

/// Solve with the actual oriented plane axes. The line parameter is normalized
/// to the supplied endpoints (0 at a, 1 at b), and is never clamped.
/// Parallel disjoint lines return None. Coincident lines, invalid geometry,
/// and nonrepresentable results return an error; no partial outputs escape.
/// The tolerance is a distance, used for coincidence and residual checking,
/// not a cutoff on the line/plane angle.
pub fn intersect_line_plane(
    a: Point3,
    b: Point3,
    origin: Point3,
    x_axis: Point3,
    y_axis: Point3,
    tolerance: f64,
) -> Result<Option<LinePlaneEvent>, String> {
    if ![a, b, origin, x_axis, y_axis].into_iter().all(finite)
        || !tolerance.is_finite()
        || tolerance < 0.
    {
        return Err("直線・平面または許容距離が無効です。".into());
    }
    const FRAME_EPS: f64 = 1e-12;
    let xx = cg::dot(x_axis, x_axis);
    let yy = cg::dot(y_axis, y_axis);
    let xy = cg::dot(x_axis, y_axis);
    if (xx - 1.).abs() > FRAME_EPS || (yy - 1.).abs() > FRAME_EPS || xy.abs() > FRAME_EPS {
        return Err("平面には直交する単位X/Y軸が必要です。".into());
    }
    let normal = cg::unit(cg::cross(x_axis, y_axis))?;
    let direction = cg::sub(b, a);
    let delta = cg::sub(origin, a);
    if !finite(direction) || !finite(delta) || direction == [0.; 3] {
        return Err("直線の長さまたは座標差が無効です。".into());
    }
    let den = cg::dot(normal, direction);
    let height = cg::dot(normal, delta);
    if !den.is_finite() || !height.is_finite() {
        return Err("直線・平面の内積が表現範囲外です。".into());
    }
    if den == 0. {
        return if height.abs() <= tolerance {
            Err("直線が平面に重複しており、一意の交点がありません。".into())
        } else {
            Ok(None)
        };
    }
    let t = height / den;
    if !t.is_finite() || (t == 0. && height != 0.) {
        return Err("交点パラメータが表現範囲外です。".into());
    }
    let point = std::array::from_fn(|i| t.mul_add(direction[i], a[i]));
    let offset = cg::sub(point, origin);
    if !finite(point) || !finite(offset) {
        return Err("交点座標が表現範囲外です。".into());
    }
    let scale = offset.into_iter().map(f64::abs).fold(0., f64::max);
    let residual = cg::dot(normal, offset);
    if !residual.is_finite() || residual.abs() > tolerance.max(32. * f64::EPSILON * scale) {
        return Err("交点の平面残差が許容範囲外です。".into());
    }
    // Solve the 2x2 Gram system so tiny accepted frame roundoff does not
    // introduce an avoidable cross-axis error into the local coordinates.
    let det = xx * yy - xy * xy;
    let px = cg::dot(offset, x_axis);
    let py = cg::dot(offset, y_axis);
    let uv = [(yy * px - xy * py) / det, (xx * py - xy * px) / det, 0.];
    if !finite(uv) {
        return Err("平面UV座標が表現範囲外です。".into());
    }
    Ok(Some(LinePlaneEvent { point, t, uv }))
}

/// Adapter for the existing curve representation. Only actual two-endpoint
/// straight geometry is accepted by the existing straight-line extractor.
pub fn curve_line_plane_outputs(
    curve: &Curve,
    origin: Point3,
    x_axis: Point3,
    y_axis: Point3,
    tolerance: f64,
) -> Result<Option<[Value; 3]>, String> {
    let (a, b) = straight(curve)?;
    Ok(intersect_line_plane(a, b, origin, x_axis, y_axis, tolerance)?.map(LinePlaneEvent::values))
}
