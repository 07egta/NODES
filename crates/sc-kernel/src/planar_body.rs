//! A builder for a single-shell, planar-only body from exact topology.
//!
//! File importers (the Rhino `.3dm` reader) already have vertices, straight edges and planar
//! faces with directed edge uses. This turns that exact record into a truck solid or sheet
//! without fitting or tessellating anything: every edge is the line between its own vertices and
//! every face is the declared plane. Curved carriers never reach this builder.
//!
//! The builder checks the topology a planar shell must satisfy before it constructs anything:
//! finite coordinates, connected loops, every edge used once or twice with opposite directions,
//! and a closed shell that uses every edge exactly twice. It is read-only with respect to the
//! existing kernel operations.

use solidcraft_geom::Vec3;
use truck_modeling as mt;

use crate::{Body, KernelError, Result, guard};

mod boundary;

// Bound potentially quadratic boundary-pair and containment checks across the body.
const MAX_BOUNDARY_TESTS: usize = 8_000_000;

/// Most vertices one planar shell may name.
pub const MAX_PLANAR_VERTICES: usize = 1_000_000;
/// Most straight edges one planar shell may name.
pub const MAX_PLANAR_EDGES: usize = 1_000_000;
/// Most planar faces one body may name.
pub const MAX_PLANAR_FACES: usize = 500_000;
/// Most boundary loops on one face.
pub const MAX_PLANAR_LOOPS: usize = 10_000;
/// Most edge uses in one loop.
pub const MAX_PLANAR_LOOP: usize = 100_000;

/// A straight edge between two positions in [`PlanarBodyInput::vertices`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanarBodyEdge {
    pub start: usize,
    pub end: usize,
}

/// One directed use of an edge by a face loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanarBodyCoedge {
    /// Position in [`PlanarBodyInput::edges`].
    pub edge: usize,
    /// `true` when the loop runs the edge from its start to its end.
    pub forward: bool,
}

/// A planar face: its outward normal and directed boundary loops.
/// In a right-handed plane frame whose positive Z is the normal, the outer loop runs
/// counter-clockwise and holes clockwise. The constructor orders the outer loop first.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanarBodyFace {
    /// A point on the plane.
    pub origin: Vec3,
    /// Outward unit normal of the face as it is oriented.
    pub normal: Vec3,
    /// Boundary loops; each is an ordered, closed ring of edge uses with at least three edges.
    pub loops: Vec<Vec<PlanarBodyCoedge>>,
}

/// Exact topology of one planar shell, with shared indices.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanarBodyInput {
    pub vertices: Vec<Vec3>,
    pub edges: Vec<PlanarBodyEdge>,
    pub faces: Vec<PlanarBodyFace>,
    /// `true` for a closed solid shell, `false` for an open sheet.
    pub closed: bool,
}

impl PlanarBodyInput {
    /// Build the kernel body. A closed shell is oriented outward by [`Body::new`]; an open sheet
    /// keeps exactly the face directions the input declares.
    pub fn into_body(self) -> Result<Body> {
        guard("planar body", || build(self))
    }
}

/// [`PlanarBodyInput::into_body`] without taking ownership of the caller's question.
pub fn planar_body(input: PlanarBodyInput) -> Result<Body> {
    input.into_body()
}

fn invalid(message: impl Into<String>) -> KernelError {
    KernelError::Invalid(format!("planar B-rep: {}", message.into()))
}

fn finite(vector: Vec3) -> bool {
    vector.x.is_finite() && vector.y.is_finite() && vector.z.is_finite()
}

fn vertex(vertices: &[mt::Vertex], index: usize) -> Result<&mt::Vertex> {
    vertices.get(index).ok_or_else(|| invalid(format!("edge refers to missing vertex {index}")))
}

fn build(input: PlanarBodyInput) -> Result<Body> {
    let PlanarBodyInput { vertices: positions, edges: records, faces: records_faces, closed } = input;

    if positions.is_empty() || records.is_empty() || records_faces.is_empty() {
        return Err(invalid("a body needs vertices, edges and faces"));
    }
    if positions.len() > MAX_PLANAR_VERTICES || records.len() > MAX_PLANAR_EDGES || records_faces.len() > MAX_PLANAR_FACES {
        return Err(invalid("topology exceeds the planar body limits"));
    }
    for (number, position) in positions.iter().enumerate() {
        if !finite(*position) || position.x.abs() > 1e9 || position.y.abs() > 1e9 || position.z.abs() > 1e9 {
            return Err(invalid(format!("vertex {number} is not a finite position")));
        }
    }

    // The canonical edge directions are the input's start-to-end directions; loops either use
    // them forward or reversed.
    let mut uses = vec![(0usize, 0usize); records.len()];
    for (number, edge) in records.iter().enumerate() {
        let start = positions.get(edge.start).ok_or_else(|| invalid(format!("edge {number} has a missing start vertex")))?;
        let end = positions.get(edge.end).ok_or_else(|| invalid(format!("edge {number} has a missing end vertex")))?;
        if edge.start == edge.end || start.dist(*end) <= 1e-12 {
            return Err(invalid(format!("edge {number} has no length")));
        }
    }

    let mut loops_total = 0usize;
    let mut boundary_work = MAX_BOUNDARY_TESTS;
    let mut outer_loops = Vec::with_capacity(records_faces.len());
    for (face_number, face) in records_faces.iter().enumerate() {
        if !finite(face.origin) || !finite(face.normal) || face.normal.len() <= 1e-12 {
            return Err(invalid(format!("face {face_number} has no finite plane")));
        }
        if face.loops.is_empty() || face.loops.len() > MAX_PLANAR_LOOPS {
            return Err(invalid(format!("face {face_number} has an invalid loop count")));
        }
        for (loop_number, loop_) in face.loops.iter().enumerate() {
            if loop_.len() < 3 || loop_.len() > MAX_PLANAR_LOOP {
                return Err(invalid(format!("face {face_number} loop {loop_number} has an invalid edge count")));
            }
            loops_total = loops_total.saturating_add(loop_.len());
            if loops_total > records.len().saturating_mul(2) {
                return Err(invalid("too many edge uses"));
            }
            let mut first = None::<usize>;
            let mut expected = None::<usize>;
            for use_ in loop_ {
                let edge = records.get(use_.edge).ok_or_else(|| invalid(format!("face {face_number} refers to a missing edge")))?;
                let (start, end) = if use_.forward { (edge.start, edge.end) } else { (edge.end, edge.start) };
                if let Some(expected) = expected
                    && expected != start
                {
                    return Err(invalid(format!("face {face_number} loop {loop_number} is not connected")));
                }
                first.get_or_insert(start);
                expected = Some(end);
                let slot = uses.get_mut(use_.edge).ok_or_else(|| invalid("edge use is out of range"))?;
                slot.0 = slot.0.saturating_add(1);
                if use_.forward {
                    slot.1 = slot.1.saturating_add(1);
                }
            }
            if first != expected {
                return Err(invalid(format!("face {face_number} loop {loop_number} is not closed")));
            }
        }
        let outer = boundary::boundary_order(face, &positions, &records, &mut boundary_work)
            .map_err(|reason| invalid(format!("face {face_number}: {reason}")))?;
        outer_loops.push(outer);
    }
    for (number, (count, forwards)) in uses.iter().copied().enumerate() {
        if count == 0 || (closed && count != 2) || count > 2 {
            return Err(invalid(format!("edge {number} has {count} uses in a {} shell", if closed { "closed" } else { "open" })));
        }
        if count == 2 && forwards != 1 {
            return Err(invalid(format!("shared edge {number} has equal directed uses")));
        }
    }

    let vertices: Vec<mt::Vertex> = positions.iter().map(|position| mt::Vertex::new(p3(*position))).collect();
    let mut edges = Vec::with_capacity(records.len());
    for (number, edge) in records.iter().enumerate() {
        let start = vertex(&vertices, edge.start)?;
        let end = vertex(&vertices, edge.end)?;
        let line = mt::Line(start.point(), end.point());
        let built =
            mt::Edge::try_new(start, end, mt::Curve::Line(line)).map_err(|error| invalid(format!("edge {number} cannot be built ({error})")))?;
        edges.push(built);
    }

    let mut faces = Vec::with_capacity(records_faces.len());
    for (face_number, face) in records_faces.iter().enumerate() {
        let normal = face.normal.normalized().ok_or_else(|| invalid(format!("face {face_number} normal is zero")))?;
        let (u_axis, v_axis) = plane_axes(normal);
        let surface = mt::Surface::Plane(mt::Plane::new(p3(face.origin), p3(face.origin + u_axis), p3(face.origin + v_axis)));
        let mut wires = Vec::with_capacity(face.loops.len());
        // The kernel expects the outer wire first. Never change directed edge uses.
        let outer = outer_loops[face_number];
        for index in std::iter::once(outer).chain((0..face.loops.len()).filter(|&i| i != outer)) {
            let loop_ = &face.loops[index];
            let mut wire_edges = Vec::with_capacity(loop_.len());
            for use_ in loop_ {
                let edge = edges.get(use_.edge).ok_or_else(|| invalid(format!("face {face_number} refers to a missing edge")))?;
                wire_edges.push(if use_.forward { edge.clone() } else { edge.inverse() });
            }
            let wire = mt::Wire::from(wire_edges);
            if !wire.is_closed() {
                return Err(invalid(format!("face {face_number} has an open boundary")));
            }
            wires.push(wire);
        }
        let built = mt::Face::try_new(wires, surface).map_err(|error| invalid(format!("face {face_number} cannot be built ({error})")))?;
        faces.push(built);
    }

    let shell = mt::Shell::from(faces);
    let solid = mt::Solid::new_unchecked(vec![shell]);
    if closed { Body::new(solid) } else { Body::new_placed(solid, false, None, false) }
}

fn p3(vector: Vec3) -> mt::Point3 {
    mt::Point3::new(vector.x, vector.y, vector.z)
}

/// A right-handed in-plane frame for `normal` (`u × v = normal`), chosen deterministically from
/// the axis the normal is least aligned with.
fn plane_axes(normal: Vec3) -> (Vec3, Vec3) {
    let axis = if normal.x.abs() <= normal.y.abs() && normal.x.abs() <= normal.z.abs() {
        Vec3::X
    } else if normal.y.abs() <= normal.z.abs() {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let u = axis.cross(normal).normalized().unwrap_or(Vec3::X);
    let v = normal.cross(u).normalized().unwrap_or(Vec3::Y);
    (u, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input_from_body(body: &Body) -> PlanarBodyInput {
        let shells = body.export_planar_shells().expect("planar shell");
        let [shell] = shells.as_slice() else {
            panic!("one shell");
        };
        PlanarBodyInput {
            vertices: shell.vertices.iter().map(|vertex| vertex.position).collect(),
            edges: shell.edges.iter().map(|edge| PlanarBodyEdge { start: edge.start, end: edge.end }).collect(),
            faces: shell
                .faces
                .iter()
                .map(|face| PlanarBodyFace {
                    origin: face.plane.origin,
                    normal: face.plane.normal,
                    loops: face
                        .loops
                        .iter()
                        .map(|loop_| loop_.coedges.iter().map(|coedge| PlanarBodyCoedge { edge: coedge.edge, forward: coedge.forward }).collect())
                        .collect(),
                })
                .collect(),
            closed: shell.closed,
        }
    }

    #[test]
    fn a_ten_by_twenty_by_thirty_box_has_the_expected_topology_and_volume() {
        let source = crate::box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).expect("box");
        let body = input_from_body(&source).into_body().expect("planar box");
        assert_eq!(body.face_count(), 6);
        assert_eq!(body.edge_count(), 12);
        assert_eq!(body.vertex_count(), 8);
        assert!(!body.is_surface());
        let volume = crate::measure_mass(&body).expect("volume").volume;
        assert!((volume - 6000.0).abs() < 1e-6, "volume {volume}");
    }

    #[test]
    fn an_open_planar_sheet_stays_an_open_sheet() {
        let input = PlanarBodyInput {
            vertices: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(20.0, 0.0, 0.0), Vec3::new(20.0, 15.0, 0.0), Vec3::new(0.0, 15.0, 0.0)],
            edges: vec![
                PlanarBodyEdge { start: 0, end: 1 },
                PlanarBodyEdge { start: 1, end: 2 },
                PlanarBodyEdge { start: 2, end: 3 },
                PlanarBodyEdge { start: 3, end: 0 },
            ],
            faces: vec![PlanarBodyFace {
                origin: Vec3::ZERO,
                normal: Vec3::Z,
                loops: vec![(0..4).map(|edge| PlanarBodyCoedge { edge, forward: true }).collect()],
            }],
            closed: false,
        };
        let body = input.into_body().expect("open sheet");
        assert_eq!(body.face_count(), 1);
        assert_eq!(body.edge_count(), 4);
        assert_eq!(body.vertex_count(), 4);
        assert!(body.is_surface());
    }

    #[test]
    fn an_open_loop_is_refused() {
        let input = PlanarBodyInput {
            vertices: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            edges: vec![PlanarBodyEdge { start: 0, end: 1 }, PlanarBodyEdge { start: 1, end: 2 }],
            faces: vec![PlanarBodyFace {
                origin: Vec3::ZERO,
                normal: Vec3::Z,
                loops: vec![(0..2).map(|edge| PlanarBodyCoedge { edge, forward: true }).collect()],
            }],
            closed: false,
        };
        assert!(input.into_body().is_err());
    }

    #[test]
    fn a_closed_shell_must_use_every_edge_twice() {
        let mut input = input_from_body(&crate::box_solid(Vec3::ZERO, Vec3::new(10.0, 20.0, 30.0)).expect("box"));
        input.faces.pop();
        assert!(input.into_body().is_err());
    }
}
