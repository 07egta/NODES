//! Bounded sampled approximation for moved trim edges, shared by Offset Surface and Thicken.
//! This is not a continuous error certificate: the target itself uses the source face's normal
//! and numerical parameter projection. Analytic edge transforms never enter this module.

use crate::body::from_p3;
use crate::{KernelError, Result};
use solidcraft_geom::Vec3;
use truck_modeling::{self as mt, ParametricCurve};

// Start at the previous 33 interpolation points. At most 129 controls enter the dense solve.
const START_INTERVALS: usize = 32;
const MAX_INTERVALS: usize = 128;
const CHECKS_PER_INTERVAL: usize = 4;

/// The interpolation routine uses uniform parameters on [0, 1], so comparisons at the same
/// parameter measure pointwise error, not an optimistically small closest-point distance.
/// Keep the original endpoint parameters and reuse dyadic target samples between refinements.
/// A secondary thirds check avoids common aliasing on dyadic sample grids. Neither grid proves
/// the error between all samples; a failed or non-finite check must not produce a successful fit.
pub(super) fn fit(mut target: impl FnMut(f64) -> Result<Vec3>, tolerance: f64) -> Result<mt::BSplineCurve<mt::Point3>> {
    if !(tolerance.is_finite() && tolerance > 0.0) {
        return Err(KernelError::Invalid("offset edge: tolerance must be positive and finite".into()));
    }
    let finite_target = |p: Vec3| {
        if p.is_finite() { Ok(p) } else { Err(KernelError::Invalid("offset edge: non-finite target point".into())) }
    };
    let mut intervals = START_INTERVALS;
    let mut previous: Vec<Vec3> = Vec::new();
    loop {
        let steps = intervals * CHECKS_PER_INTERVAL;
        let mut samples = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let p = if !previous.is_empty() && i.is_multiple_of(2) {
                previous[i / 2]
            } else {
                finite_target(target(i as f64 / steps as f64)?)?
            };
            samples.push(p);
        }
        let points: Vec<_> = samples.iter().step_by(CHECKS_PER_INTERVAL).copied().collect();
        let curve = crate::build::interpolate_cubic(&points).ok_or_else(|| KernelError::Failed("offset edge: cubic interpolation".into()))?;
        let error = |t: f64, p: Vec3| -> Result<f64> {
            let e = from_p3(curve.subs(t)).dist(p);
            if e.is_finite() { Ok(e) } else { Err(KernelError::Failed("offset edge: non-finite fit residual".into())) }
        };
        let mut worst = 0.0f64;
        for (i, p) in samples.iter().enumerate() {
            worst = worst.max(error(i as f64 / steps as f64, *p)?);
        }
        if worst <= tolerance {
            for i in 0..intervals {
                for fraction in [1.0 / 3.0, 2.0 / 3.0] {
                    let t = (i as f64 + fraction) / intervals as f64;
                    worst = worst.max(error(t, finite_target(target(t)?)?)?);
                }
            }
            if worst <= tolerance {
                return Ok(curve);
            }
        }
        if intervals == MAX_INTERVALS {
            return Err(KernelError::Invalid(format!(
                "offset edge: sampled residual {worst:.6e} mm exceeds tolerance {tolerance:.6e} mm after {intervals} intervals"
            )));
        }
        previous = samples;
        intervals *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mt::BoundedCurve;

    #[test]
    fn smooth_edge_preserves_endpoints_and_uses_initial_resolution() {
        let target = |t: f64| Ok(Vec3::new(10.0 * t, 3.0 * t * t, -2.0));
        let c = fit(target, 1e-8).unwrap();
        assert_eq!(c.control_points().len(), START_INTERVALS + 1);
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            assert!(from_p3(c.subs(t)).dist(target(t).unwrap()) <= 1e-8);
        }
    }

    #[test]
    fn quartic_edge_refines_and_agrees_with_independent_dense_oracle() {
        let target = |t: f64| Ok(Vec3::new(t, 100.0 * t.powi(4), 0.0));
        let tolerance = 1e-5;
        let c = fit(target, tolerance).unwrap();
        assert!(c.control_points().len() > START_INTERVALS + 1);
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            assert!(from_p3(c.subs(t)).dist(target(t).unwrap()) <= tolerance);
        }
    }

    #[test]
    fn aliased_oscillation_is_not_accepted_as_a_straight_edge() {
        let mut evaluations = 0;
        let err = fit(
            |t| {
                evaluations += 1;
                Ok(Vec3::new(t, (128.0 * std::f64::consts::TAU * t).sin(), 0.0))
            },
            1e-3,
        )
        .unwrap_err();
        assert!(err.to_string().contains("sampled residual"), "{err}");
        // At most 513 dyadic samples plus two thirds checks per interval at every level.
        assert!(evaluations <= MAX_INTERVALS * CHECKS_PER_INTERVAL + 1 + 2 * (32 + 64 + 128));
    }

    #[test]
    fn invalid_target_and_tolerance_are_rejected() {
        assert!(fit(|_| Ok(Vec3::ZERO), f64::NAN).is_err());
        let err = fit(|t| Ok(Vec3::new(t, if t == 1.0 / 128.0 { f64::NAN } else { 0.0 }, 0.0)), 1e-3).unwrap_err();
        assert!(err.to_string().contains("non-finite target"), "{err}");
    }

    #[test]
    fn signed_sphere_trim_edges_match_analytic_radial_offset() {
        let body = crate::sphere(Vec3::ZERO, 10.0).unwrap();
        let face = body.solid.face_iter().next().unwrap();
        let tolerance = 0.01;
        let mover = super::super::FaceMover::new(face, &[-0.5, 0.5], tolerance).unwrap();
        for edge in face.edge_iter() {
            let original = edge.curve();
            let (t0, t1) = original.range_tuple();
            for d in [-0.5, 0.5] {
                let fitted = mover.curve(&original, d).unwrap();
                let (a, b) = fitted.range_tuple();
                for i in 0..=257 {
                    let t = f64::from(i) / 257.0;
                    let expected = from_p3(original.subs(t0 + (t1 - t0) * t)) * (1.0 + d / 10.0);
                    let actual = from_p3(fitted.subs(a + (b - a) * t));
                    assert!(actual.dist(expected) <= tolerance, "distance {d}, parameter {t}");
                }
            }
        }
    }
}
