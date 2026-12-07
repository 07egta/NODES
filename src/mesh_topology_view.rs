//! Read-only exact-position topology, separate from the original mesh indices.
//! IDs are local to this snapshot; no welding, repair or validity claim is made.
use crate::engine::cancelled;
use crate::mesh_tools::{raw_check, tick};
use crate::model::Mesh;
use std::collections::{BTreeMap, BTreeSet};

/// Index into the grouped topology vertices, NOT into Mesh::vertices.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct TopologyVertexId(pub usize);

pub type TopologyEdge = (TopologyVertexId, TopologyVertexId);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdgeClass {
    Boundary,
    Interior,
    NonManifold,
}

/// Exact finite f64 coordinate equivalence, including +0 == -0.
/// Groups are numbered by first mesh-vertex occurrence, including isolated
/// vertices. This is a NODES policy, not a promise of Rhino's internal IDs.
#[derive(Debug)]
pub struct MeshTopologyView {
    mesh_to_topology: Vec<TopologyVertexId>,
    points: Vec<[f64; 3]>,
    members: Vec<Vec<usize>>,
    faces: Vec<[TopologyVertexId; 3]>,
    vertex_faces: Vec<Vec<usize>>,
    edges: BTreeMap<TopologyEdge, Vec<usize>>,
}

fn edge(a: TopologyVertexId, b: TopologyVertexId) -> TopologyEdge {
    (a.min(b), a.max(b))
}

fn face_edges([a, b, c]: [TopologyVertexId; 3]) -> [TopologyEdge; 3] {
    [edge(a, b), edge(b, c), edge(c, a)]
}

impl MeshTopologyView {
    /// Build a snapshot without changing the input or its face numbering.
    /// Reject faces that collapse to repeated topology IDs; do not repair them.
    /// The usual mesh size/coordinate/index limits and cancellation apply.
    pub fn build(mesh: &Mesh, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        cancelled(stop)?;
        raw_check(mesh, stop)?;
        let mut by_position = BTreeMap::new();
        let mut view = Self {
            mesh_to_topology: Vec::with_capacity(mesh.vertices.len()),
            points: Vec::new(),
            members: Vec::new(),
            faces: Vec::with_capacity(mesh.triangles.len()),
            vertex_faces: Vec::new(),
            edges: BTreeMap::new(),
        };
        for (index, &point) in mesh.vertices.iter().enumerate() {
            tick(index, stop)?;
            let key = point.map(|x| if x == 0. { 0 } else { x.to_bits() });
            let id = *by_position.entry(key).or_insert_with(|| {
                let id = TopologyVertexId(view.points.len());
                view.points.push(point);
                view.members.push(Vec::new());
                view.vertex_faces.push(Vec::new());
                id
            });
            view.mesh_to_topology.push(id);
            view.members[id.0].push(index);
        }
        drop(by_position);
        for (face, triangle) in mesh.triangles.iter().enumerate() {
            tick(face, stop)?;
            let ids = triangle.map(|v| view.mesh_to_topology[v as usize]);
            let [a, b, c] = ids;
            if a == b || b == c || c == a {
                return Err("同一位相頂点に崩れる面は照会できません。".into());
            }
            view.faces.push(ids);
            for id in ids {
                view.vertex_faces[id.0].push(face);
            }
            for e in face_edges(ids) {
                view.edges.entry(e).or_default().push(face);
            }
        }
        cancelled(stop)?;
        Ok(view)
    }

    /// Group representatives in topology ID order.
    pub fn points(&self) -> &[[f64; 3]] {
        &self.points
    }

    pub fn topology_id(&self, mesh_vertex_index: usize) -> Option<TopologyVertexId> {
        self.mesh_to_topology.get(mesh_vertex_index).copied()
    }

    /// Original mesh indices in ascending order.
    pub fn mesh_vertex_indices(&self, id: TopologyVertexId) -> Option<&[usize]> {
        self.members.get(id.0).map(Vec::as_slice)
    }

    /// Retains the source triangle's corner order.
    pub fn face_vertices(&self, face_index: usize) -> Option<[TopologyVertexId; 3]> {
        self.faces.get(face_index).copied()
    }

    pub fn vertex_faces(&self, id: TopologyVertexId) -> Option<&[usize]> {
        self.vertex_faces.get(id.0).map(Vec::as_slice)
    }

    /// Canonical endpoint pairs in lexicographic topology ID order.
    /// Each incident face list is in ascending original face-index order.
    pub fn edges(&self) -> impl Iterator<Item = (TopologyEdge, &[usize])> + '_ {
        self.edges.iter().map(|(&e, faces)| (e, faces.as_slice()))
    }

    /// Endpoint order is irrelevant; absent edges return None.
    pub fn edge_faces(&self, a: TopologyVertexId, b: TopologyVertexId) -> Option<&[usize]> {
        self.edges.get(&edge(a, b)).map(Vec::as_slice)
    }

    /// Classify by incident face count, not face normal or orientation.
    pub fn edge_class(&self, a: TopologyVertexId, b: TopologyVertexId) -> Option<EdgeClass> {
        self.edge_faces(a, b).map(|faces| match faces.len() {
            1 => EdgeClass::Boundary,
            2 => EdgeClass::Interior,
            _ => EdgeClass::NonManifold,
        })
    }

    /// Edge-sharing faces only; ascending, unique IDs; excludes the query face.
    /// Non-manifold edges contribute all incident faces, without modification.
    pub fn face_neighbours(
        &self,
        face_index: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<usize>, String> {
        cancelled(stop)?;
        let ids = self
            .face_vertices(face_index)
            .ok_or("面番号が範囲外です。")?;
        let mut result = BTreeSet::new();
        for e in face_edges(ids) {
            if let Some(faces) = self.edges.get(&e) {
                for (i, &face) in faces.iter().enumerate() {
                    tick(i, stop)?;
                    if face != face_index {
                        result.insert(face);
                    }
                }
            }
        }
        cancelled(stop)?;
        Ok(result.into_iter().collect())
    }
}
