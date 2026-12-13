//! Typed, node-local surface orientation results.
//!
//! These are not graph Value variants or registered multi-output ports.
//! Preserve the existing exact surface representation and legacy node IDs.

use crate::surface_kernel::{ExactSurface, Surface};

/// A native parameter interval, not an ordinary pair of scalar graph items.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceInterval {
    pub start: f64,
    pub end: f64,
}

/// Transpose Surface's S/U/V outputs. The domains are native knot intervals;
/// Surface::evaluate still uses normalized UV in [0, 1].
#[derive(Clone, Debug, PartialEq)]
pub struct TransposeSurfaceOutputs {
    pub surface: Surface,
    pub u: SurfaceInterval,
    pub v: SurfaceInterval,
}

/// Flip's S/R outputs. R is true only when the orientation was changed.
#[derive(Clone, Debug, PartialEq)]
pub struct FlipSurfaceOutputs {
    pub surface: Surface,
    pub flipped: bool,
}

fn check_cancel(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        return Err("計算を停止しました。".into());
    }
    Ok(())
}

/// Swap the parameter axes through the existing exact kernel and return
/// both native intervals. Unsupported representations remain errors.
pub fn transpose_surface(
    surface: &Surface,
    stop: &dyn Fn() -> bool,
) -> Result<TransposeSurfaceOutputs, String> {
    check_cancel(stop)?;
    let surface = surface.transposed()?;
    let (u, v) = match surface.exact_form()? {
        ExactSurface::Plane { .. } => {
            let unit = SurfaceInterval { start: 0., end: 1. };
            (unit, unit)
        }
        ExactSurface::Nurbs {
            nu,
            nv,
            pu,
            pv,
            ku,
            kv,
            ..
        } => (
            SurfaceInterval {
                start: ku[pu],
                end: ku[nu],
            },
            SurfaceInterval {
                start: kv[pv],
                end: kv[nv],
            },
        ),
        _ => return Err("この曲面の元のUV領域は未対応です。".into()),
    };
    check_cancel(stop)?;
    Ok(TransposeSurfaceOutputs { surface, u, v })
}

/// Without a guide, reverse the normal through exact UV transposition.
/// With a guide, compare the normals at the normalized chart centers.
/// This is a deliberately documented local policy, not a claim about
/// Grasshopper's sampling algorithm. Near-perpendicular normals are ambiguous.
/// A transpose swaps the UV chart; it does not mirror the geometry.
/// Rotational or closed-U surfaces that cannot be transposed are refused
/// when a flip is needed; they may still be returned unchanged.
pub fn flip_surface(
    surface: &Surface,
    guide: Option<&Surface>,
    stop: &dyn Fn() -> bool,
) -> Result<FlipSurfaceOutputs, String> {
    check_cancel(stop)?;
    let flipped = if let Some(guide) = guide {
        let n = surface.normal(0.5, 0.5)?;
        let g = guide.normal(0.5, 0.5)?;
        let dot: f64 = n.into_iter().zip(g).map(|(a, b)| a * b).sum();
        if !dot.is_finite() || dot.abs() <= 1e-12 {
            return Err("ガイドの法線と直交するため反転を決定できません。".into());
        }
        dot < 0.
    } else {
        true
    };
    check_cancel(stop)?;
    let surface = if flipped {
        surface.transposed()?
    } else {
        surface.clone()
    };
    check_cancel(stop)?;
    Ok(FlipSurfaceOutputs { surface, flipped })
}
