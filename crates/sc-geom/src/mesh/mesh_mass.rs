//! Closed indexed mesh integration. No mesh cloning, welding, or adjacency cache.
use std::collections::HashMap;

use super::{MassProperties, Mesh};
use crate::Vec3;

const BLOCK: usize = 4096;
const PARALLEL_MIN: usize = 131_072;
const MAX_WORKERS: usize = 8;
const N: usize = 12;

// det, |det|, first moments (unscaled), six symmetric second moments, area.
// Neumaier addition also retains a small contribution when a large opposite
// contribution cancels. Blocks are merged in triangle order, not finish order.
#[derive(Clone, Copy, Default)]
struct Sums {
    sum: [f64; N],
    correction: [f64; N],
}

impl Sums {
    #[inline]
    fn add(&mut self, i: usize, x: f64) {
        let s = self.sum[i];
        let t = s + x;
        self.correction[i] += if s.abs() >= x.abs() { (s - t) + x } else { (x - t) + s };
        self.sum[i] = t;
    }

    fn merge(&mut self, other: Self) {
        for (i, (s, c)) in other.sum.into_iter().zip(other.correction).enumerate() {
            self.add(i, s);
            self.add(i, c);
        }
    }

    fn values(self) -> [f64; N] {
        std::array::from_fn(|i| self.sum[i] + self.correction[i])
    }
}

/// Use a power of two so scaling ordinary represented coordinates introduces
/// no additional rounding (apart from subnormal/overflow limits).
fn power_of_two(extent: f64) -> f64 {
    f64::from_bits((extent.to_bits() & 0x7ff0_0000_0000_0000).max(f64::MIN_POSITIVE.to_bits()))
}

/// Only a closed consistently oriented shell may use a shifted reference.
/// The temporary table records two direction bits per *undirected* edge; it
/// is not a mesh adjacency index and is dropped before numerical integration.
fn prepare(mesh: &Mesh) -> Option<(Vec3, f64)> {
    let origin = mesh.tri(mesh.triangles.first()?)?[0];
    if !origin.is_finite() {
        return None;
    }
    let mut edges: HashMap<u64, u8> = HashMap::new();
    edges.try_reserve(mesh.triangles.len().saturating_mul(3) / 2).ok()?;
    let mut pending = 0usize;
    let mut extent = 0.0_f64;
    for t in &mesh.triangles {
        let points = mesh.tri(t)?;
        for p in points {
            let q = p - origin;
            if !q.is_finite() {
                return None;
            }
            extent = extent.max(q.x.abs()).max(q.y.abs()).max(q.z.abs());
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if a == b {
                return None;
            }
            let (lo, hi, direction) = if a < b { (a, b, 1u8) } else { (b, a, 2u8) };
            let key = (u64::from(lo) << 32) | u64::from(hi);
            let state = edges.entry(key).or_default();
            if *state & direction != 0 {
                return None;
            }
            if *state == 0 {
                pending += 1;
            } else {
                pending -= 1;
            }
            *state |= direction;
        }
    }
    if pending != 0 || extent == 0.0 {
        return None;
    }
    Some((origin, power_of_two(extent)))
}

#[inline]
fn product(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, s: f64, t: f64) -> f64 {
    a * b + c * d + e * f + s * t
}

fn integrate_block<const AREA: bool>(positions: &[Vec3], triangles: &[[u32; 3]], origin: Vec3, inv: f64) -> Sums {
    let mut out = Sums::default();
    for &[ia, ib, ic] in triangles {
        // prepare() has checked every index; the shared slices cannot change.
        let (pa, pb, pc) = (positions[ia as usize], positions[ib as usize], positions[ic as usize]);
        let a = (pa - origin) * inv;
        // Form the triangle edges before shifting to a potentially distant
        // origin. This avoids subtracting two already rounded local points.
        let normal = ((pb - pa) * inv).cross((pc - pa) * inv);
        if AREA {
            out.add(11, 0.5 * normal.len());
        }
        let det = a.dot(normal);
        if det == 0.0 {
            continue;
        }
        let b = (pb - origin) * inv;
        let c = (pc - origin) * inv;
        let s = a + b + c;
        out.add(0, det);
        out.add(1, det.abs());
        out.add(2, det * s.x);
        out.add(3, det * s.y);
        out.add(4, det * s.z);
        // Integrate only the six unique entries of the symmetric tensor.
        // det/120 is applied once after reduction, not once per component.
        out.add(5, det * product(a.x, a.x, b.x, b.x, c.x, c.x, s.x, s.x));
        out.add(6, det * product(a.y, a.y, b.y, b.y, c.y, c.y, s.y, s.y));
        out.add(7, det * product(a.z, a.z, b.z, b.z, c.z, c.z, s.z, s.z));
        out.add(8, det * product(a.x, a.y, b.x, b.y, c.x, c.y, s.x, s.y));
        out.add(9, det * product(a.x, a.z, b.x, b.z, c.x, c.z, s.x, s.z));
        out.add(10, det * product(a.y, a.z, b.y, b.z, c.y, c.z, s.y, s.z));
    }
    out
}

fn reduce<const AREA: bool>(mesh: &Mesh, origin: Vec3, scale: f64, workers: usize) -> Sums {
    let inv = 1.0 / scale;
    let block = |triangles: &[[u32; 3]]| integrate_block::<AREA>(&mesh.positions, triangles, origin, inv);
    let blocks = mesh.triangles.len().div_ceil(BLOCK);
    let workers = workers.min(blocks).max(1);
    if workers > 1 {
        // The number and boundaries of blocks are identical for all worker
        // counts; ordered joins make the floating-point result deterministic.
        // Each worker borrows the input and returns only block accumulators.
        let per_worker = blocks.div_ceil(workers) * BLOCK;
        let parallel = std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in mesh.triangles.chunks(per_worker) {
                let block = &block;
                let handle = std::thread::Builder::new().spawn_scoped(scope, move || chunk.chunks(BLOCK).map(block).collect::<Vec<_>>());
                match handle {
                    Ok(handle) => handles.push(handle),
                    Err(_) => return None,
                }
            }
            let mut out = Sums::default();
            for handle in handles {
                for partial in handle.join().ok()? {
                    out.merge(partial);
                }
            }
            Some(out)
        });
        if let Some(out) = parallel {
            return out;
        }
        // Resource-constrained/unsupported thread creation: same serial path.
    }
    let mut out = Sums::default();
    for chunk in mesh.triangles.chunks(BLOCK) {
        out.merge(block(chunk));
    }
    out
}

/// Apply the scale one factor at a time: scale.powi(5) can overflow or
/// underflow even when the final inertia is representable.
fn rescale(mut value: f64, scale: f64, dimension: usize) -> f64 {
    for _ in 0..dimension {
        value *= scale;
    }
    value
}

fn finish<const AREA: bool>(s: Sums, origin: Vec3, scale: f64) -> Option<(MassProperties, f64)> {
    let [v6, abs_det, fx, fy, fz, xx, yy, zz, xy, xz, yz, area] = s.values();
    // Reject zero and unresolved signed cancellation relative to the actual
    // determinant contributions, not a fixed mm^3 threshold.
    if !(v6.is_finite() && abs_det.is_finite() && v6.abs() > 8.0 * f64::EPSILON * abs_det) {
        return None;
    }
    let sign = v6.signum();
    let v = v6.abs() / 6.0;
    let c = Vec3::new(fx / v6, fy / v6, fz / v6) * 0.25;
    let (x, y, z) = (c.x, c.y, c.z);
    let k = sign / 120.0;
    let (xx, yy, zz) = (k * xx - v * x * x, k * yy - v * y * y, k * zz - v * z * z);
    let (xy, xz, yz) = (k * xy - v * x * y, k * xz - v * x * z, k * yz - v * y * z);
    // Do not compute trace - diagonal: this would erase a small transverse
    // moment when the other axis is very long.
    let inertia = [[yy + zz, -xy, -xz], [-xy, xx + zz, -yz], [-xz, -yz, xx + yy]].map(|r| r.map(|m| rescale(m, scale, 5)));
    let volume = rescale(v, scale, 3);
    let centroid = origin + c * scale;
    let area = if AREA { rescale(area, scale, 2) } else { 0.0 };
    if volume > 0.0 && volume.is_finite() && centroid.is_finite() && inertia.iter().flatten().all(|x| x.is_finite()) && area.is_finite() {
        Some((MassProperties { volume, centroid, inertia }, area))
    } else {
        None
    }
}

impl Mesh {
    fn closed_mass<const AREA: bool>(&self) -> Option<(MassProperties, f64)> {
        let (origin, scale) = prepare(self)?;
        let workers = if self.triangles.len() >= PARALLEL_MIN {
            std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_WORKERS)
        } else {
            1
        };
        finish::<AREA>(reduce::<AREA>(self, origin, scale, workers), origin, scale)
    }

    /// Volume, volume centroid and centroidal inertia at unit density.
    /// Requires a closed consistently oriented indexed mesh (weld first).
    /// Returns None for invalid indices, repeated edge directions, nonfinite
    /// results, zero volume or unresolved signed cancellation. Self-loop
    /// edges are rejected. Inward shells and signed cavities retain their
    /// orientation semantics. This is not a self-intersection certificate.
    pub fn mass_properties(&self) -> Option<MassProperties> {
        self.closed_mass::<false>().map(|(mass, _)| mass)
    }

    /// Compute the same closed-mesh mass properties and unsigned surface
    /// area in one numerical pass, after one closure check. The returned
    /// centroid is the volume centroid, not the surface centroid.
    /// Open meshes retain their existing Mesh::measure() contract.
    pub fn mass_properties_with_area(&self) -> Option<(MassProperties, f64)> {
        self.closed_mass::<true>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_reduction_is_independent_of_worker_count() {
        // Deliberately exercise the integration path without allocating a
        // large topology table. Public entry points separately test closure.
        let mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
            triangles: (0..BLOCK * 9 + 13)
                .map(|i| if i % 3 == 0 { [1, 2, 3] } else { [3, 2, 1] })
                .collect(),
            ..Mesh::default()
        };
        let serial = reduce::<true>(&mesh, Vec3::ZERO, 1.0, 1).values();
        for workers in [2, 3, 8] {
            assert_eq!(serial, reduce::<true>(&mesh, Vec3::ZERO, 1.0, workers).values());
        }
    }
}
