//! Exact local updates for area-weighted mesh vertex normals.
//! This is not the viewport's separate crease-aware corner-normal algorithm.
use super::{P, Stop, add, finite, raw_check, tick, tri_normal, unit};
use crate::engine::cancelled;
use crate::model::Mesh;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Number of face contributions and vertex normals actually recomputed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NormalUpdate {
    pub faces: usize,
    pub vertices: usize,
    pub rebuilt: bool,
    /// Ordered affected IDs for a partial update. On rebuild all IDs are dirty.
    pub face_ids: Vec<usize>,
    pub vertex_ids: Vec<usize>,
}

/// One immutable mesh snapshot, its face contributions, and face incidence.
/// No caller-provided revision is trusted. Coordinate bits and ordered triangle
/// indices are compared, including signed zero and repeated triangle corners.
pub struct MeshNormalCache {
    mesh: Arc<Mesh>,
    faces: Vec<P>,
    incident: Vec<Vec<usize>>,
    normals: Vec<P>,
}

impl MeshNormalCache {
    pub fn new(mesh: Arc<Mesh>, stop: Stop<'_>) -> Result<Self, String> {
        cancelled(stop)?;
        raw_check(&mesh, stop)?;
        let mut faces = Vec::with_capacity(mesh.triangles.len());
        let mut incident = vec![Vec::new(); mesh.vertices.len()];
        let mut sums = vec![[0.; 3]; mesh.vertices.len()];
        for (i, &triangle) in mesh.triangles.iter().enumerate() {
            tick(i, stop)?;
            let face = tri_normal(&mesh.vertices, triangle);
            faces.push(face);
            for v in triangle {
                incident[v as usize].push(i);
                sums[v as usize] = add(sums[v as usize], face);
            }
        }
        for (i, sum) in sums.iter_mut().enumerate() {
            tick(i, stop)?;
            *sum = unit(*sum).unwrap_or([0.; 3]);
        }
        cancelled(stop)?;
        Ok(Self {
            mesh,
            faces,
            incident,
            normals: sums,
        })
    }

    pub fn mesh(&self) -> &Arc<Mesh> {
        &self.mesh
    }

    pub fn normals(&self) -> &[P] {
        &self.normals
    }

    /// Validate before use, then recompute only changed face contributions and
    /// affected vertices. Sum incident faces in the original triangle order,
    /// not by subtracting old floats, so repeated edits cannot accumulate drift.
    /// A changed topology is rebuilt transactionally. Cancellation/invalid input
    /// leaves the previous mesh and normals unchanged.
    pub fn update(&mut self, mesh: Arc<Mesh>, stop: Stop<'_>) -> Result<NormalUpdate, String> {
        cancelled(stop)?;
        if Arc::ptr_eq(&mesh, &self.mesh) {
            return Ok(NormalUpdate::default());
        }
        // The retained snapshot passed raw_check. Compare connectivity first;
        // equal indices are already valid, and only changed coordinates need
        // validation. Poll cancellation even for a large unchanged topology.
        let mut same_topology = mesh.vertices.len() == self.mesh.vertices.len()
            && mesh.triangles.len() == self.mesh.triangles.len();
        if same_topology {
            for (i, (old, new)) in self.mesh.triangles.iter().zip(&mesh.triangles).enumerate() {
                tick(i, stop)?;
                if old != new {
                    same_topology = false;
                    break;
                }
            }
        }
        if !same_topology {
            let next = Self::new(mesh, stop)?;
            let work = NormalUpdate {
                faces: next.faces.len(),
                vertices: next.normals.len(),
                rebuilt: true,
                ..NormalUpdate::default()
            };
            *self = next;
            return Ok(work);
        }
        let mut dirty_faces = BTreeSet::new();
        for (i, (old, new)) in self.mesh.vertices.iter().zip(&mesh.vertices).enumerate() {
            tick(i, stop)?;
            if old.map(f64::to_bits) != new.map(f64::to_bits) {
                if !finite(*new) {
                    return Err("無効な頂点座標があります。".into());
                }
                for (j, &face) in self.incident[i].iter().enumerate() {
                    tick(j, stop)?;
                    dirty_faces.insert(face);
                }
            }
        }
        let mut changed_faces = BTreeMap::new();
        let mut dirty_vertices = BTreeSet::new();
        for (i, &face) in dirty_faces.iter().enumerate() {
            tick(i, stop)?;
            let triangle = mesh.triangles[face];
            changed_faces.insert(face, tri_normal(&mesh.vertices, triangle));
            dirty_vertices.extend(triangle.map(|v| v as usize));
        }
        let mut changed_normals = Vec::with_capacity(dirty_vertices.len());
        for (i, &vertex) in dirty_vertices.iter().enumerate() {
            tick(i, stop)?;
            let mut sum = [0.; 3];
            for (j, &face) in self.incident[vertex].iter().enumerate() {
                tick(j, stop)?;
                sum = add(sum, *changed_faces.get(&face).unwrap_or(&self.faces[face]));
            }
            changed_normals.push((vertex, unit(sum).unwrap_or([0.; 3])));
        }
        cancelled(stop)?;
        let work = NormalUpdate {
            faces: changed_faces.len(),
            vertices: changed_normals.len(),
            rebuilt: false,
            face_ids: changed_faces.keys().copied().collect(),
            vertex_ids: changed_normals.iter().map(|(id, _)| *id).collect(),
        };
        for (face, normal) in changed_faces {
            self.faces[face] = normal;
        }
        for (vertex, normal) in changed_normals {
            self.normals[vertex] = normal;
        }
        self.mesh = mesh;
        Ok(work)
    }
}
