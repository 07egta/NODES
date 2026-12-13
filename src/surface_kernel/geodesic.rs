//! Initial-value geodesics. Length is measured on the original parametric
//! surface. This is not a shortest-path solver between two endpoints.
use super::{
    Curve, Geometry, Point3, R, Surface, add, check_cancel, cross, dot, fail, mul, norm, sub, uv,
};

const MAX_POINTS: usize = 8192;

// Exact spherical exponential map. Use the sagitta to choose the sample
// count without subtracting the cosine of a very small angle from one.
// The ambient formula remains regular even while passing through a UV pole.
fn great_circle(
    start: Point3,
    tangent: Point3,
    radius: f64,
    length: f64,
    tol: f64,
    stop: &dyn Fn() -> bool,
) -> R<Curve> {
    let angle = length / radius;
    let max_angle = (4. * (0.5 * tol / radius).sqrt().min(1.).asin()).min(0.25);
    let count = (angle / max_angle).ceil().max(1.);
    if count >= MAX_POINTS as f64 {
        return fail("測地線の点数が上限を超えます。距離を短くするか許容差を広げてください。");
    }
    let mut points = vec![start];
    let count = count as usize;
    for i in 1..=count {
        check_cancel(stop)?;
        let (s, c) = (angle * (i as f64 / count as f64)).sin_cos();
        points.push(add(mul(start, c), mul(tangent, radius * s)));
    }
    Ok(Curve {
        points,
        closed: false,
        geometry: None,
    })
}
