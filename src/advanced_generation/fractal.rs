//! Finite-iteration Mandelbulb classification and an approximate mesh.
//! The escape estimate is neither a signed distance nor a certified bound.

use crate::engine::cancelled;
use crate::model::Mesh;

const MAX_ITERATIONS: usize = 32;
const MAX_RESOLUTION: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MandelbulbSample {
    Escaped {
        estimate: f64,
    },
    /// The iteration budget was exhausted; actual interior is not certified.
    NotEscaped,
}

fn validate_iterations(iterations: usize) -> Result<(), String> {
    if !(1..=MAX_ITERATIONS).contains(&iterations) {
        return Err("Mandelbulb の反復数は1～32です。".into());
    }
    Ok(())
}

/// Power-eight Mandelbulb, with bailout radius 2 and a fixed iteration budget.
/// Coordinates are dimensionless, limited to the cube [-4, 4]^3.
pub fn mandelbulb_sample(
    point: [f64; 3],
    iterations: usize,
    stop: &dyn Fn() -> bool,
) -> Result<MandelbulbSample, String> {
    cancelled(stop)?;
    validate_iterations(iterations)?;
    if point.iter().any(|v| !(-4. ..=4.).contains(v)) {
        return Err("Mandelbulb の評価位置が範囲外です。".into());
    }
    let mut z = point;
    let mut derivative = 1.;
    for step in 0..=iterations {
        cancelled(stop)?;
        let r = z[0].hypot(z[1]).hypot(z[2]);
        if r > 2. {
            let estimate = 0.5 * r * r.ln() / derivative;
            if !estimate.is_finite() || estimate <= 0. {
                return Err("Mandelbulb の距離推定が無効です。".into());
            }
            return Ok(MandelbulbSample::Escaped { estimate });
        }
        if step == iterations {
            break;
        }
        derivative = 8. * r.powi(7) * derivative + 1.;
        if r == 0. {
            z = point;
            continue;
        }
        let theta = 8. * (z[2] / r).clamp(-1., 1.).acos();
        let phi = 8. * z[1].atan2(z[0]);
        let (st, ct) = theta.sin_cos();
        let (sp, cp) = phi.sin_cos();
        let radius = r.powi(8);
        z = [
            point[0] + radius * st * cp,
            point[1] + radius * st * sp,
            point[2] + radius * ct,
        ];
    }
    Ok(MandelbulbSample::NotEscaped)
}

/// Mesh the finite-iteration escape classification on a bounded uniform grid.
/// A +/-1 occupancy proxy is used, not the unsigned distance estimate.
/// Reuses the existing scalar-field mesher; no claim of an exact or watertight
/// fractal, convergence, or topology preservation across resolutions.
pub fn mandelbulb_mesh(
    iterations: usize,
    resolution: usize,
    scale: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    cancelled(stop)?;
    validate_iterations(iterations)?;
    if !(8..=MAX_RESOLUTION).contains(&resolution) || !(0.1..=100.).contains(&scale) {
        return Err("Mandelbulb の分解能は8～48、尺度は0.1～100 mmです。".into());
    }
    crate::implicit::mesh_field(
        2. * scale,
        resolution,
        |p| {
            let point = p.map(|v| v / scale);
            match mandelbulb_sample(point, iterations, stop)? {
                MandelbulbSample::Escaped { .. } => Ok(1.),
                MandelbulbSample::NotEscaped => Ok(-1.),
            }
        },
        stop,
    )
}
