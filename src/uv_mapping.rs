//! Texture coordinates for triangle meshes, independent of geometry editing.
//!
//! The source mesh is shared, never rewritten. Each triangle owns three UV
//! corners so a position can have different texture coordinates at a seam.
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

pub type Uv = [f64; 2];
type Edge = [u32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: [f64; 3],
    pub x: [f64; 3],
    pub y: [f64; 3],
    pub z: [f64; 3],
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            z: [0.0, 0.0, 1.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    Planar,
    Cylinder { radius: f64 },
    Sphere { radius: f64 },
    Box,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UvError {
    Limits,
    InvalidFrame,
    InvalidRadius,
    InvalidVertex(usize),
    InvalidFace(usize),
    UndefinedProjection(usize),
    InvalidSeam([u32; 2]),
    Cancelled,
    Numeric,
    InvalidPacking,
    AlreadyPacked,
    NotPacked,
    VertexSeam(u32),
    UnusedVertex(u32),
    DifferentMesh,
}

impl std::fmt::Display for UvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Limits => write!(f, "mesh exceeds UV mapping limits"),
            Self::InvalidFrame => write!(f, "invalid right-handed projection frame"),
            Self::InvalidRadius => write!(f, "invalid reference radius"),
            Self::InvalidVertex(i) => write!(f, "invalid vertex {i}"),
            Self::InvalidFace(i) => write!(f, "invalid triangle {i}"),
            Self::UndefinedProjection(i) => write!(f, "undefined projection on triangle {i}"),
            Self::InvalidSeam(edge) => write!(f, "seam edge {edge:?} is not in the mesh"),
            Self::Cancelled => write!(f, "UV operation cancelled"),
            Self::Numeric => write!(f, "UV numeric range or analysis tolerance invalid"),
            Self::InvalidPacking => write!(f, "invalid or infeasible UV packing"),
            Self::AlreadyPacked => write!(f, "UV layout is already packed"),
            Self::NotPacked => write!(f, "analysis requires a packed UV layout"),
            Self::VertexSeam(i) => write!(f, "vertex {i} has multiple corner UV values"),
            Self::UnusedVertex(i) => write!(f, "vertex {i} has no incident UV corner"),
            Self::DifferentMesh => write!(f, "UV layout belongs to a different source mesh"),
        }
    }
}

impl std::error::Error for UvError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeamCounts {
    pub boundary: usize,
    pub explicit: usize,
    pub projection: usize,
    pub non_manifold: usize,
}

#[derive(Debug)]
pub struct UvLayout {
    mesh: Arc<Mesh>,
    corners: Vec<[Uv; 3]>,
    islands: Vec<usize>,
    island_count: usize,
    seams: Vec<Edge>,
    counts: SeamCounts,
    packed_resolution: Option<u32>,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

// Bound products in area calculations without silently clamping coordinates.
fn bounded(p: [f64; 3]) -> bool {
    p.into_iter().all(|v| v.is_finite() && v.abs() <= 1e100)
}

fn poll(i: usize, stop: &dyn Fn() -> bool) -> Result<(), UvError> {
    if i.is_multiple_of(1024) && stop() {
        return Err(UvError::Cancelled);
    }
    Ok(())
}

impl Frame {
    fn validate(self) -> Result<(), UvError> {
        let axes = [self.x, self.y, self.z];
        let tolerance = 1e-10;
        if !bounded(self.origin)
            || axes
                .iter()
                .any(|a| !bounded(*a) || (norm(*a) - 1.0).abs() > tolerance)
            || dot(self.x, self.y).abs() > tolerance
            || dot(self.x, self.z).abs() > tolerance
            || dot(self.y, self.z).abs() > tolerance
            || (dot(cross(self.x, self.y), self.z) - 1.0).abs() > tolerance
        {
            return Err(UvError::InvalidFrame);
        }
        Ok(())
    }

    fn local(self, p: [f64; 3]) -> [f64; 3] {
        let d = sub(p, self.origin);
        [dot(d, self.x), dot(d, self.y), dot(d, self.z)]
    }
}

fn edge(a: u32, b: u32) -> Edge {
    [a.min(b), a.max(b)]
}

#[derive(Clone, Copy)]
struct Use {
    face: usize,
    corner: usize,
}

struct Uses {
    first: Use,
    second: Option<Use>,
    more: bool,
}

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

fn join(parents: &mut [usize], a: usize, b: usize) {
    let a = root(parents, a);
    let b = root(parents, b);
    parents[a.max(b)] = a.min(b);
}

fn edge_uv(mesh: &Mesh, uv: &[[Uv; 3]], usage: Use) -> [Uv; 2] {
    let next = (usage.corner + 1) % 3;
    let face = mesh.triangles[usage.face];
    let a = uv[usage.face][usage.corner];
    let b = uv[usage.face][next];
    if face[usage.corner] < face[next] {
        [a, b]
    } else {
        [b, a]
    }
}

fn project_face(
    p: [[f64; 3]; 3],
    projection: Projection,
    face: usize,
) -> Result<([Uv; 3], u8), UvError> {
    match projection {
        Projection::Planar => Ok((p.map(|v| [v[0], v[1]]), 0)),
        Projection::Box => {
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let mut axis = 0;
            for i in 1..3 {
                if n[i].abs() > n[axis].abs() {
                    axis = i;
                }
            }
            let sign = if n[axis] < 0.0 { -1.0 } else { 1.0 };
            let uv = p.map(|v| match axis {
                0 => [v[1] * sign, v[2]],
                1 => [v[2] * sign, v[0]],
                _ => [v[0] * sign, v[1]],
            });
            Ok((uv, 1 + (axis as u8) * 2 + u8::from(sign < 0.0)))
        }
        Projection::Cylinder { radius } | Projection::Sphere { radius } => {
            let sphere = matches!(projection, Projection::Sphere { .. });
            let mut angles = [None; 3];
            let mut height = [0.0; 3];
            for (i, v) in p.into_iter().enumerate() {
                let radial = v[0].hypot(v[1]);
                if (!sphere && radial == 0.0) || (sphere && norm(v) == 0.0) {
                    return Err(UvError::UndefinedProjection(face));
                }
                if radial > 0.0 {
                    angles[i] = Some(v[1].atan2(v[0]).rem_euclid(TAU));
                }
                height[i] = if sphere {
                    radius * v[2].atan2(radial)
                } else {
                    v[2]
                };
            }
            let bounds = |a: &[Option<f64>; 3]| {
                a.iter()
                    .flatten()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| {
                        (lo.min(x), hi.max(x))
                    })
            };
            let (lo, hi) = bounds(&angles);
            if !lo.is_finite() {
                return Err(UvError::UndefinedProjection(face));
            }
            if hi - lo > PI {
                for a in angles.iter_mut().flatten() {
                    if *a < PI {
                        *a += TAU;
                    }
                }
            }
            let (lo, hi) = bounds(&angles);
            if hi - lo > PI + 1e-12 {
                // A face spanning more than a hemisphere in longitude does
                // not have an unambiguous local angular chart.
                return Err(UvError::UndefinedProjection(face));
            }
            let count = angles.iter().flatten().count() as f64;
            let pole = angles.iter().flatten().sum::<f64>() / count;
            Ok((
                std::array::from_fn(|i| [radius * angles[i].unwrap_or(pole), height[i]]),
                0,
            ))
        }
    }
}

/// Project without changing vertex positions, triangle order, or topology.
/// The cylinder/sphere use arc length at the reference radius, in model units.
/// Explicit cuts stop adjacency across an edge; they are not a flattening solver.
pub fn project(
    mesh: Arc<Mesh>,
    frame: Frame,
    projection: Projection,
    explicit_seams: &[[u32; 2]],
    stop: &dyn Fn() -> bool,
) -> Result<UvLayout, UvError> {
    if mesh.vertices.len() > MAX_VERTICES
        || mesh.triangles.len() > MAX_TRIANGLES
        || explicit_seams.len() > MAX_TRIANGLES * 3
    {
        return Err(UvError::Limits);
    }
    poll(0, stop)?;
    frame.validate()?;
    if let Projection::Cylinder { radius } | Projection::Sphere { radius } = projection
        && (!radius.is_finite() || radius <= 0.0 || radius > 1e100)
    {
        return Err(UvError::InvalidRadius);
    }
    let mut local = Vec::with_capacity(mesh.vertices.len());
    for (i, &p) in mesh.vertices.iter().enumerate() {
        poll(i, stop)?;
        let q = frame.local(p);
        if !bounded(p) || !bounded(q) {
            return Err(UvError::InvalidVertex(i));
        }
        local.push(q);
    }
    let mut corners = Vec::with_capacity(mesh.triangles.len());
    let mut charts = Vec::with_capacity(mesh.triangles.len());
    let mut uses = BTreeMap::<Edge, Uses>::new();
    for (face, &indices) in mesh.triangles.iter().enumerate() {
        poll(face, stop)?;
        if indices.iter().any(|&i| i as usize >= local.len())
            || indices[0] == indices[1]
            || indices[1] == indices[2]
            || indices[2] == indices[0]
        {
            return Err(UvError::InvalidFace(face));
        }
        let p = indices.map(|i| local[i as usize]);
        let original = indices.map(|i| mesh.vertices[i as usize]);
        if norm(cross(
            sub(original[1], original[0]),
            sub(original[2], original[0]),
        )) == 0.0
        {
            return Err(UvError::InvalidFace(face));
        }
        let (uv, chart) = project_face(p, projection, face)?;
        if uv.iter().flatten().any(|v| !v.is_finite()) {
            return Err(UvError::Numeric);
        }
        corners.push(uv);
        charts.push(chart);
        for corner in 0..3 {
            let key = edge(indices[corner], indices[(corner + 1) % 3]);
            let usage = Use { face, corner };
            uses.entry(key)
                .and_modify(|u| {
                    if u.second.is_some() {
                        u.more = true;
                    } else {
                        u.second = Some(usage);
                    }
                })
                .or_insert(Uses {
                    first: usage,
                    second: None,
                    more: false,
                });
        }
    }
    let mut explicit = BTreeSet::new();
    for (i, &[a, b]) in explicit_seams.iter().enumerate() {
        poll(i, stop)?;
        let key = edge(a, b);
        if !uses.contains_key(&key) {
            return Err(UvError::InvalidSeam(key));
        }
        explicit.insert(key);
    }

    let mut parents: Vec<_> = (0..corners.len()).collect();
    let mut seams = Vec::new();
    let mut counts = SeamCounts::default();
    for (i, (key, u)) in uses.into_iter().enumerate() {
        poll(i, stop)?;
        let is_explicit = explicit.contains(&key);
        counts.explicit += usize::from(is_explicit);
        if u.more {
            counts.non_manifold += 1;
            seams.push(key);
        } else if let Some(b) = u.second {
            let a = u.first;
            let discontinuity = charts[a.face] != charts[b.face]
                || edge_uv(&mesh, &corners, a) != edge_uv(&mesh, &corners, b);
            counts.projection += usize::from(discontinuity);
            if is_explicit || discontinuity {
                seams.push(key);
            } else {
                join(&mut parents, a.face, b.face);
            }
        } else {
            counts.boundary += 1;
            seams.push(key);
        }
    }
    let mut labels = BTreeMap::new();
    let mut islands = Vec::with_capacity(corners.len());
    for i in 0..corners.len() {
        poll(i, stop)?;
        let next = labels.len();
        islands.push(*labels.entry(root(&mut parents, i)).or_insert(next));
    }
    poll(0, stop)?;
    Ok(UvLayout {
        mesh,
        corners,
        islands,
        island_count: labels.len(),
        seams,
        counts,
        packed_resolution: None,
    })
}

impl UvLayout {
    pub fn mesh(&self) -> &Arc<Mesh> {
        &self.mesh
    }

    pub fn corners(&self) -> &[[Uv; 3]] {
        &self.corners
    }

    pub fn islands(&self) -> &[usize] {
        &self.islands
    }

    pub fn island_count(&self) -> usize {
        self.island_count
    }

    /// Cut, boundary and non-manifold edges in sorted original index order.
    pub fn seams(&self) -> &[[u32; 2]] {
        &self.seams
    }

    pub fn seam_counts(&self) -> SeamCounts {
        self.counts
    }

    pub fn packed_resolution(&self) -> Option<u32> {
        self.packed_resolution
    }

    /// Produce the vertex UV column accepted by a vertex attribute API.
    /// Refuse coordinate discontinuities or unreferenced vertices rather than
    /// average UVs or invent coordinates. Cut metadata is not encoded in this
    /// column. Only the exact source mesh is accepted.
    pub fn vertex_uvs(
        &self,
        mesh: &Arc<Mesh>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Uv>, UvError> {
        poll(0, stop)?;
        if !Arc::ptr_eq(mesh, &self.mesh) {
            return Err(UvError::DifferentMesh);
        }
        let mut vertices = vec![None; mesh.vertices.len()];
        for (face, indices) in mesh.triangles.iter().enumerate() {
            poll(face, stop)?;
            for (corner, &index) in indices.iter().enumerate() {
                let uv = self.corners[face][corner];
                let slot = &mut vertices[index as usize];
                if slot.is_some_and(|old| old != uv) {
                    return Err(UvError::VertexSeam(index));
                }
                *slot = Some(uv);
            }
        }
        vertices
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                poll(i, stop)?;
                v.ok_or(UvError::UnusedVertex(i as u32))
            })
            .collect()
    }
}

mod atlas;
pub use atlas::{Distortion, FaceDistortion, OverlapReport, PackOptions};

#[cfg(test)]
mod tests;
