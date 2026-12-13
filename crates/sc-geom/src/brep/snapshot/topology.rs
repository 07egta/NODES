//! Identity-based manifold diagnostics and conservative orientation repair.
//! These checks do not certify trim/surface coincidence, self-intersection,
//! outward orientation, shell nesting, or geometric solid validity.

use std::collections::VecDeque;

use super::{BrepSnapshot, EdgeId, IndexedShell, ShellId, VertexId};
use crate::brep::{Curve, Invalid};

/// Diagnostics in deterministic, shell-local ID order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopologyAudit {
    pub face_components: usize,
    pub boundary_edges: Vec<EdgeId>,
    pub unused_edges: Vec<EdgeId>,
    pub unused_vertices: Vec<VertexId>,
    pub nonmanifold_edges: Vec<EdgeId>,
    pub nonmanifold_vertices: Vec<VertexId>,
    pub orientation_conflicts: Vec<EdgeId>,
}

impl TopologyAudit {
    /// A connected closed two-manifold by incidence, disregarding orientation.
    /// No geometric certificate is implied.
    pub fn is_closed_manifold(&self) -> bool {
        self.face_components == 1
            && self.boundary_edges.is_empty()
            && self.unused_edges.is_empty()
            && self.unused_vertices.is_empty()
            && self.nonmanifold_edges.is_empty()
            && self.nonmanifold_vertices.is_empty()
    }

    /// Also checks opposite traversal across every shared edge.
    pub fn is_closed_oriented_manifold(&self) -> bool {
        self.is_closed_manifold() && self.orientation_conflicts.is_empty()
    }
}

/// Exact line-carrier checks only. Curved edges must be evaluated by a kernel.
/// A short edge is not necessarily erroneous; no edge is collapsed.
#[derive(Clone, Debug, PartialEq)]
pub struct LineEdgeAudit {
    pub short_edges: Vec<EdgeId>,
    pub mismatched_endpoints: Vec<EdgeId>,
    pub unchecked_curved_edges: usize,
    /// Maximum endpoint gap in mm; infinity means a nonrepresentable gap.
    pub max_endpoint_gap: f64,
}

/// Union by size and path compression. Used for face components and vertex
/// links; no recursion and no hash iteration order.
struct Components {
    parents: Vec<usize>,
    sizes: Vec<usize>,
}

impl Components {
    fn new(n: usize) -> Self {
        Self { parents: (0..n).collect(), sizes: vec![1; n] }
    }

    fn root(&mut self, mut x: usize) -> usize {
        while self.parents[x] != x {
            self.parents[x] = self.parents[self.parents[x]];
            x = self.parents[x];
        }
        x
    }

    fn join(&mut self, a: usize, b: usize) {
        let (mut a, mut b) = (self.root(a), self.root(b));
        if a == b {
            return;
        }
        if self.sizes[a] < self.sizes[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parents[b] = a;
        self.sizes[a] += self.sizes[b];
    }
}

impl IndexedShell {
    /// Audit a structurally validated snapshot. O(V + E + F + U) storage and
    /// near-linear work, where U counts oriented edge uses. Each corner joins
    /// two endpoint incidences in a vertex link. A seam is two uses of one
    /// edge; a self-loop has two distinct endpoint incidences even though its
    /// vertex ID is the same. Neither is deduplicated.
    pub fn audit_topology(&self) -> TopologyAudit {
        let shell = self.data();
        let mut faces = Components::new(shell.faces.len());
        let mut links = Components::new(2 * shell.edges.len());
        let mut audit = TopologyAudit {
            face_components: 0,
            boundary_edges: Vec::new(),
            unused_edges: Vec::new(),
            unused_vertices: Vec::new(),
            nonmanifold_edges: Vec::new(),
            nonmanifold_vertices: Vec::new(),
            orientation_conflicts: Vec::new(),
        };

        // Every wire is nonempty and its consecutive endpoint IDs match,
        // guaranteed by BrepSnapshot's structural validation.
        for face in &shell.faces {
            for wire in &face.loops {
                for (i, current) in wire.iter().enumerate() {
                    let previous = &wire[(i + wire.len() - 1) % wire.len()];
                    let incoming = 2 * previous.edge as usize + previous.forward as usize;
                    let outgoing = 2 * current.edge as usize + (!current.forward) as usize;
                    links.join(incoming, outgoing);
                }
            }
        }

        let mut vertex_root = vec![None; shell.vertices.len()];
        let mut boundary_ends = vec![0usize; shell.vertices.len()];
        let mut bad_vertex = vec![false; shell.vertices.len()];
        for (i, edge) in shell.edges.iter().enumerate() {
            let id = EdgeId::new(i as u32);
            let uses = self.edge_uses(id).unwrap_or_default();
            match uses {
                [] => {
                    audit.unused_edges.push(id);
                    continue;
                }
                [_] => audit.boundary_edges.push(id),
                [a, b] => {
                    // Portable loops already encode the face's oriented wire
                    // traversal. Do not XOR with Face.forward a second time.
                    if a.forward == b.forward {
                        audit.orientation_conflicts.push(id);
                    }
                }
                _ => audit.nonmanifold_edges.push(id),
            }
            if let Some(first) = uses.first() {
                for other in &uses[1..] {
                    faces.join(first.loop_id.face.index() as usize, other.loop_id.face.index() as usize);
                }
            }
            for (end, &vertex) in edge.vertices.iter().enumerate() {
                let v = vertex as usize;
                let root = links.root(2 * i + end);
                if let Some(old) = vertex_root[v] {
                    bad_vertex[v] |= old != root;
                } else {
                    vertex_root[v] = Some(root);
                }
                if uses.len() == 1 {
                    boundary_ends[v] += 1;
                } else if uses.len() > 2 {
                    bad_vertex[v] = true;
                }
            }
        }
        audit.face_components = (0..shell.faces.len()).filter(|&i| faces.root(i) == i).count();
        for (i, root) in vertex_root.iter().enumerate() {
            let id = VertexId::new(i as u32);
            if root.is_none() {
                audit.unused_vertices.push(id);
            } else if bad_vertex[i] || !matches!(boundary_ends[i], 0 | 2) {
                // A manifold link is one cycle (closed vertex), or one path
                // with exactly two degree-one ends (boundary vertex).
                audit.nonmanifold_vertices.push(id);
            }
        }
        audit
    }

    /// Diagnose short straight carriers and endpoint gaps using an explicit
    /// absolute tolerance in mm, without refitting or evaluating other curves.
    pub fn audit_line_edges(&self, tolerance: f64) -> Result<LineEdgeAudit, Invalid> {
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Invalid("invalid line audit tolerance"));
        }
        let shell = self.data();
        let mut audit = LineEdgeAudit { short_edges: Vec::new(), mismatched_endpoints: Vec::new(), unchecked_curved_edges: 0, max_endpoint_gap: 0.0 };
        for (i, edge) in shell.edges.iter().enumerate() {
            let Curve::Line { start, end } = &edge.curve else {
                audit.unchecked_curved_edges += 1;
                continue;
            };
            let id = EdgeId::new(i as u32);
            if distance(*start, *end) <= tolerance {
                audit.short_edges.push(id);
            }
            let gap = distance(*start, shell.vertices[edge.vertices[0] as usize]).max(distance(*end, shell.vertices[edge.vertices[1] as usize]));
            audit.max_endpoint_gap = audit.max_endpoint_gap.max(gap);
            if gap > tolerance {
                audit.mismatched_endpoints.push(id);
            }
        }
        Ok(audit)
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    // hypot avoids squaring tiny/huge differences into zero/infinity.
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

impl BrepSnapshot {
    /// Transactional orientation-only repair of a connected closed manifold
    /// shell. Keep face zero's orientation, propagate relative orientation,
    /// and reject contradictory cycles (including a bad self-seam).
    /// Returns the new snapshot and the number of reversed faces.
    ///
    /// Both the face normal flag and each oriented wire are reversed, leaving
    /// all vertex coordinates, edge/surface carriers and local IDs unchanged.
    /// The result is re-audited before publication. No geometric sewing,
    /// outward-normal choice, intersection test, or tolerance welding is done.
    pub fn with_repaired_shell_orientation(&self, id: ShellId) -> Result<(Self, usize), Invalid> {
        let indexed = self.shell(id).ok_or(Invalid("shell reference"))?;
        let audit = indexed.audit_topology();
        if !audit.is_closed_manifold() {
            return Err(Invalid("orientation repair requires a connected closed manifold shell"));
        }
        if audit.orientation_conflicts.is_empty() {
            return Ok((self.clone(), 0));
        }

        let data = indexed.data();
        let mut assignment = vec![None; data.faces.len()];
        assignment[0] = Some(false);
        let mut queue = VecDeque::from([0usize]);
        while let Some(f) = queue.pop_front() {
            let current = assignment[f].ok_or(Invalid("missing orientation assignment"))?;
            for wire in &data.faces[f].loops {
                for use_ in wire {
                    let [a, b] = indexed.edge_uses(EdgeId::new(use_.edge)).ok_or(Invalid("edge reference"))? else {
                        return Err(Invalid("orientation repair requires exactly two edge uses"));
                    };
                    let other = if a.loop_id.face.index() as usize == f { b } else { a };
                    let n = other.loop_id.face.index() as usize;
                    let required = current ^ (a.forward == b.forward);
                    match assignment[n] {
                        Some(old) if old != required => return Err(Invalid("nonorientable shell")),
                        Some(_) => {}
                        None => {
                            assignment[n] = Some(required);
                            queue.push_back(n);
                        }
                    }
                }
            }
        }
        if assignment.iter().any(Option::is_none) {
            return Err(Invalid("disconnected orientation assignment"));
        }
        let mut repaired = data.clone();
        let mut changed = 0;
        for (face, flip) in repaired.faces.iter_mut().zip(assignment) {
            if flip == Some(true) {
                face.forward = !face.forward;
                for wire in &mut face.loops {
                    wire.reverse();
                    for use_ in wire {
                        use_.forward = !use_.forward;
                    }
                }
                changed += 1;
            }
        }
        let next = self.with_replaced_shell(id, repaired)?;
        if !next.shell(id).ok_or(Invalid("shell reference"))?.audit_topology().is_closed_oriented_manifold() {
            return Err(Invalid("orientation repair failed postcondition"));
        }
        Ok((next, changed))
    }
}

impl BrepSnapshot {
    /// Remove one redundant short axis-aligned straight segment by joining it
    /// to its straight neighbor. Both segments must lie exactly on the same
    /// axis line, be monotone through a valence-two vertex, and be traversed
    /// consecutively in two distinct faces of a closed oriented manifold.
    /// The explicit tolerance only selects a short segment; it never snaps
    /// vertices or changes the union of the two line loci.
    ///
    /// Reject unsupported curved, angled, seam, branch and ambiguous cases.
    /// One transactional edit per call; the original remains unchanged.
    /// Replacement changes shell-local edge/vertex IDs, as documented for
    /// snapshots. This is not a general geometric healing certificate.
    pub fn with_merged_short_axis_aligned_edge(&self, id: ShellId, short: EdgeId, tolerance: f64) -> Result<Self, Invalid> {
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Invalid("invalid short edge tolerance"));
        }
        let indexed = self.shell(id).ok_or(Invalid("shell reference"))?;
        if !indexed.audit_topology().is_closed_oriented_manifold() {
            return Err(Invalid("short edge merge requires a closed oriented manifold"));
        }
        let data = indexed.data();
        let edge = indexed.edge(short).ok_or(Invalid("edge reference"))?;
        if !exact_line(data, edge) {
            return Err(Invalid("short edge is not an exact straight carrier"));
        }
        let [a, b] = edge.vertices;
        if distance(data.vertices[a as usize], data.vertices[b as usize]) > tolerance {
            return Err(Invalid("edge exceeds short edge tolerance"));
        }
        for v in [a, b] {
            if let Some((other, ends)) = merge_neighbor(indexed, short, v)
                && let Some(repaired) = merge_records(data, short, other, v, ends)
            {
                let next = self.with_replaced_shell(id, repaired)?;
                if !next.shell(id).ok_or(Invalid("shell reference"))?.audit_topology().is_closed_oriented_manifold() {
                    return Err(Invalid("short edge merge failed postcondition"));
                }
                return Ok(next);
            }
        }
        Err(Invalid("no safe collinear valence-two short edge merge"))
    }
}

fn exact_line(shell: &crate::brep::Shell, edge: &crate::brep::Edge) -> bool {
    let [a, b] = edge.vertices;
    matches!(&edge.curve, Curve::Line { start, end } if a != b && *start == shell.vertices[a as usize] && *end == shell.vertices[b as usize])
}

fn other_endpoint(vertices: [u32; 2], v: u32) -> Option<u32> {
    match vertices {
        [a, b] if a == v && b != v => Some(b),
        [a, b] if b == v && a != v => Some(a),
        _ => None,
    }
}

fn merge_neighbor(indexed: &IndexedShell, short: EdgeId, v: u32) -> Option<(EdgeId, [u32; 2])> {
    let [a, b] = indexed.incident_edges(VertexId::new(v))? else { return None };
    let other = if *a == short {
        *b
    } else if *b == short {
        *a
    } else {
        return None;
    };
    let data = indexed.data();
    let small = indexed.edge(short)?;
    let neighbor = indexed.edge(other)?;
    if !exact_line(data, neighbor) {
        return None;
    }
    // Do not remove a periodic seam or an edge bounding just one face twice.
    for id in [short, other] {
        let [a, b] = indexed.edge_uses(id)? else { return None };
        if a.loop_id.face == b.loop_id.face {
            return None;
        }
    }
    let a = other_endpoint(small.vertices, v)?;
    let b = other_endpoint(neighbor.vertices, v)?;
    if a == b {
        return None;
    }
    let (pa, pm, pb) = (data.vertices[a as usize], data.vertices[v as usize], data.vertices[b as usize]);
    let axis = (0..3).find(|&i| pa[i] != pm[i])?;
    if (0..3).any(|i| i != axis && (pa[i] != pm[i] || pm[i] != pb[i])) {
        return None;
    }
    if !((pa[axis] < pm[axis] && pm[axis] < pb[axis]) || (pb[axis] < pm[axis] && pm[axis] < pa[axis])) {
        return None;
    }
    // Keep the short edge's stored direction when replacing its inner endpoint.
    let ends = if small.vertices[0] == v { [b, a] } else { [a, b] };
    Some((other, ends))
}

fn directed_vertices(shell: &crate::brep::Shell, use_: &crate::brep::EdgeUse) -> [u32; 2] {
    let [a, b] = shell.edges[use_.edge as usize].vertices;
    if use_.forward { [a, b] } else { [b, a] }
}

fn merge_records(shell: &crate::brep::Shell, short: EdgeId, other: EdgeId, vertex: u32, ends: [u32; 2]) -> Option<crate::brep::Shell> {
    let (short, other) = (short.index(), other.index());
    let mut next = shell.clone();
    let mut changed_wires = 0;
    for face in &mut next.faces {
        for wire in &mut face.loops {
            let s = wire.iter().position(|u| u.edge == short);
            let o = wire.iter().position(|u| u.edge == other);
            let (s, o) = match (s, o) {
                (None, None) => continue,
                (Some(s), Some(o)) => (s, o),
                _ => return None,
            };
            let n = wire.len();
            // Only ordinary loops with one use of each segment. Leave loops
            // with fewer than three remaining edges to a geometry-aware healer.
            if n < 4 || wire.iter().filter(|u| u.edge == short || u.edge == other).count() != 2 {
                return None;
            }
            let i = if (s + 1) % n == o {
                s
            } else if (o + 1) % n == s {
                o
            } else {
                return None;
            };
            let j = (i + 1) % n;
            let [start, m] = directed_vertices(shell, &wire[i]);
            let [m2, end] = directed_vertices(shell, &wire[j]);
            if m != vertex || m2 != vertex {
                return None;
            }
            let forward = if [start, end] == ends {
                true
            } else if [end, start] == ends {
                false
            } else {
                return None;
            };
            let merged = crate::brep::EdgeUse { edge: short, forward };
            if j == 0 {
                // The pair crosses the arbitrary cyclic origin of the wire.
                wire[0] = merged;
                wire.pop();
            } else {
                wire[i] = merged;
                wire.remove(j);
            }
            changed_wires += 1;
        }
    }
    if changed_wires != 2 {
        return None;
    }

    next.edges[short as usize] =
        crate::brep::Edge { vertices: ends, curve: Curve::Line { start: shell.vertices[ends[0] as usize], end: shell.vertices[ends[1] as usize] } };
    next.edges.remove(other as usize);
    next.vertices.remove(vertex as usize);
    for edge in &mut next.edges {
        for v in &mut edge.vertices {
            if *v == vertex {
                return None;
            }
            if *v > vertex {
                *v -= 1;
            }
        }
    }
    for use_ in next.faces.iter_mut().flat_map(|f| f.loops.iter_mut().flatten()) {
        if use_.edge == other {
            return None;
        }
        if use_.edge > other {
            use_.edge -= 1;
        }
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brep::{Brep, Edge, EdgeUse, Face, Frame, Shell, Surface, VERSION};

    const S: ShellId = ShellId::new(0);

    fn snapshot(shell: Shell) -> Result<BrepSnapshot, Invalid> {
        BrepSnapshot::new(Brep { version: VERSION, shells: vec![shell] })
    }

    fn indexed(s: &BrepSnapshot) -> Result<&IndexedShell, Invalid> {
        s.shell(S).ok_or(Invalid("missing test shell"))
    }

    fn tetra(scale: f64, origin: [f64; 3]) -> Shell {
        let unit = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let vertices: Vec<_> = unit.iter().map(|p| std::array::from_fn(|i| origin[i] + scale * p[i])).collect();
        let pairs = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];
        let edges = pairs
            .iter()
            .map(|&[a, b]| Edge { vertices: [a as u32, b as u32], curve: Curve::Line { start: vertices[a], end: vertices[b] } })
            .collect();
        let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]
            .into_iter()
            .map(|[a, b, c]| {
                let wire = [(a, b), (b, c), (c, a)]
                    .into_iter()
                    .map(|(u, v)| {
                        let e = pairs.iter().position(|&[x, y]| [x, y] == [u.min(v), u.max(v)]).unwrap_or(pairs.len());
                        EdgeUse { edge: e as u32, forward: u < v }
                    })
                    .collect();
                Face {
                    loops: vec![wire],
                    surface: Surface::Plane {
                        origin: vertices[a],
                        u_axis: std::array::from_fn(|i| unit[b][i] - unit[a][i]),
                        v_axis: std::array::from_fn(|i| unit[c][i] - unit[a][i]),
                    },
                    forward: true,
                }
            })
            .collect();
        Shell { vertices, edges, faces }
    }

    fn reverse(face: &mut Face) {
        face.forward = !face.forward;
        for wire in &mut face.loops {
            wire.reverse();
            for use_ in wire {
                use_.forward = !use_.forward;
            }
        }
    }

    #[test]
    fn tetra_audit_and_scale_independence() -> Result<(), Invalid> {
        // Shells must stay inside the validated model box (|coordinate| <= 1e12,
        // see `brep.rs`); the far-offset case sits one decade inside it.
        for (size, origin) in [(1e-12, [0.; 3]), (1., [0.; 3]), (1e12, [0.; 3]), (1e-3, [1e11; 3])] {
            let s = snapshot(tetra(size, origin))?;
            let sh = indexed(&s)?;
            assert!(sh.audit_topology().is_closed_oriented_manifold());
            assert_eq!(sh.audit_line_edges(0.)?.max_endpoint_gap, 0.);
            assert_eq!(sh.data().vertices.len() + sh.data().faces.len() - sh.data().edges.len(), 2);
        }
        Ok(())
    }

    #[test]
    fn all_face_flip_patterns_repair_without_geometry_changes() -> Result<(), Invalid> {
        let correct = tetra(1., [0.; 3]);
        for mask in 0..8 {
            let mut damaged = correct.clone();
            for f in 1..4 {
                if mask & (1 << (f - 1)) != 0 {
                    reverse(&mut damaged.faces[f]);
                }
            }
            let s = snapshot(damaged.clone())?;
            let (fixed, count) = s.with_repaired_shell_orientation(S)?;
            assert_eq!(count, (mask as u32).count_ones() as usize);
            assert_eq!(indexed(&fixed)?.data(), &correct);
            assert_eq!(indexed(&s)?.data(), &damaged);
            assert!(indexed(&fixed)?.audit_topology().is_closed_oriented_manifold());
            assert_eq!(s.shares_shell(&fixed, S), mask == 0);
            let (again, count) = fixed.with_repaired_shell_orientation(S)?;
            assert_eq!(count, 0);
            assert!(fixed.shares_shell(&again, S));
        }
        Ok(())
    }

    #[test]
    fn open_shell_and_triple_edge_are_not_repaired() -> Result<(), Invalid> {
        let mut open = tetra(1., [0.; 3]);
        open.faces.pop();
        let s = snapshot(open)?;
        let a = indexed(&s)?.audit_topology();
        assert_eq!(a.boundary_edges.len(), 3);
        assert!(a.nonmanifold_vertices.is_empty());
        assert!(s.with_repaired_shell_orientation(S).is_err());

        let mut triple = tetra(1., [0.; 3]);
        triple.faces.push(triple.faces[0].clone());
        let s = snapshot(triple)?;
        let a = indexed(&s)?.audit_topology();
        assert_eq!(a.nonmanifold_edges.len(), 3);
        assert_eq!(a.nonmanifold_vertices.len(), 3);
        assert!(s.with_repaired_shell_orientation(S).is_err());
        Ok(())
    }

    fn append_tetra(first: &mut Shell, second: Shell, share_vertex: bool) {
        let vo = first.vertices.len() as u32;
        let eo = first.edges.len() as u32;
        first.vertices.extend(second.vertices.into_iter().skip(share_vertex as usize));
        first.edges.extend(second.edges.into_iter().map(|mut e| {
            for v in &mut e.vertices {
                *v = if share_vertex && *v == 0 { 0 } else { *v + vo - share_vertex as u32 };
            }
            e
        }));
        first.faces.extend(second.faces.into_iter().map(|mut f| {
            for u in f.loops.iter_mut().flatten() {
                u.edge += eo;
            }
            f
        }));
    }

    #[test]
    fn disconnected_components_and_pinched_vertex_are_distinguished() -> Result<(), Invalid> {
        for share in [false, true] {
            let mut sh = tetra(1., [0.; 3]);
            append_tetra(&mut sh, tetra(-1., [0.; 3]), share);
            let s = snapshot(sh)?;
            let a = indexed(&s)?.audit_topology();
            assert_eq!(a.face_components, 2);
            assert!(a.boundary_edges.is_empty());
            assert!(a.nonmanifold_edges.is_empty());
            assert_eq!(a.nonmanifold_vertices, if share { vec![VertexId::new(0)] } else { vec![] });
            assert!(s.with_repaired_shell_orientation(S).is_err());
        }
        Ok(())
    }

    #[test]
    fn unused_records_are_reported_without_coordinate_welding() -> Result<(), Invalid> {
        let mut sh = tetra(1., [0.; 3]);
        sh.vertices.push(sh.vertices[0]);
        let mut e = sh.edges[0].clone();
        e.vertices[0] = 4;
        sh.edges.push(e);
        let s = snapshot(sh)?;
        let a = indexed(&s)?.audit_topology();
        assert_eq!(a.unused_vertices, vec![VertexId::new(4)]);
        assert_eq!(a.unused_edges, vec![EdgeId::new(6)]);
        assert!(!a.is_closed_manifold());
        Ok(())
    }

    fn torus() -> Shell {
        let frame = Frame { origin: [0.; 3], x_axis: [1., 0., 0.], y_axis: [0., 1., 0.] };
        let minor = Frame { origin: [3., 0., 0.], x_axis: [1., 0., 0.], y_axis: [0., 0., 1.] };
        let turn = [0., std::f64::consts::TAU];
        Shell {
            vertices: vec![[4., 0., 0.]],
            edges: vec![
                Edge { vertices: [0, 0], curve: Curve::CircleArc { frame: frame.clone(), radius: 4., angle: turn } },
                Edge { vertices: [0, 0], curve: Curve::CircleArc { frame: minor, radius: 1., angle: turn } },
            ],
            faces: vec![Face {
                loops: vec![vec![
                    EdgeUse { edge: 0, forward: true },
                    EdgeUse { edge: 1, forward: true },
                    EdgeUse { edge: 0, forward: false },
                    EdgeUse { edge: 1, forward: false },
                ]],
                surface: Surface::Torus { frame, major_radius: 3., minor_radius: 1., longitude: turn, meridian: turn },
                forward: true,
            }],
        }
    }

    #[test]
    fn periodic_seams_and_self_loop_endpoints_are_not_deduplicated() -> Result<(), Invalid> {
        let s = snapshot(torus())?;
        let sh = indexed(&s)?;
        assert!(sh.audit_topology().is_closed_oriented_manifold());
        assert_eq!(sh.audit_line_edges(1e-6)?.unchecked_curved_edges, 2);
        let (same, count) = s.with_repaired_shell_orientation(S)?;
        assert_eq!(count, 0);
        assert!(s.shares_shell(&same, S));

        let mut bad = torus();
        bad.faces[0].loops[0][2].forward = true;
        let s = snapshot(bad)?;
        let a = indexed(&s)?.audit_topology();
        assert!(a.is_closed_manifold());
        assert_eq!(a.orientation_conflicts, vec![EdgeId::new(0)]);
        assert!(s.with_repaired_shell_orientation(S).is_err());
        Ok(())
    }

    #[test]
    fn rational_freeform_patch_has_one_boundary_link_per_corner() -> Result<(), Invalid> {
        let vertices = vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 1.], [0., 1., 0.]];
        let edges = (0..4)
            .map(|i| Edge { vertices: [i as u32, ((i + 1) % 4) as u32], curve: Curve::Line { start: vertices[i], end: vertices[(i + 1) % 4] } })
            .collect();
        let face = Face {
            loops: vec![(0..4).map(|edge| EdgeUse { edge, forward: true }).collect()],
            surface: Surface::RationalSpline {
                u_knots: vec![0., 0., 1., 1.],
                v_knots: vec![0., 0., 1., 1.],
                homogeneous: vec![vec![[0., 0., 0., 1.], [0., 1., 0., 1.]], vec![[1., 0., 0., 1.], [1., 1., 1., 1.]]],
            },
            forward: true,
        };
        let s = snapshot(Shell { vertices, edges, faces: vec![face] })?;
        let sh = indexed(&s)?;
        let a = sh.audit_topology();
        assert_eq!(a.face_components, 1);
        assert_eq!(a.boundary_edges.len(), 4);
        assert!(a.nonmanifold_vertices.is_empty());
        assert!(!a.is_closed_manifold());
        assert_eq!(sh.audit_line_edges(0.)?.max_endpoint_gap, 0.);
        Ok(())
    }

    #[test]
    fn explicit_line_tolerance_and_endpoint_gaps() -> Result<(), Invalid> {
        let tiny = snapshot(tetra(1e-12, [0.; 3]))?;
        assert_eq!(indexed(&tiny)?.audit_line_edges(2e-12)?.short_edges.len(), 6);
        assert!(indexed(&tiny)?.audit_line_edges(0.)?.short_edges.is_empty());
        let mut sh = tetra(1., [0.; 3]);
        if let Curve::Line { start, .. } = &mut sh.edges[0].curve {
            start[2] = 1e-5;
        }
        let s = snapshot(sh)?;
        let sh = indexed(&s)?;
        let a = sh.audit_line_edges(1e-6)?;
        assert_eq!(a.mismatched_endpoints, vec![EdgeId::new(0)]);
        assert_eq!(a.max_endpoint_gap, 1e-5);
        assert!(sh.audit_line_edges(2e-5)?.mismatched_endpoints.is_empty());
        for invalid in [-1., f64::NAN, f64::INFINITY] {
            assert!(sh.audit_line_edges(invalid).is_err());
        }
        Ok(())
    }

    // Split tetra edge 0 at an exact point on its axis, preserving both
    // oriented boundary uses and making the first segment short.
    fn split_axis_edge(x: f64) -> Shell {
        let mut sh = tetra(1., [0.; 3]);
        let p = [x, 0., 0.];
        sh.vertices.push(p);
        sh.edges[0] = Edge { vertices: [0, 4], curve: Curve::Line { start: sh.vertices[0], end: p } };
        sh.edges.push(Edge { vertices: [4, 1], curve: Curve::Line { start: p, end: sh.vertices[1] } });
        for wire in sh.faces.iter_mut().flat_map(|f| f.loops.iter_mut()) {
            if let Some(i) = wire.iter().position(|u| u.edge == 0) {
                let second = EdgeUse { edge: 6, forward: wire[i].forward };
                let j = if second.forward { i + 1 } else { i };
                wire.insert(j, second);
            }
        }
        sh
    }

    #[test]
    fn merge_short_axis_edge_restores_exact_tetra_and_preserves_original() -> Result<(), Invalid> {
        let original = tetra(1., [0.; 3]);
        for x in [1e-12, 1e-6, 0.125] {
            let split = split_axis_edge(x);
            let s = snapshot(split.clone())?;
            assert!(indexed(&s)?.audit_topology().is_closed_oriented_manifold());
            assert!(s.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), x / 2.).is_err());
            let fixed = s.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), x)?;
            assert_eq!(indexed(&fixed)?.data(), &original);
            assert_eq!(indexed(&s)?.data(), &split);
            assert!(indexed(&fixed)?.audit_topology().is_closed_oriented_manifold());
            assert_eq!(indexed(&fixed)?.audit_line_edges(0.)?.max_endpoint_gap, 0.);
        }
        Ok(())
    }

    #[test]
    fn merge_crosses_wire_origin_but_never_moves_a_corner() -> Result<(), Invalid> {
        let mut split = split_axis_edge(1e-6);
        // Rotate an affected wire so the two segments straddle the cyclic
        // origin. Its locus must still be restored.
        let wire = &mut split.faces[0].loops[0];
        let i = wire.iter().position(|u| u.edge == 0).ok_or(Invalid("missing split edge"))?;
        wire.rotate_left(i);
        let s = snapshot(split)?;
        let fixed = s.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), 1e-6)?;
        let sh = indexed(&fixed)?;
        assert!(sh.audit_topology().is_closed_oriented_manifold());
        assert_eq!((sh.data().vertices.len(), sh.data().edges.len(), sh.data().faces.len()), (4, 6, 4));
        assert_eq!(sh.audit_line_edges(0.)?.max_endpoint_gap, 0.);
        assert!(fixed.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), 2.).is_err());
        assert!(s.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), f64::NAN).is_err());

        let periodic = snapshot(torus())?;
        assert!(periodic.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), 100.).is_err());
        Ok(())
    }

    #[test]
    fn merge_rejects_noncollinear_or_inexact_carriers() -> Result<(), Invalid> {
        let mut kink = split_axis_edge(1e-6);
        kink.vertices[4][1] = 1e-6;
        if let Curve::Line { end, .. } = &mut kink.edges[0].curve {
            end[1] = 1e-6;
        }
        if let Curve::Line { start, .. } = &mut kink.edges[6].curve {
            start[1] = 1e-6;
        }
        let s = snapshot(kink)?;
        assert!(s.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), 2e-6).is_err());
        let mut gap = split_axis_edge(1e-6);
        if let Curve::Line { end, .. } = &mut gap.edges[0].curve {
            end[0] += 1e-12;
        }
        let s = snapshot(gap)?;
        assert!(s.with_merged_short_axis_aligned_edge(S, EdgeId::new(0), 2e-6).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "manual timing; run with --release --ignored --nocapture"]
    fn benchmark_audit_and_repair() -> Result<(), Invalid> {
        let mut sh = tetra(1., [0.; 3]);
        reverse(&mut sh.faces[1]);
        let s = snapshot(sh)?;
        let sh = indexed(&s)?;
        let n = 10_000;
        let start = std::time::Instant::now();
        for _ in 0..n {
            std::hint::black_box(sh.audit_topology());
        }
        let audit_time = start.elapsed();
        let start = std::time::Instant::now();
        let mut repaired = 0;
        for _ in 0..n {
            let (fixed, changed) = s.with_repaired_shell_orientation(S)?;
            assert!(indexed(&fixed)?.audit_topology().is_closed_oriented_manifold());
            repaired += changed;
            std::hint::black_box(fixed);
        }
        let repair_time = start.elapsed();
        assert_eq!(repaired, n);
        eprintln!("audit {n} cases: {audit_time:?}; orientation repair + verification {n} cases: {repair_time:?}");
        Ok(())
    }
}
