//! Opt-in diagnostic for the existing CPU XPBD distance solver. The solver,
//! its iteration order, and its committed state are not changed.
use super::{bounded, stop};
use crate::xpbd::{Distance, State, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistanceDiagnostics {
    pub constraints: usize,
    pub max_abs_error: f64,
    pub rms_error: f64,
    pub kinetic_energy: f64,
    pub gravitational_potential: f64,
    pub elastic_energy: f64,
}

fn finite(v: Vec3) -> bool {
    v.iter().all(|&x| bounded(x, -1e9, 1e9))
}

/// Measure length residuals for bilateral distance constraints, including
/// hard constraints. Mobile particle mass is the reciprocal of its inverse
/// mass; pinned particles contribute no kinetic/gravitational term. A
/// compliant distance spring stores C²/(2*compliance), a hard constraint
/// has no finite spring-energy term. Gravity potential uses the world origin.
/// Use consistent mass/length/time units. This is not an energy estimate
/// for angle, cable, area, volume, collision, damping or cloth bending goals.
/// Reject overflow instead of returning a misleading finite diagnostic.
pub fn distance_diagnostics(
    state: &State,
    inverse_masses: &[f64],
    distances: &[Distance],
    gravity: Vec3,
    cancel: &dyn Fn() -> bool,
) -> Result<DistanceDiagnostics, String> {
    stop(cancel)?;
    let n = state.positions.len();
    if n > 60_000
        || state.velocities.len() != n
        || inverse_masses.len() != n
        || distances.len() > 300_000
        || !finite(gravity)
    {
        return Err("XPBD 診断の入力数または重力が無効です。".into());
    }
    let mut out = DistanceDiagnostics {
        constraints: distances.len(),
        max_abs_error: 0.,
        rms_error: 0.,
        kinetic_energy: 0.,
        gravitational_potential: 0.,
        elastic_energy: 0.,
    };
    for (i, &w) in inverse_masses.iter().enumerate() {
        if i % 256 == 0 {
            stop(cancel)?;
        }
        let position = state.positions[i];
        let velocity = state.velocities[i];
        if !bounded(w, 0., 1e9) || !finite(position) || !finite(velocity) {
            return Err("XPBD 診断の粒子状態が無効です。".into());
        }
        if w > 0. {
            let mass = w.recip();
            let speed_squared: f64 = velocity.iter().map(|v| v * v).sum();
            let dot: f64 = position.iter().zip(gravity).map(|(p, g)| p * g).sum();
            out.kinetic_energy += 0.5 * mass * speed_squared;
            out.gravitational_potential -= mass * dot;
        }
    }
    let mut sum_squared = 0.;
    for (i, c) in distances.iter().enumerate() {
        if i % 256 == 0 {
            stop(cancel)?;
        }
        if c.a >= n
            || c.b >= n
            || c.a == c.b
            || !bounded(c.rest, 0., 1e9)
            || !bounded(c.compliance, 0., 1e9)
        {
            return Err("XPBD 診断の距離拘束が無効です。".into());
        }
        let a = state.positions[c.a];
        let b = state.positions[c.b];
        let length = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
        let error = (length - c.rest).abs();
        out.max_abs_error = out.max_abs_error.max(error);
        sum_squared += error * error;
        if c.compliance > 0. {
            out.elastic_energy += 0.5 * error * error / c.compliance;
        }
    }
    if !distances.is_empty() {
        out.rms_error = (sum_squared / distances.len() as f64).sqrt();
    }
    if [
        out.max_abs_error,
        out.rms_error,
        out.kinetic_energy,
        out.gravitational_potential,
        out.elastic_energy,
    ]
    .iter()
    .any(|x| !x.is_finite())
    {
        return Err("XPBD 診断のエネルギーが有限値を超えました。".into());
    }
    stop(cancel)?;
    Ok(out)
}
