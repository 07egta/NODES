//! Explicit, lossless indexed-mesh GPU preparation.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//! Independent Rust implementation. No C++ code, FFI, quantization, welding,
//! or conversion of exact CAD geometry. FIFO counts are estimates, not GPU timings.
use crate::engine::cancelled;
use crate::mesh_tools::{Stop, raw_check, tick};
use crate::model::Mesh;

const BLOCK: usize = 4096;
const MISSING: u32 = u32::MAX;

/// Reorder vertex storage by first index reference. Preserve every vertex,
/// including unused and coincident vertices, and preserve each oriented face
/// in its original position. Vertex identifiers are intentionally remapped.
pub fn optimize_vertex_fetch(mesh: &Mesh, stop: Stop) -> Result<Mesh, String> {
    cancelled(stop)?;
    raw_check(mesh, stop)?;
    let mut remap = vec![MISSING; mesh.vertices.len()];
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    for (i, triangle) in mesh.triangles.iter().enumerate() {
        tick(i, stop)?;
        let mapped = triangle.map(|index| {
            let old = index as usize;
            if remap[old] == MISSING {
                remap[old] = vertices.len() as u32;
                vertices.push(mesh.vertices[old]);
            }
            remap[old]
        });
        triangles.push(mapped);
    }
    // Keep unreferenced vertices, in their original relative order.
    for (i, &vertex) in mesh.vertices.iter().enumerate() {
        tick(i, stop)?;
        if remap[i] == MISSING {
            vertices.push(vertex);
        }
    }
    cancelled(stop)?;
    Ok(Mesh {
        vertices,
        triangles,
    })
}

struct Fifo<const N: usize> {
    resident: Vec<bool>,
    slots: [usize; N],
    cursor: usize,
    misses: usize,
}

impl<const N: usize> Fifo<N> {
    fn new(vertices: usize) -> Self {
        Self {
            resident: vec![false; vertices],
            slots: [usize::MAX; N],
            cursor: 0,
            misses: 0,
        }
    }

    // A hit does not move the entry: this is FIFO, not LRU.
    fn reference(&mut self, v: usize) {
        if self.resident[v] {
            return;
        }
        self.misses += 1;
        let evicted = self.slots[self.cursor];
        if evicted != usize::MAX {
            self.resident[evicted] = false;
        }
        self.resident[v] = true;
        self.slots[self.cursor] = v;
        self.cursor = (self.cursor + 1) % N;
    }
}

fn cache_counts(
    triangles: &[[u32; 3]],
    vertices: usize,
    stop: Stop,
) -> Result<(usize, usize), String> {
    let mut small = Fifo::<16>::new(vertices);
    let mut large = Fifo::<32>::new(vertices);
    for (i, triangle) in triangles.iter().enumerate() {
        tick(i, stop)?;
        for &index in triangle {
            small.reference(index as usize);
            large.reference(index as usize);
        }
    }
    cancelled(stop)?;
    Ok((small.misses, large.misses))
}

/// Average cache misses per triangle for a simulated 16-entry FIFO cache.
/// The empty mesh has a defined ratio of zero. No hardware claim is made.
pub fn cache_miss_ratio(mesh: &Mesh, stop: Stop) -> Result<f64, String> {
    cancelled(stop)?;
    raw_check(mesh, stop)?;
    if mesh.triangles.is_empty() {
        return Ok(0.);
    }
    let (misses, _) = cache_counts(&mesh.triangles, mesh.vertices.len(), stop)?;
    Ok(misses as f64 / mesh.triangles.len() as f64)
}

/// A bounded, deterministic locality heuristic. Sort each block by unordered
/// vertex IDs, without modifying the triangle's actual corner order. Retain
/// the candidate only if both 16- and 32-entry FIFO models are non-worse and
/// at least one improves. Vertex IDs and coordinates are unchanged.
/// Face IDs may change: do not use where external per-face data relies on order.
pub fn optimize_triangle_cache(mesh: &Mesh, stop: Stop) -> Result<Mesh, String> {
    cancelled(stop)?;
    raw_check(mesh, stop)?;
    let original = cache_counts(&mesh.triangles, mesh.vertices.len(), stop)?;
    let mut candidate = mesh.triangles.clone();
    for block in candidate.chunks_mut(BLOCK) {
        cancelled(stop)?;
        // Stable sort keeps the original order of equal keys.
        block.sort_by_key(|triangle| {
            let mut key = *triangle;
            key.sort_unstable();
            key
        });
    }
    let improved = cache_counts(&candidate, mesh.vertices.len(), stop)?;
    let triangles =
        if improved.0 <= original.0 && improved.1 <= original.1 && improved != original {
            candidate
        } else {
            mesh.triangles.clone()
        };
    cancelled(stop)?;
    Ok(Mesh {
        vertices: mesh.vertices.clone(),
        triangles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{NodeKind, Value};
    use std::sync::Arc;

    fn never() -> bool {
        false
    }

    fn interleaved_quads(count: u32) -> Mesh {
        let mut vertices = Vec::new();
        let mut first = Vec::new();
        let mut second = Vec::new();
        for i in 0..count {
            let x = f64::from(i) * 2.;
            let base = i * 4;
            vertices.extend([
                [x, 0., 0.],
                [x + 1., 0., 0.],
                [x + 1., 1., 0.],
                [x, 1., 0.],
            ]);
            first.push([base, base + 1, base + 2]);
            second.push([base, base + 2, base + 3]);
        }
        first.extend(second);
        Mesh {
            vertices,
            triangles: first,
        }
    }

    #[test]
    fn vertex_fetch_preserves_exact_coordinates_and_face_order() {
        let mesh = Mesh {
            vertices: vec![
                [9., 9., 9.],
                [1., 0., 0.],
                [0., 1., 0.],
                [-0., 0., 0.],
                [1., 0., 0.],
            ],
            triangles: vec![[3, 1, 2], [3, 4, 2]],
        };
        let result = optimize_vertex_fetch(&mesh, &never).unwrap();
        assert_eq!(result.triangles, vec![[0, 1, 2], [0, 3, 2]]);
        assert_eq!(result.vertices.len(), mesh.vertices.len());
        assert_eq!(result.vertices[4], mesh.vertices[0]);
        for (old, new) in mesh.triangles.iter().zip(&result.triangles) {
            for i in 0..3 {
                assert_eq!(
                    mesh.vertices[old[i] as usize].map(f64::to_bits),
                    result.vertices[new[i] as usize].map(f64::to_bits)
                );
            }
        }
        assert_eq!(optimize_vertex_fetch(&result, &never).unwrap(), result);
    }

    #[test]
    fn cache_order_improves_interleaved_quads_and_preserves_winding() {
        let mesh = interleaved_quads(40);
        let result = optimize_triangle_cache(&mesh, &never).unwrap();
        assert_eq!(result.vertices, mesh.vertices);
        let mut before = mesh.triangles.clone();
        let mut after = result.triangles.clone();
        before.sort_unstable();
        after.sort_unstable();
        assert_eq!(before, after);
        assert_eq!(cache_miss_ratio(&mesh, &never).unwrap(), 3.);
        assert_eq!(cache_miss_ratio(&result, &never).unwrap(), 2.);
        assert_eq!(optimize_triangle_cache(&mesh, &never).unwrap(), result);
        assert_eq!(optimize_triangle_cache(&result, &never).unwrap(), result);
    }

    #[test]
    fn fifo_hit_does_not_refresh() {
        let mut fifo = Fifo::<2>::new(3);
        for index in [0, 1, 0, 2, 0] {
            fifo.reference(index);
        }
        assert_eq!(fifo.misses, 4);
    }

    #[test]
    fn rejects_bad_indices_and_nonfinite_coordinates_and_cancellation() {
        let mut mesh = interleaved_quads(1);
        mesh.triangles[0][0] = u32::MAX;
        assert!(optimize_triangle_cache(&mesh, &never).is_err());
        assert!(optimize_vertex_fetch(&mesh, &never).is_err());
        assert!(cache_miss_ratio(&mesh, &never).is_err());
        mesh.triangles[0][0] = 0;
        mesh.vertices[0][0] = f64::NAN;
        assert!(optimize_vertex_fetch(&mesh, &never).is_err());
        let mesh = Mesh::default();
        assert_eq!(cache_miss_ratio(&mesh, &never).unwrap(), 0.);
        assert!(cache_miss_ratio(&mesh, &|| true).is_err());
        assert!(optimize_vertex_fetch(&mesh, &|| true).is_err());
        assert!(optimize_triangle_cache(&mesh, &|| true).is_err());
    }

    #[test]
    fn node_registration_and_mesh_only_dispatch() {
        let value = Value::Mesh(Arc::new(interleaved_quads(40)));
        for kind in [
            NodeKind::MeshGpuVertexFetch,
            NodeKind::MeshGpuCacheOptimize,
            NodeKind::MeshGpuCacheMissRatio,
        ] {
            assert!(NodeKind::all().contains(&kind));
            assert_eq!(kind.spec().inputs.len(), 1);
            assert!(crate::gh_gaps2::is_item_kind(kind));
            let result = crate::gh_gaps2::run_item(kind, &[&value], &never).unwrap();
            assert_eq!(result.len(), 1);
            assert!(
                crate::gh_gaps2::run_item(kind, &[&Value::Number(1.)], &never).is_err()
            );
        }
    }
}
