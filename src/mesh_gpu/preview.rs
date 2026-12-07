//! Bounded, preview-only indexed mesh chunks. This module never changes a
//! source Mesh, creates a device, or uploads anything. A renderer must stage
//! all chunks for one revision, then publish atomically or discard on failure.
use crate::model::{MAX_TRIANGLES, Mesh};
use std::collections::HashMap;

pub const MAX_CHUNK_FACES: usize = 16_384;

/// Uniform index-space LOD with exactly min(len, cap) distinct samples.
/// Both endpoints are retained when at least two samples are requested.
/// The quotient/remainder recurrence avoids multiplication overflow and
/// per-sample integer division. This is not geometric error-controlled LOD.
#[derive(Clone, Debug)]
pub struct SampleIndices {
    left: usize,
    index: usize,
    step: usize,
    remainder: usize,
    denominator: usize,
    carry: usize,
}

pub fn sample_indices(len: usize, cap: usize) -> SampleIndices {
    let count = len.min(cap);
    let denominator = count.saturating_sub(1).max(1);
    let span = len.saturating_sub(1);
    SampleIndices {
        left: count,
        index: 0,
        step: span / denominator,
        remainder: span % denominator,
        denominator,
        carry: 0,
    }
}

impl Iterator for SampleIndices {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == 0 {
            return None;
        }
        let index = self.index;
        self.left -= 1;
        if self.left != 0 {
            self.index += self.step;
            if self.carry >= self.denominator - self.remainder {
                self.carry -= self.denominator - self.remainder;
                self.index += 1;
            } else {
                self.carry += self.remainder;
            }
        }
        Some(index)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl ExactSizeIterator for SampleIndices {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewError {
    InvalidBudget,
    InvalidTolerance,
    InvalidIndex,
    NonFinite,
    Precision,
    Degenerate,
    Cancelled,
    Allocation,
}

/// Local f32 positions, tightly packed u32 triangle indices, and source IDs.
/// The CPU origin must remain f64; subtract the view origin before converting
/// to GPU coordinates. The observed error covers position packing only.
#[derive(Debug)]
pub struct PreviewChunk {
    pub origin: [f64; 3],
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub source_vertices: Vec<u32>,
    pub source_faces: Vec<usize>,
    pub max_position_error: f64,
}

impl PreviewChunk {
    /// Logical vertex/index upload bytes, excluding CPU metadata, allocator
    /// overhead, GPU alignment, driver staging, normals, and instance data.
    pub fn upload_bytes(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<[f32; 3]>()
            + self.triangles.len() * std::mem::size_of::<[u32; 3]>()
    }
}

/// Sequential bounded packer; only sampled faces are validated here. No
/// whole-mesh topology guarantee is made. Use the canonical CPU mesh for
/// export, analysis and fallback. Failed/cancelled calls leave the cursor
/// unchanged. Do not retain chunks without an independent consumer budget.
pub struct PreviewStream<'a> {
    mesh: &'a Mesh,
    samples: SampleIndices,
    chunk_faces: usize,
    tolerance: f64,
    reduced: bool,
}

impl<'a> PreviewStream<'a> {
    pub fn new(
        mesh: &'a Mesh,
        face_budget: usize,
        chunk_faces: usize,
        tolerance: f64,
    ) -> Result<Self, PreviewError> {
        if face_budget == 0
            || face_budget > MAX_TRIANGLES
            || !(1..=MAX_CHUNK_FACES).contains(&chunk_faces)
        {
            return Err(PreviewError::InvalidBudget);
        }
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(PreviewError::InvalidTolerance);
        }
        Ok(Self {
            mesh,
            samples: sample_indices(mesh.triangles.len(), face_budget),
            chunk_faces,
            tolerance,
            reduced: mesh.triangles.len() > face_budget,
        })
    }

    pub fn reduced(&self) -> bool {
        self.reduced
    }

    pub fn remaining_faces(&self) -> usize {
        self.samples.len()
    }

    pub fn next_chunk(
        &mut self,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<PreviewChunk>, PreviewError> {
        if stop() {
            return Err(PreviewError::Cancelled);
        }
        let count = self.samples.len().min(self.chunk_faces);
        if count == 0 {
            return Ok(None);
        }
        // Work on a copy so a failed chunk is never partially consumed.
        let mut cursor = self.samples.clone();
        let first = cursor.clone().next().ok_or(PreviewError::InvalidIndex)?;
        let origin = self.vertex(self.mesh.triangles[first][0])?;
        let mut chunk = PreviewChunk {
            origin,
            vertices: Vec::new(),
            triangles: Vec::new(),
            source_vertices: Vec::new(),
            source_faces: Vec::new(),
            max_position_error: 0.0,
        };
        let mut remap = HashMap::<u32, u32>::new();
        // At most three unique vertices per face. All capacities are bounded
        // by MAX_CHUNK_FACES, even for enormous or sparsely indexed inputs.
        let capacity = count * 3;
        remap
            .try_reserve(capacity)
            .map_err(|_| PreviewError::Allocation)?;
        chunk
            .vertices
            .try_reserve_exact(capacity)
            .map_err(|_| PreviewError::Allocation)?;
        chunk
            .source_vertices
            .try_reserve_exact(capacity)
            .map_err(|_| PreviewError::Allocation)?;
        chunk
            .triangles
            .try_reserve_exact(count)
            .map_err(|_| PreviewError::Allocation)?;
        chunk
            .source_faces
            .try_reserve_exact(count)
            .map_err(|_| PreviewError::Allocation)?;
        for (ordinal, face) in cursor.by_ref().take(count).enumerate() {
            if ordinal.is_multiple_of(256) && stop() {
                return Err(PreviewError::Cancelled);
            }
            let indices = self.mesh.triangles[face];
            let mut mapped = [0; 3];
            let mut exact = [[0.0; 3]; 3];
            for (corner, id) in indices.into_iter().enumerate() {
                let p = self.vertex(id)?;
                exact[corner] = p;
                mapped[corner] = if let Some(&index) = remap.get(&id) {
                    index
                } else {
                    let (local, error) = pack(p, origin, self.tolerance)?;
                    let index = chunk.vertices.len() as u32;
                    chunk.max_position_error = chunk.max_position_error.max(error);
                    chunk.vertices.push(local);
                    chunk.source_vertices.push(id);
                    remap.insert(id, index);
                    index
                };
            }
            let before = direction(exact).ok_or(PreviewError::Degenerate)?;
            let after = direction(mapped.map(|i| chunk.vertices[i as usize].map(f64::from)))
                .ok_or(PreviewError::Precision)?;
            // Position tolerance alone must not accept a collapsed or
            // reversed face, even with a deliberately loose tolerance.
            if before.iter().zip(after).map(|(a, b)| a * b).sum::<f64>() <= 0.0 {
                return Err(PreviewError::Precision);
            }
            chunk.triangles.push(mapped);
            chunk.source_faces.push(face);
        }
        if stop() {
            return Err(PreviewError::Cancelled);
        }
        self.samples = cursor;
        Ok(Some(chunk))
    }

    fn vertex(&self, index: u32) -> Result<[f64; 3], PreviewError> {
        let point = *self
            .mesh
            .vertices
            .get(index as usize)
            .ok_or(PreviewError::InvalidIndex)?;
        if point.iter().all(|v| v.is_finite()) {
            Ok(point)
        } else {
            Err(PreviewError::NonFinite)
        }
    }
}

fn norm(p: [f64; 3]) -> f64 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn pack(
    point: [f64; 3],
    origin: [f64; 3],
    tolerance: f64,
) -> Result<([f32; 3], f64), PreviewError> {
    let delta: [f64; 3] = std::array::from_fn(|i| point[i] - origin[i]);
    let packed = delta.map(|v| v as f32);
    if !packed.iter().all(|v| v.is_finite()) {
        return Err(PreviewError::Precision);
    }
    let local_error = norm(std::array::from_fn(|i| f64::from(packed[i]) - delta[i]));
    let world_error = norm(std::array::from_fn(|i| {
        (origin[i] + f64::from(packed[i])) - point[i]
    }));
    let error = local_error.max(world_error);
    if !local_error.is_finite() || !world_error.is_finite() || error > tolerance {
        return Err(PreviewError::Precision);
    }
    Ok((packed, error))
}

/// Normalize each edge first, avoiding unnecessary overflow/underflow in
/// the cross product for very large or small triangles.
fn direction(p: [[f64; 3]; 3]) -> Option<[f64; 3]> {
    let edge = |end: [f64; 3]| {
        let v: [f64; 3] = std::array::from_fn(|i| end[i] - p[0][i]);
        let scale = v.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        (scale.is_finite() && scale > 0.0).then(|| v.map(|x| x / scale))
    };
    let a = edge(p[1])?;
    let b = edge(p[2])?;
    let n = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let length = norm(n);
    (length.is_finite() && length > 0.0).then(|| n.map(|x| x / length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn sampling_matches_integer_oracle_including_overflow_boundary() {
        for len in 0..=256 {
            for cap in 0..=256 {
                let count = len.min(cap);
                let expected: Vec<_> = (0..count)
                    .map(|i| i * len.saturating_sub(1) / count.saturating_sub(1).max(1))
                    .collect();
                assert_eq!(sample_indices(len, cap).collect::<Vec<_>>(), expected);
            }
        }
        let large = sample_indices(usize::MAX, 3).collect::<Vec<_>>();
        assert_eq!(large, [0, (usize::MAX - 1) / 2, usize::MAX - 1]);
        let indices = sample_indices(200_001, 200_000);
        assert_eq!(indices.len(), 200_000);
        assert_eq!(indices.last(), Some(200_000));
    }

    fn square(origin: f64, step: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [origin, origin, 0.0],
                [origin + step, origin, 0.0],
                [origin + step, origin + step, 0.0],
                [origin, origin + step, 0.0],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    }

    #[test]
    fn translated_and_tiny_meshes_preserve_order_and_source_ids() {
        for (origin, step, tolerance) in [(1e12, 0.25, 0.0), (0.0, 1e-20, 1e-26)] {
            let mesh = square(origin, step);
            let mut stream = PreviewStream::new(&mesh, 2, 2, tolerance).unwrap();
            let chunk = stream.next_chunk(&|| false).unwrap().unwrap();
            assert!(!stream.reduced());
            assert_eq!(chunk.source_faces, [0, 1]);
            assert_eq!(chunk.source_vertices, [0, 1, 2, 3]);
            assert_eq!(chunk.triangles, mesh.triangles);
            assert!(chunk.max_position_error <= tolerance);
            assert_eq!(chunk.upload_bytes(), 72);
            for (position, id) in chunk.vertices.iter().zip(chunk.source_vertices) {
                let reconstructed: [f64; 3] =
                    std::array::from_fn(|i| chunk.origin[i] + f64::from(position[i]));
                let p = mesh.vertices[id as usize];
                assert!(norm(std::array::from_fn(|i| reconstructed[i] - p[i])) <= tolerance);
            }
            assert!(stream.next_chunk(&|| false).unwrap().is_none());
        }
    }

    #[test]
    fn bounded_chunks_preserve_sample_sequence() {
        let mut mesh = square(0.0, 1.0);
        mesh.triangles = vec![[0, 1, 2]; 101];
        let mut stream = PreviewStream::new(&mesh, 17, 4, 0.0).unwrap();
        let mut faces = Vec::new();
        assert!(stream.reduced());
        while let Some(chunk) = stream.next_chunk(&|| false).unwrap() {
            assert!(chunk.triangles.len() <= 4);
            assert_eq!(chunk.vertices.len(), 3);
            faces.extend(chunk.source_faces);
        }
        assert_eq!(faces, (0..17).map(|i| i * 100 / 16).collect::<Vec<_>>());
    }

    #[test]
    fn rejects_invalid_and_lossy_inputs_without_advancing() {
        let mut mesh = square(0.0, 1.0);
        mesh.vertices[2] = [1e10 + 1.0, 0.0, 0.0];
        mesh.vertices[1] = [1e10, 0.0, 0.0];
        mesh.vertices[0] = [0.0, 1.0, 0.0];
        let mut stream = PreviewStream::new(&mesh, 2, 1, 100.0).unwrap();
        assert_eq!(
            stream.next_chunk(&|| false).unwrap_err(),
            PreviewError::Precision
        );
        assert_eq!(stream.remaining_faces(), 2);
        mesh.vertices[1] = [f64::NAN, 0.0, 0.0];
        let mut stream = PreviewStream::new(&mesh, 2, 1, 0.0).unwrap();
        assert_eq!(
            stream.next_chunk(&|| false).unwrap_err(),
            PreviewError::NonFinite
        );
        mesh.triangles[0][0] = u32::MAX;
        let mut stream = PreviewStream::new(&mesh, 2, 1, 0.0).unwrap();
        assert_eq!(
            stream.next_chunk(&|| false).unwrap_err(),
            PreviewError::InvalidIndex
        );
        assert!(PreviewStream::new(&mesh, 0, 1, 0.0).is_err());
        assert!(PreviewStream::new(&mesh, 1, MAX_CHUNK_FACES + 1, 0.0).is_err());
        assert!(PreviewStream::new(&mesh, 1, 1, f64::NAN).is_err());
    }

    #[test]
    fn mid_chunk_cancellation_is_retryable() {
        let mut mesh = square(0.0, 1.0);
        mesh.triangles = vec![[0, 1, 2]; 512];
        let mut stream = PreviewStream::new(&mesh, 512, 512, 0.0).unwrap();
        let polls = Cell::new(0);
        assert_eq!(
            stream
                .next_chunk(&|| {
                    polls.set(polls.get() + 1);
                    polls.get() >= 3
                })
                .unwrap_err(),
            PreviewError::Cancelled
        );
        assert_eq!(stream.remaining_faces(), 512);
        let chunk = stream.next_chunk(&|| false).unwrap().unwrap();
        assert_eq!(chunk.source_faces, (0..512).collect::<Vec<_>>());
        assert_eq!(stream.remaining_faces(), 0);
    }

    /// Run separately in release mode; no timing thresholds in ordinary CI.
    #[test]
    #[ignore = "manual preview staging benchmark"]
    fn benchmark_preview_chunks() {
        use std::time::Instant;

        for (width, height) in [(250_u32, 200_u32), (500, 1000)] {
            let mut mesh = Mesh::default();
            for y in 0..=height {
                for x in 0..=width {
                    mesh.vertices.push([
                        1e12 + f64::from(x) * 0.25,
                        -1e12 + f64::from(y) * 0.25,
                        0.0,
                    ]);
                }
            }
            for y in 0..height {
                for x in 0..width {
                    let a = y * (width + 1) + x;
                    let b = a + 1;
                    let d = a + width + 1;
                    let c = d + 1;
                    mesh.triangles.extend([[a, b, c], [a, c, d]]);
                }
            }
            let budget = 200_000;
            let start = Instant::now();
            let mut stream =
                PreviewStream::new(&mesh, budget, MAX_CHUNK_FACES, 0.0).unwrap();
            let mut faces = 0;
            let mut chunks = 0;
            let mut payload = 0;
            let mut peak_payload = 0;
            let mut max_error = 0.0_f64;
            while let Some(chunk) = stream.next_chunk(&|| false).unwrap() {
                faces += chunk.triangles.len();
                chunks += 1;
                payload += chunk.upload_bytes();
                peak_payload = peak_payload.max(chunk.upload_bytes());
                max_error = max_error.max(chunk.max_position_error);
            }
            let elapsed = start.elapsed();
            let old_count = mesh
                .triangles
                .len()
                .div_ceil(mesh.triangles.len().div_ceil(budget).max(1));
            assert_eq!(faces, mesh.triangles.len().min(budget));
            assert_eq!(max_error, 0.0);
            println!(
                "source_faces={} old_sample_count={old_count} sampled_faces={faces} chunks={chunks} cpu_staging_ms={:.3} logical_upload_bytes={payload} peak_chunk_payload_bytes={peak_payload} max_error={max_error}",
                mesh.triangles.len(),
                elapsed.as_secs_f64() * 1000.0
            );
        }
    }
}
