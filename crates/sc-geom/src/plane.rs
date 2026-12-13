use serde::{Deserialize, Serialize};

use crate::{Vec2, Vec3};

/// A sketch plane: an origin and two orthonormal in-plane axes. The normal is `x × y`.
///
/// World point of sketch point `(u, v)` = `origin + u·x + v·y`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plane {
    pub origin: Vec3,
    #[serde(rename = "x_dir")]
    pub x: Vec3,
    #[serde(rename = "y_dir")]
    pub y: Vec3,
}

impl Plane {
    /// Top: sketch x = +X, y = +Y, normal +Z.
    pub const XY: Plane = Plane { origin: Vec3::ZERO, x: Vec3::X, y: Vec3::Y };
    /// Front: sketch x = +X, y = −Z, normal +Y.
    pub const XZ: Plane = Plane { origin: Vec3::ZERO, x: Vec3::X, y: Vec3::new(0.0, 0.0, -1.0) };
    /// Right: sketch x = +Y, y = +Z, normal +X.
    pub const YZ: Plane = Plane { origin: Vec3::ZERO, x: Vec3::Y, y: Vec3::Z };

    /// Plane through `origin` with the given axes, re-orthonormalised. `None` if degenerate.
    /// In addition to the existing length threshold, reject axes whose angular sine is
    /// at most 1e-9, independent of the magnitude of the second axis.
    pub fn new(origin: Vec3, x: Vec3, y: Vec3) -> Option<Plane> {
        let x = x.normalized()?;
        if !y.is_finite() {
            return None;
        }
        let scale = y.x.abs().max(y.y.abs()).max(y.z.abs());
        if scale == 0.0 {
            return None;
        }
        let direction = y / scale;
        // This is dimensionless, unlike the absolute length guard in normalized().
        if x.cross(direction).len() <= 1e-9 * direction.len() {
            return None;
        }
        let n = x.cross(y).normalized()?;
        let y = n.cross(x).normalized()?;
        origin.is_finite().then_some(Plane { origin, x, y })
    }

    /// Plane through `origin` with normal `n` (in-plane axes chosen deterministically).
    pub fn from_normal(origin: Vec3, n: impl Into<Vec3>) -> Option<Plane> {
        let n = n.into().normalized()?;
        // Horizontal planes keep world X as sketch x; others use the horizontal direction Z × n.
        let cand = if n.dot(Vec3::Z).abs() > 0.9 { Vec3::X } else { Vec3::Z.cross(n) };
        let x = (cand - n * cand.dot(n)).normalized()?;
        Plane::new(origin, x, n.cross(x))
    }

    /// The same plane seen from its other side: a half turn about the sketch x axis (y
    /// reversed), or about the y axis (x reversed) when `about_y`. Still right-handed.
    pub fn flipped(&self, about_y: bool) -> Plane {
        if about_y { Plane { x: -self.x, ..*self } } else { Plane { y: -self.y, ..*self } }
    }

    /// Named origin plane: `XY`, `XZ`, `YZ` (case-insensitive).
    pub fn named(name: &str) -> Option<Plane> {
        match name.to_ascii_uppercase().as_str() {
            "XY" | "TOP" => Some(Plane::XY),
            "XZ" | "FRONT" => Some(Plane::XZ),
            "YZ" | "RIGHT" => Some(Plane::YZ),
            _ => None,
        }
    }

    pub fn normal(&self) -> Vec3 {
        self.x.cross(self.y)
    }
    pub fn to_world(&self, p: Vec2) -> Vec3 {
        self.origin + self.x * p.x + self.y * p.y
    }
    pub fn dir_to_world(&self, d: Vec2) -> Vec3 {
        self.x * d.x + self.y * d.y
    }
    pub fn to_local(&self, p: Vec3) -> Vec2 {
        let d = p - self.origin;
        Vec2::new(d.dot(self.x), d.dot(self.y))
    }
    /// Signed distance of `p` above the plane (along the normal).
    pub fn height(&self, p: Vec3) -> f64 {
        (p - self.origin).dot(self.normal())
    }
    /// The plane moved along its normal by `d`.
    pub fn offset(&self, d: f64) -> Plane {
        Plane { origin: self.origin + self.normal() * d, ..*self }
    }
    /// Intersection of the ray `o + t·dir` with the plane (t may be negative).
    /// The ordinary near-parallel threshold is angular, independent of direction length.
    /// A finite fused result can still be recovered if an individual displacement would
    /// overflow before adding the origin.
    pub fn intersect_ray(&self, o: Vec3, dir: Vec3) -> Option<Vec3> {
        let n = self.normal();
        if !self.origin.is_finite() || !o.is_finite() || !dir.is_finite() || !n.is_finite() {
            return None;
        }
        // The line does not depend on the magnitude of its direction. Scale
        // first to keep both the dot product and the parameter well conditioned
        // even for large or subnormal direction vectors.
        let scale = dir.x.abs().max(dir.y.abs()).max(dir.z.abs());
        if scale == 0.0 {
            return None;
        }
        let scaled_dir = dir / scale;
        let den = scaled_dir.dot(n);
        if !den.is_finite() || den == 0.0 {
            return None;
        }
        let offset = (self.origin - o).dot(n);
        let (dir, t) = if den.abs() >= 1e-12 * scaled_dir.len() {
            (scaled_dir, offset / den)
        } else {
            // Rescaling can make the parameter unrepresentable even when a
            // fused coordinate update can cancel an overflowing displacement.
            // Keep this exception specific to that cancellation; ordinary
            // near-parallel intersections still use the angular rejection.
            let original_den = dir.dot(n);
            if !original_den.is_finite() || original_den == 0.0 {
                return None;
            }
            let t = offset / original_den;
            if !t.is_finite() || (dir * t).is_finite() {
                return None;
            }
            (dir, t)
        };
        if !t.is_finite() {
            return None;
        }
        let p = Vec3::new(dir.x.mul_add(t, o.x), dir.y.mul_add(t, o.y), dir.z.mul_add(t, o.z));
        p.is_finite().then_some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersection_is_invariant_to_direction_scale_and_sign() {
        let plane = Plane::XY.offset(7.0);
        let origin = Vec3::new(0.0, 1.0, 3.0);
        let direction = Vec3::new(2.0, 4.0, 1.0);
        let expected = Some(Vec3::new(8.0, 17.0, 7.0));
        let subnormal = f64::from_bits(1);
        for magnitude in [subnormal, 2f64.powi(-500), 2f64.powi(-42), 1.0, 2f64.powi(500)] {
            assert_eq!(plane.intersect_ray(origin, direction * magnitude), expected, "scale {magnitude:e}");
            assert_eq!(plane.intersect_ray(origin, direction * -magnitude), expected, "scale {magnitude:e}");
        }
        let expected = Vec3::new(9.0, 4.0, -2.0);
        let tilted = Plane::new(expected, Vec3::X, Vec3::new(0.0, 3.0, 4.0)).unwrap();
        let origin = expected - direction * 2.0;
        let point = tilted.intersect_ray(origin, direction * 2f64.powi(-200)).unwrap();
        assert!(point.dist(expected) < 1e-13);
    }

    #[test]
    fn angular_cutoff_preserves_fused_overflow_cancellation() {
        let max = f64::MAX;
        for sign in [-1.0, 1.0] {
            let origin = Vec3::new(-max * sign, 0.0, -2.0);
            let direction = Vec3::new(max * sign, 0.0, 1.0);
            for scale in [2f64.powi(-500), 0.5, 1.0] {
                let expected = Some(Vec3::new(max * sign, 0.0, 0.0));
                assert_eq!(Plane::XY.intersect_ray(origin, direction * scale), expected);
                assert_eq!(Plane::XY.intersect_ray(origin, direction * -scale), expected);
                assert!(Plane::XY.intersect_ray(Vec3::new(0.0, 0.0, -2.0), direction * scale).is_none());
            }
        }
    }

    #[test]
    fn near_parallel_rejection_is_angular_and_nonfinite_inputs_stay_invalid() {
        let plane = Plane::XY.offset(7.0);
        let origin = Vec3::new(0.0, 1.0, 3.0);
        for magnitude in [2f64.powi(-42), 1.0, 2f64.powi(12)] {
            assert!(plane.intersect_ray(origin, Vec3::X * magnitude).is_none());
            assert!(plane.intersect_ray(origin, Vec3::new(1.0, 0.0, 2f64.powi(-45)) * magnitude).is_none());
            let p = plane.intersect_ray(origin, Vec3::new(1.0, 0.0, 2f64.powi(-38)) * magnitude).unwrap();
            assert_eq!(p, Vec3::new(2f64.powi(40), 1.0, 7.0));
        }
        assert!(plane.intersect_ray(origin, Vec3::ZERO).is_none());
        assert!(plane.intersect_ray(origin, Vec3::new(f64::NAN, 0.0, 1.0)).is_none());
        assert!(plane.intersect_ray(Vec3::new(f64::INFINITY, 0.0, 0.0), Vec3::Z).is_none());
    }
}
