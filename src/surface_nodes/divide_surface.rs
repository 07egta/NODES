//! Grouped Divide Surface outputs for the future named-port evaluator.
//! The legacy point-count node and its serialized inputs remain unchanged.
use crate::engine::cancelled;
use crate::surface_kernel::{ExactSurface, Surface};

/// UV convention is explicit because the surface kernel evaluates normalized
/// parameters even for NURBS with non-unit knot domains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridParameters {
    Normalized,
    Native,
}

/// All three lanes have the same length and index order: U outer, V inner.
/// Normals and UVs use the current engine's XYZ tuple convention (UV.z = 0).
#[derive(Debug, PartialEq)]
pub struct GridOutputs {
    pub points: Vec<[f64; 3]>,
    pub normals: Vec<[f64; 3]>,
    pub parameters: Vec<[f64; 3]>,
}

fn point_count(segments: f64) -> Result<usize, String> {
    // Validate before converting: Rust's float-to-integer cast saturates.
    // Keep the same bounded division range as the existing node adapter.
    if !(1. ..=32.).contains(&segments) || segments.fract() != 0. {
        return Err("U/V分割数は1〜32の整数にしてください。".into());
    }
    Ok(segments as usize + 1)
}

fn parameter_domain(
    surface: &Surface,
    parameters: GridParameters,
) -> Result<[[f64; 2]; 2], String> {
    if parameters == GridParameters::Normalized {
        return Ok(surface.domain());
    }
    // Read the existing exact representation, not the preview mesh.
    // Closed-U NURBS cannot currently export an exact form; propagate the
    // error rather than label normalized UVs as native coordinates.
    match surface.exact_form()? {
        ExactSurface::Nurbs {
            nu,
            nv,
            pu,
            pv,
            ku,
            kv,
            ..
        } => Ok([[ku[pu], ku[nu]], [kv[pv], kv[nv]]]),
        _ => Ok(surface.domain()),
    }
}

fn parameter([lo, hi]: [f64; 2], t: f64) -> f64 {
    if t == 0. {
        lo
    } else if t == 1. {
        hi
    } else {
        lo * (1. - t) + hi * t
    }
}

/// Divide by segment counts, including both endpoints of each axis.
///
/// A regular grid contains (U+1)*(V+1) tuples in every lane. Closed seams
/// are retained as separate parameter samples even when positions coincide.
/// If evaluation, normal calculation, or cancellation fails, return an
/// error for the entire group rather than publishing mismatched lanes.
/// Native mode exposes NURBS knot coordinates; analytic surfaces use the
/// kernel's unit domain. This does not change the kernel's evaluation domain.
pub fn divide(
    surface: &Surface,
    u_segments: f64,
    v_segments: f64,
    parameters: GridParameters,
    stop: &dyn Fn() -> bool,
) -> Result<GridOutputs, String> {
    cancelled(stop)?;
    let nu = point_count(u_segments)?;
    let nv = point_count(v_segments)?;
    let [u_domain, v_domain] = parameter_domain(surface, parameters)?;
    let count = nu * nv;
    let mut outputs = GridOutputs {
        points: Vec::with_capacity(count),
        normals: Vec::with_capacity(count),
        parameters: Vec::with_capacity(count),
    };
    for i in 0..nu {
        let u = i as f64 / (nu - 1) as f64;
        for j in 0..nv {
            cancelled(stop)?;
            let v = j as f64 / (nv - 1) as f64;
            let point = surface.evaluate(u, v)?.point;
            // Use the kernel's normal API, including analytic sphere poles.
            let normal = surface.normal(u, v)?;
            let uv = [parameter(u_domain, u), parameter(v_domain, v), 0.];
            if uv.iter().any(|x| !x.is_finite()) {
                return Err("曲面のパラメータ区間が無効です。".into());
            }
            outputs.points.push(point);
            outputs.normals.push(normal);
            outputs.parameters.push(uv);
        }
    }
    cancelled(stop)?;
    Ok(outputs)
}
