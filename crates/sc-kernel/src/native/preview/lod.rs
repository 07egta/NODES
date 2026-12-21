//! A bounded, sampled LOD policy for provisional display only. The shared
//! body-wide detail keeps all uses of a boundary edge at the same sample count.
//! Neither the policy nor its sampled errors certify continuous trim error.
use super::{Body, Result, checkpoint, curve_safe, invalid, native_preview_mesh_cancellable, surface_safe};
use solidcraft_geom::{Mesh, Vec3};
use truck_modeling::{self as mt, BoundedCurve, ParametricCurve, ParametricSurface};

const LEVELS: [usize; 4] = [1, 2, 4, 8];
const MAX_PROBES: usize = 100_000;
const COARSEN: f64 = 0.65;

/// Disposable preview and its diagnostics, never an export or picking certificate.
pub struct AdaptivePreview {
    pub mesh: Mesh,
    pub detail: usize,
    /// Maximum sampled chord deviation in pixels, or None if a parameter range
    /// was unavailable. Does not bound unsampled curvature or trimmed triangles.
    pub sampled_error_px: Option<f64>,
    pub probes: usize,
}

/// Choose the coarsest sampled detail meeting the requested screen error. The
/// caller supplies world units per pixel at the object (a conservative estimate
/// across the body for perspective views), and the previous detail for the same
/// body/viewport. Refine immediately; coarsen only below 65% of the target.
/// At the highest detail an above-target or unknown error is reported explicitly.
/// Cancellation should include a deadline and the scene's revision; adoption
/// must independently recheck that revision. No exact-body cache is modified.
pub fn native_adaptive_preview_mesh(
    body: &Body,
    world_per_pixel: f64,
    target_px: f64,
    previous_detail: Option<usize>,
    remaining: &mut usize,
    cancelled: impl Fn() -> bool,
) -> Result<AdaptivePreview> {
    crate::guard("adaptive native preview", || {
        checkpoint(&cancelled)?;
        if body.mesh.is_some() || !world_per_pixel.is_finite() || world_per_pixel <= 0.0 || !target_px.is_finite() || target_px <= 0.0 {
            return Err(invalid("adaptive preview inputs"));
        }
        if *remaining == 0 {
            return Err(invalid("preview allocation budget"));
        }
        let mut probes = 0;
        for detail in LEVELS {
            let error = body_error(body, detail, &mut probes, &cancelled)?.map(|e| e / world_per_pixel).filter(|e| e.is_finite());
            // Missing parameter domains will not become known at finer detail.
            // Use the fixed maximum once and explicitly report unknown error.
            let detail = if error.is_none() { LEVELS[LEVELS.len() - 1] } else { detail };
            if detail == LEVELS[LEVELS.len() - 1] || acceptable(detail, previous_detail, error, target_px) {
                let mesh = native_preview_mesh_cancellable(body, detail, remaining, &cancelled)?;
                checkpoint(&cancelled)?;
                return Ok(AdaptivePreview { mesh, detail, sampled_error_px: error, probes });
            }
        }
        Err(invalid("no preview detail"))
    })
}

fn acceptable(detail: usize, previous_detail: Option<usize>, error: Option<f64>, target_px: f64) -> bool {
    let threshold = if previous_detail.is_some_and(|previous| detail < previous) { target_px * COARSEN } else { target_px };
    error.is_some_and(|e| e <= threshold)
}

fn sample(evaluate: impl FnOnce() -> mt::Point3, probes: &mut usize, cancelled: &impl Fn() -> bool) -> Result<Vec3> {
    checkpoint(cancelled)?;
    if *probes >= MAX_PROBES {
        return Err(invalid("preview probe budget"));
    }
    *probes += 1;
    let p = evaluate();
    checkpoint(cancelled)?;
    let p = Vec3::new(p.x, p.y, p.z);
    if !p.is_finite() {
        return Err(invalid("nonfinite LOD sample"));
    }
    Ok(p)
}

fn lerp(a: f64, b: f64, i: usize, n: usize) -> f64 {
    let t = i as f64 / n as f64;
    a * (1.0 - t) + b * t
}

fn sag(a: Vec3, m: Vec3, b: Vec3) -> f64 {
    m.dist(a * 0.5 + b * 0.5)
}

fn body_error(body: &Body, detail: usize, probes: &mut usize, cancelled: &impl Fn() -> bool) -> Result<Option<f64>> {
    let mut error = 0.0_f64;
    // Bound traversal as well as sampling: a very large body of flat faces
    // otherwise does no probes at all. Leave the fixed preview unchanged.
    let mut items = 0usize;
    for face in body.solid.face_iter() {
        checkpoint(cancelled)?;
        items += 1;
        if items > MAX_PROBES {
            return Err(invalid("preview traversal budget"));
        }
        let surface = face.surface();
        if !surface_safe(&surface, 0) {
            return Err(invalid("preview surface complexity"));
        }
        if !matches!(surface, mt::Surface::Plane(_)) {
            let (Some((u0, u1)), Some((v0, v1))) = surface.try_range_tuple() else { return Ok(None) };
            if ![u0, u1, v0, v1].iter().all(|x| x.is_finite()) || u0 >= u1 || v0 >= v1 {
                return Ok(None);
            }
            // Twice the grid resolution to include edge midpoints and diagonal
            // centres. Reuse all probes within the grid (at most 33 * 33).
            let n = detail * 4;
            let stride = n + 1;
            let mut points = Vec::with_capacity(stride * stride);
            for i in 0..=n {
                for j in 0..=n {
                    points.push(sample(|| surface.subs(lerp(u0, u1, i, n), lerp(v0, v1, j, n)), probes, cancelled)?);
                }
            }
            let at = |i: usize, j: usize| points[i * stride + j];
            for i in (0..n).step_by(2) {
                for j in (0..n).step_by(2) {
                    let a = at(i, j);
                    let b = at(i + 2, j);
                    let c = at(i, j + 2);
                    let d = at(i + 2, j + 2);
                    let m = at(i + 1, j + 1);
                    for e in [
                        sag(a, at(i + 1, j), b),
                        sag(c, at(i + 1, j + 2), d),
                        sag(a, at(i, j + 1), c),
                        sag(b, at(i + 2, j + 1), d),
                        sag(a, m, d),
                        sag(b, m, c),
                    ] {
                        error = error.max(e);
                    }
                }
            }
        }
        for wire in face.absolute_boundaries() {
            checkpoint(cancelled)?;
            items += 1;
            if items > MAX_PROBES {
                return Err(invalid("preview traversal budget"));
            }
            for edge in wire {
                checkpoint(cancelled)?;
                items += 1;
                if items > MAX_PROBES {
                    return Err(invalid("preview traversal budget"));
                }
                let curve = edge.oriented_curve();
                if !curve_safe(&curve, 0) {
                    return Err(invalid("preview curve complexity"));
                }
                if matches!(curve, mt::Curve::Line(_)) {
                    continue;
                }
                let (a, b) = curve.range_tuple();
                let n = detail * 8;
                let mut points = Vec::with_capacity(n + 1);
                for i in 0..=n {
                    let t = lerp(a, b, i, n);
                    points.push(sample(
                        || match &curve {
                            mt::Curve::IntersectionCurve(c) => c.leader().subs(t),
                            _ => curve.subs(t),
                        },
                        probes,
                        cancelled,
                    )?);
                }
                for i in (0..n).step_by(2) {
                    error = error.max(sag(points[i], points[i + 1], points[i + 2]));
                }
            }
        }
    }
    checkpoint(cancelled)?;
    if !error.is_finite() {
        return Err(invalid("nonfinite LOD error"));
    }
    Ok(Some(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn refinement_is_immediate_and_coarsening_has_hysteresis() {
        assert!(acceptable(2, Some(1), Some(0.9), 1.0));
        assert!(!acceptable(2, Some(1), Some(1.01), 1.0));
        assert!(!acceptable(2, Some(4), Some(0.8), 1.0));
        assert!(acceptable(2, Some(4), Some(0.65), 1.0));
        assert!(!acceptable(2, None, None, 1.0));
    }

    #[test]
    fn exhausted_or_cancelled_probe_never_evaluates_geometry() {
        let calls = Cell::new(0);
        let evaluate = || {
            calls.set(calls.get() + 1);
            mt::Point3::new(0.0, 0.0, 0.0)
        };
        let mut probes = MAX_PROBES;
        assert!(sample(evaluate, &mut probes, &|| false).is_err());
        assert_eq!(calls.get(), 0);
        assert_eq!(probes, MAX_PROBES);
        probes = 0;
        assert!(sample(evaluate, &mut probes, &|| true).is_err());
        assert_eq!(calls.get(), 0);
        assert_eq!(probes, 0);
    }
}
