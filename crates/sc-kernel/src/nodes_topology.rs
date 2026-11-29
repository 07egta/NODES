//! NODES native topology adapters. No display-mesh queries or coordinate welding.
use std::collections::{HashMap, HashSet};

use solidcraft_geom::Vec3;

use crate::body::{Body, from_p3};
use crate::record::{Rebuild, rebuilt_body};
use crate::surfaces::surface_body;
use crate::{KernelError, Result};

/// Copy a face with its original trim loops and supporting surface.
pub fn copy_face(body: &Body, index: usize) -> Result<Body> {
    body.require_brep("copy face")?;
    let face = body.solid.face_iter().nth(index).ok_or_else(|| KernelError::Invalid(format!("no face {index}")))?;
    Ok(rebuilt_body(surface_body(vec![face.clone()]), &[&body.solid], &Rebuild::default()))
}

/// Unique native vertices in first-encounter order, without coordinate welding.
pub fn vertices(body: &Body, limit: usize) -> Result<Vec<Vec3>> {
    body.require_brep("B-rep vertices")?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for v in body.solid.vertex_iter() {
        if seen.insert(v.id()) {
            if result.len() >= limit {
                return Err(KernelError::TooLarge("too many B-rep vertices".into()));
            }
            let p = from_p3(v.point());
            if !p.is_finite() {
                return Err(KernelError::Invalid("non-finite B-rep vertex".into()));
            }
            result.push(p);
        }
    }
    Ok(result)
}

/// Distinct edge indices of a face, in boundary order; self-seams appear once.
pub fn face_edges(body: &Body, index: usize) -> Result<Vec<usize>> {
    body.require_brep("B-rep face edges")?;
    let face = body.solid.face_iter().nth(index).ok_or_else(|| KernelError::Invalid(format!("no face {index}")))?;
    let indices: HashMap<_, _> = Body::unique_edges(&body.solid).iter().enumerate().map(|(i, e)| (e.id(), i)).collect();
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for edge in face.edge_iter() {
        if seen.insert(edge.id()) {
            let i = indices.get(&edge.id()).ok_or_else(|| KernelError::Internal("face edge absent from body".into()))?;
            result.push(*i);
        }
    }
    Ok(result)
}

/// Adjacent faces via shared native edge identity, excluding self-seams.
pub fn face_neighbors(body: &Body, index: usize) -> Result<Vec<usize>> {
    body.require_brep("B-rep face neighbors")?;
    let face = body.solid.face_iter().nth(index).ok_or_else(|| KernelError::Invalid(format!("no face {index}")))?;
    let edges: HashSet<_> = face.edge_iter().map(|e| e.id()).collect();
    Ok(body
        .solid
        .face_iter()
        .enumerate()
        .filter(|(i, f)| *i != index && f.edge_iter().any(|e| edges.contains(&e.id())))
        .map(|(i, _)| i)
        .collect())
}

/// Native shell closure and consistent orientation, not a geometric certificate.
pub fn topology_closed(body: &Body) -> Result<bool> {
    body.require_brep("B-rep topology closure")?;
    Ok(body.face_count() > 0 && body.shell_count() > 0 && !body.is_surface())
}
