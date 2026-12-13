//! Geometry-derived, face-local normal sampling. No stored attributes or display code.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use super::{EdgeMap, P, Stop, add, cross, dot, edge_map, mul, raw_check, sub, tick};
use crate::engine::cancelled;
use crate::model::Mesh;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct FaceNormal {
    area: P,
    unit: P,
}

fn direction(v: P) -> Option<P> {
    let scale = v.iter().fold(0.0_f64, |s, x| s.max(x.abs()));
    if !scale.is_finite() || scale == 0.0 {
        return None;
    }
    let scaled = v.map(|x| x / scale);
    let length = scaled[0].hypot(scaled[1]).hypot(scaled[2]);
    (length.is_finite() && length > 0.0).then(|| scaled.map(|x| x / length))
}

/// Read-only, reusable sampler for indexed triangles. Corner normals are the
/// normalized sum of oriented double-area vectors in the selected corner's
/// connected smooth fan. Only oppositely directed two-face edge uses can join
/// a fan; boundary, non-manifold and degenerate edges are barriers. Coincident
/// positions with different indices are never welded.
///
/// The crease angle is explicit (degrees); no display or attribute state is
/// inferred. A smooth fan is a connected component, not a comparison with
/// only the query face. A crease ending at a vertex may share that vertex's
/// normal if a smooth path around the fan still connects both sides.
pub struct MeshNormalSampler<'a> {
    mesh: &'a Mesh,
    faces: Vec<Option<FaceNormal>>,
    edges: EdgeMap,
    crease_radians: f64,
}

impl<'a> MeshNormalSampler<'a> {
    /// Validate the geometry and prepare face normals and existing edge uses.
    /// Undefined face normals are retained as barriers, not repaired.
    pub fn new(mesh: &'a Mesh, crease_degrees: f64, stop: Stop<'_>) -> Result<Self, String> {
        if !crease_degrees.is_finite() || !(0.0..=180.0).contains(&crease_degrees) {
            return Err("折れ目角度は 0〜180 度で指定してください。".into());
        }
        cancelled(stop)?;
        raw_check(mesh, stop)?;
        let mut faces = Vec::with_capacity(mesh.triangles.len());
        for (index, t) in mesh.triangles.iter().enumerate() {
            tick(index, stop)?;
            let [a, b, c] = t.map(|v| mesh.vertices[v as usize]);
            let area = cross(sub(b, a), sub(c, a));
            faces.push(direction(area).map(|unit| FaceNormal { area, unit }));
        }
        let edges = edge_map(&mesh.triangles, stop)?;
        cancelled(stop)?;
        Ok(Self {
            mesh,
            faces,
            edges,
            crease_radians: crease_degrees.to_radians(),
        })
    }

    fn smooth(&self, a: usize, b: usize) -> bool {
        let (Some(a), Some(b)) = (self.faces[a], self.faces[b]) else {
            return false;
        };
        let c = cross(a.unit, b.unit);
        let sine = c[0].hypot(c[1]).hypot(c[2]);
        sine.atan2(dot(a.unit, b.unit)) <= self.crease_radians + 1e-12
    }

    fn corner_normal(&self, face: usize, vertex: u32, stop: Stop<'_>) -> Result<P, String> {
        let mut visited = BTreeSet::from([face]);
        let mut stack = vec![face];
        let mut steps = 0;
        while let Some(current) = stack.pop() {
            tick(steps, stop)?;
            steps += 1;
            for &other in &self.mesh.triangles[current] {
                if other == vertex {
                    continue;
                }
                let key = (vertex.min(other), vertex.max(other));
                let Some(uses) = self.edges.get(&key) else {
                    continue;
                };
                let [a, b] = uses.as_slice() else {
                    continue;
                };
                if a.from != b.to || a.to != b.from {
                    continue;
                }
                let next = if a.face == current {
                    b.face
                } else if b.face == current {
                    a.face
                } else {
                    continue;
                };
                if !visited.contains(&next) && self.smooth(current, next) {
                    visited.insert(next);
                    stack.push(next);
                }
            }
        }
        // Deterministic original face order: both sides of a smooth edge
        // accumulate the identical fan even when queried from different faces.
        let mut sum = [0.0; 3];
        for (i, f) in visited.into_iter().enumerate() {
            tick(i, stop)?;
            if let Some(n) = self.faces[f] {
                sum = add(sum, n.area);
            }
        }
        direction(sum).ok_or_else(|| "頂点法線を定義できません。".into())
    }

    /// Sample a unit normal at barycentric weights (1-u-v, u, v) in the
    /// original triangle order. Only a 1e-12 roundoff excess on u+v is
    /// tolerated (clamp the first weight to zero and renormalize).
    /// Undefined faces or cancelling normals return an error; no artificial
    /// +Z direction, sign repair or coordinate welding is performed.
    pub fn sample(&self, face: usize, u: f64, v: f64, stop: Stop<'_>) -> Result<P, String> {
        cancelled(stop)?;
        let t = self
            .mesh
            .triangles
            .get(face)
            .ok_or("面の番号が範囲外です。")?;
        if self.faces[face].is_none() {
            return Err("面の法線を定義できません。".into());
        }
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) || u + v > 1.0 + 1e-12 {
            return Err("三角形の重心座標が範囲外です。".into());
        }
        let weights = [(1.0 - (u + v)).max(0.0), u, v];
        let total = weights.iter().sum::<f64>();
        let mut sum = [0.0; 3];
        for (&vertex, weight) in t.iter().zip(weights) {
            if weight != 0.0 {
                let n = self.corner_normal(face, vertex, stop)?;
                sum = add(sum, mul(n, weight / total));
            }
        }
        cancelled(stop)?;
        direction(sum).ok_or_else(|| "補間法線を定義できません。".into())
    }
}
