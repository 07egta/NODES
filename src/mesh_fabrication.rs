//! Indexed triangular mesh analysis and editing. No external dependencies.
//! Index topology and oriented volume are not self-intersection or printability tests.
use crate::engine::{
    as_mesh, cancelled, checked_size, cross, dot, finite_point, length, num, shape, sub,
    validate_mesh,
};
use crate::model::*;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

mod closest_index;
mod topology_ops;
pub use topology_ops::{
    TopologySummary, boundary_loops, face_component_ids, split_islands, topology_summary,
};

type P = [f64; 3];
type Edge = (u32, u32);
type Uses = BTreeMap<Edge, Vec<(usize, bool)>>;
fn edge(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: P, x: f64) -> P {
    a.map(|v| v * x)
}
fn midpoint(a: P, b: P) -> P {
    mul(add(a, b), 0.5)
}
fn tick(i: usize, stop: &dyn Fn() -> bool) -> Result<(), String> {
    if i.is_multiple_of(512) {
        cancelled(stop)?;
    }
    Ok(())
}
fn raw_check(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<(), String> {
    checked_size(m.vertices.len(), m.triangles.len())?;
    for (i, p) in m.vertices.iter().enumerate() {
        tick(i, stop)?;
        if !finite_point(*p) {
            return Err("無効な頂点座標です。".into());
        }
    }
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        if t.iter().any(|&v| v as usize >= m.vertices.len()) {
            return Err("面の頂点番号が範囲外です。".into());
        }
    }
    Ok(())
}
fn topology(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Uses, String> {
    raw_check(m, stop)?;
    let mut edges = Uses::new();
    for (f, t) in m.triangles.iter().enumerate() {
        tick(f, stop)?;
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            edges.entry(edge(a, b)).or_default().push((f, a < b));
        }
    }
    Ok(edges)
}
fn pos_key(p: P) -> [u64; 3] {
    p.map(|x| if x == 0. { 0 } else { x.to_bits() })
}
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}
fn union(parent: &mut [usize], a: usize, b: usize) {
    let a = root(parent, a);
    let b = root(parent, b);
    if a != b {
        parent[b] = a;
    }
}
fn corner(triangles: &[[u32; 3]], f: usize, v: u32) -> Option<usize> {
    triangles[f].iter().position(|&x| x == v).map(|k| 3 * f + k)
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Audit {
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub orientation_conflicts: usize,
    pub non_manifold_vertices: usize,
    pub duplicate_vertices: usize,
    pub duplicate_faces: usize,
    pub degenerate_faces: usize,
    pub isolated_vertices: usize,
}
impl Audit {
    /// Necessary indexed-topology conditions only; no self-intersection or nesting test.
    pub fn closed_oriented(&self) -> bool {
        self.boundary_edges == 0
            && self.non_manifold_edges == 0
            && self.orientation_conflicts == 0
            && self.non_manifold_vertices == 0
            && self.duplicate_faces == 0
            && self.degenerate_faces == 0
    }
}
pub fn audit(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Audit, String> {
    raw_check(m, stop)?;
    let mut r = audit_topology(m.vertices.len(), &m.triangles, stop)?;
    let mut coords = HashSet::new();
    for (i, &p) in m.vertices.iter().enumerate() {
        tick(i, stop)?;
        if !coords.insert(pos_key(p)) {
            r.duplicate_vertices += 1;
        }
    }
    for (f, t) in m.triangles.iter().enumerate() {
        tick(f, stop)?;
        let [a, b, c] = t.map(|v| m.vertices[v as usize]);
        if length(cross(sub(b, a), sub(c, a))) < 1e-12 {
            r.degenerate_faces += 1;
        }
    }
    Ok(r)
}

#[cfg(test)]
// Auditing only needs the first two incident faces, unlike editing operations
// that need every face in `Uses`. Avoid one heap allocation for every edge.
struct AuditEdge {
    first: usize,
    second: usize,
    count: u32,
    direction: i32,
}

/// Bound the eager first-pass reservation so a duplicate-heavy export (many
/// faces, few unique pairs) does not reserve memory proportional to its face
/// count. Ordinary input still grows to its unique edge/face count.
#[cfg(test)]
const MAX_EAGER_FACE_ESTIMATE: usize = 16_384;

#[cfg(test)]
fn audit_capacity_estimates(triangles: usize) -> (usize, usize) {
    let faces = triangles.min(MAX_EAGER_FACE_ESTIMATE);
    (faces, faces.saturating_mul(3) / 2)
}

/// Shared indexed topology analysis for engine meshes and welded export data.
/// Callers enforce their own vertex/face budgets and validate coordinates. This
/// function checks all indices, but deliberately imposes no engine-specific cap:
/// an export may aggregate several individually valid meshes. Geometry-related
/// fields (`duplicate_vertices`, `degenerate_faces`) remain the caller's job.
///
/// Edges and sorted face keys are grouped by their lowest vertex with a
/// counting sort (CSR) instead of hash maps. Each group keeps face/corner
/// order, so the first and second face of an edge are the same as with the
/// previous insertion-ordered map. No result depends on group order.
///
/// Memory: unlike a hash map, the CSR tables are sized by the input, not by
/// its unique edges and faces, so duplicate-heavy input does not shrink them.
/// Transient use is bounded by 36 bytes per face for the edge uses (12 per
/// corner), 8 per face for the face keys (freed before the union-find array)
/// and 32 per vertex for offsets: at most 60 bytes per face together with the
/// 24-byte-per-face union-find array the previous audit already allocated.
/// That is linear in the caller's own face budget (5 times the 12-byte input
/// triangle). Face numbers are stored as `u32`, so more than `u32::MAX` faces
/// is refused with the same size error as a corner-count overflow.
/// Cancellation is checked every 512 faces, vertices or edges in each pass.
pub(crate) fn audit_topology(
    vertex_count: usize,
    triangles: &[[u32; 3]],
    stop: &dyn Fn() -> bool,
) -> Result<Audit, String> {
    cancelled(stop)?;
    const TOO_LARGE: &str = "面の頂点数が大きすぎます。";
    let corner_count = triangles.len().checked_mul(3).ok_or(TOO_LARGE)?;
    u32::try_from(triangles.len()).map_err(|_| TOO_LARGE)?;
    let mut r = Audit::default();
    let mut edge_start = vec![0usize; vertex_count + 1];
    let mut face_start = vec![0usize; vertex_count + 1];
    let mut used = vec![false; vertex_count];
    for (f, t) in triangles.iter().enumerate() {
        tick(f, stop)?;
        for &v in t {
            let Some(slot) = used.get_mut(v as usize) else {
                return Err("面の頂点番号が範囲外です。".into());
            };
            *slot = true;
        }
        for k in 0..3 {
            edge_start[t[k].min(t[(k + 1) % 3]) as usize + 1] += 1;
        }
        face_start[t[0].min(t[1]).min(t[2]) as usize + 1] += 1;
    }
    r.isolated_vertices = used.iter().filter(|&&v| !v).count();
    drop(used);
    for v in 0..vertex_count {
        edge_start[v + 1] += edge_start[v];
        face_start[v + 1] += face_start[v];
    }
    let mut edge_uses = vec![EdgeUse::default(); corner_count];
    let mut face_keys = vec![[0u32; 2]; triangles.len()];
    let mut edge_next = edge_start.clone();
    let mut face_next = face_start.clone();
    for (f, t) in triangles.iter().enumerate() {
        tick(f, stop)?;
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let low = a.min(b) as usize;
            edge_uses[edge_next[low]] = EdgeUse {
                other: a.max(b),
                ascending: a < b,
                // Checked above: the face count fits in u32.
                face: f as u32,
            };
            edge_next[low] += 1;
        }
        let mut key = *t;
        key.sort_unstable();
        face_keys[face_next[key[0] as usize]] = [key[1], key[2]];
        face_next[key[0] as usize] += 1;
    }
    drop(edge_next);
    drop(face_next);
    for v in 0..vertex_count {
        tick(v, stop)?;
        let keys = &mut face_keys[face_start[v]..face_start[v + 1]];
        keys.sort_unstable();
        r.duplicate_faces += keys.len() - keys.chunk_by(|x, y| x == y).count();
    }
    drop(face_keys);
    // Union face corners across each two-sided edge. A disconnected fan at one
    // vertex is non-manifold even when every incident edge has at most two faces.
    let mut parent: Vec<usize> = (0..corner_count).collect();
    let mut boundary_degree = vec![0u32; vertex_count];
    let mut bad = vec![false; vertex_count];
    let mut edge_index = 0;
    for low in 0..vertex_count {
        let uses = &mut edge_uses[edge_start[low]..edge_start[low + 1]];
        // Stable: equal edges keep their face/corner insertion order.
        uses.sort_by_key(|u| u.other);
        for group in uses.chunk_by(|x, y| x.other == y.other) {
            tick(edge_index, stop)?;
            edge_index += 1;
            let (a, b) = (low as u32, group[0].other);
            match group {
                [_] => {
                    r.boundary_edges += 1;
                    boundary_degree[a as usize] += 1;
                    boundary_degree[b as usize] += 1;
                }
                [first, second] => {
                    if first.ascending == second.ascending {
                        r.orientation_conflicts += 1;
                    }
                    for v in [a, b] {
                        if let (Some(x), Some(y)) = (
                            corner(triangles, first.face as usize, v),
                            corner(triangles, second.face as usize, v),
                        ) {
                            union(&mut parent, x, y);
                        }
                    }
                }
                _ => {
                    r.non_manifold_edges += 1;
                    bad[a as usize] = true;
                    bad[b as usize] = true;
                }
            }
        }
    }
    drop(edge_uses);
    let mut first = vec![usize::MAX; vertex_count];
    for (f, t) in triangles.iter().enumerate() {
        tick(f, stop)?;
        for (k, &v) in t.iter().enumerate() {
            let v = v as usize;
            let x = root(&mut parent, 3 * f + k);
            if first[v] == usize::MAX {
                first[v] = x;
            } else if first[v] != x {
                bad[v] = true;
            }
        }
    }
    for (i, &d) in boundary_degree.iter().enumerate() {
        if d != 0 && d != 2 {
            bad[i] = true;
        }
    }
    r.non_manifold_vertices = bad.iter().filter(|&&x| x).count();
    Ok(r)
}

/// One face corner's edge, stored under the edge's lower vertex (12 bytes).
#[derive(Clone, Copy, Default)]
struct EdgeUse {
    other: u32,
    face: u32,
    /// The face traverses the edge from the lower to the higher vertex.
    ascending: bool,
}

/// Fast deterministic hashing for the integer keys of topology audits (welded
/// vertex IDs and quantized coordinates). The std SipHash default dominated
/// the viewport's per-scene print check. Audit results never depend on map
/// iteration order: the std hasher is already randomly seeded per process.
/// Keys mix with a multiply-rotate step and finish with the MurmurHash3
/// 64-bit avalanche, so regular grids and quantized coordinates still spread
/// across both the high and low bits used by the table.
#[derive(Clone, Copy, Default)]
pub(crate) struct TopologyHasher(u64);

impl std::hash::Hasher for TopologyHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for chunk in chunks {
            self.write_u64(u64::from_le_bytes(*chunk));
        }
        if !rest.is_empty() {
            let mut word = [0u8; 8];
            word[..rest.len()].copy_from_slice(rest);
            // Distinguish a short tail from a zero-padded full word.
            self.write_u64(u64::from_le_bytes(word) ^ ((rest.len() as u64) << 59));
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.write_u64(u64::from(value));
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
}

pub(crate) type TopologyKeys = std::hash::BuildHasherDefault<TopologyHasher>;

/// The previous hash-map audit, kept as an independent reference for the
/// CSR implementation. Tests run it with std's randomly seeded hasher.
#[cfg(test)]
pub(crate) fn audit_topology_hashed<S: std::hash::BuildHasher + Default>(
    vertex_count: usize,
    triangles: &[[u32; 3]],
    stop: &dyn Fn() -> bool,
) -> Result<Audit, String> {
    cancelled(stop)?;
    let corner_count = triangles
        .len()
        .checked_mul(3)
        .ok_or("面の頂点数が大きすぎます。")?;
    let mut r = Audit::default();
    // A closed indexed mesh has about 3/2 edges per face. Pre-size only from
    // the bounded face estimate; unique input still grows both maps normally.
    // Capacity does not affect any audit result.
    let (face_estimate, edge_estimate) = audit_capacity_estimates(triangles.len());
    let mut edges: HashMap<Edge, AuditEdge, S> =
        HashMap::with_capacity_and_hasher(edge_estimate, S::default());
    let mut faces: HashSet<[u32; 3], S> =
        HashSet::with_capacity_and_hasher(face_estimate, S::default());
    let mut used = vec![false; vertex_count];
    for (f, t) in triangles.iter().enumerate() {
        tick(f, stop)?;
        for &v in t {
            let Some(slot) = used.get_mut(v as usize) else {
                return Err("面の頂点番号が範囲外です。".into());
            };
            *slot = true;
        }
        let mut key = *t;
        key.sort_unstable();
        if !faces.insert(key) {
            r.duplicate_faces += 1;
        }
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let entry = edges.entry(edge(a, b)).or_insert(AuditEdge {
                first: f,
                second: f,
                count: 0,
                direction: 0,
            });
            if entry.count == 1 {
                entry.second = f;
            }
            entry.count = entry.count.saturating_add(1);
            entry.direction = entry.direction.saturating_add(if a < b { 1 } else { -1 });
        }
    }
    r.isolated_vertices = used.iter().filter(|&&v| !v).count();
    drop(used);
    drop(faces);
    // Union face corners across each two-sided edge. A disconnected fan at one
    // vertex is non-manifold even when every incident edge has at most two faces.
    let mut parent: Vec<usize> = (0..corner_count).collect();
    let mut boundary_degree = vec![0u32; vertex_count];
    let mut bad = vec![false; vertex_count];
    for (i, (&(a, b), uses)) in edges.iter().enumerate() {
        tick(i, stop)?;
        match uses.count {
            1 => {
                r.boundary_edges += 1;
                boundary_degree[a as usize] += 1;
                boundary_degree[b as usize] += 1;
            }
            2 => {
                if uses.direction != 0 {
                    r.orientation_conflicts += 1;
                }
                for v in [a, b] {
                    if let (Some(x), Some(y)) = (
                        corner(triangles, uses.first, v),
                        corner(triangles, uses.second, v),
                    ) {
                        union(&mut parent, x, y);
                    }
                }
            }
            _ => {
                r.non_manifold_edges += 1;
                bad[a as usize] = true;
                bad[b as usize] = true;
            }
        }
    }
    let mut first = vec![usize::MAX; vertex_count];
    for (f, t) in triangles.iter().enumerate() {
        tick(f, stop)?;
        for (k, &v) in t.iter().enumerate() {
            let v = v as usize;
            let x = root(&mut parent, 3 * f + k);
            if first[v] == usize::MAX {
                first[v] = x;
            } else if first[v] != x {
                bad[v] = true;
            }
        }
    }
    for (i, &d) in boundary_degree.iter().enumerate() {
        if d != 0 && d != 2 {
            bad[i] = true;
        }
    }
    r.non_manifold_vertices = bad.iter().filter(|&&x| x).count();
    Ok(r)
}
pub fn area_center(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<(f64, P), String> {
    raw_check(m, stop)?;
    let mut origin = None;
    let (mut area, mut moment) = (0., [0.; 3]);
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let [a, b, c] = t.map(|v| m.vertices[v as usize]);
        // Form the edges from the face itself. Subtracting a distant mesh-wide
        // centroid anchor first can erase a short edge before taking the cross.
        let w = 0.5 * length(cross(sub(b, a), sub(c, a)));
        if w > 0. {
            let base = *origin.get_or_insert(a);
            area += w;
            moment = add(
                moment,
                mul(add(add(sub(a, base), sub(b, base)), sub(c, base)), w / 3.),
            );
        }
    }
    // The first measured face supplies the anchor, not a stray unused vertex.
    let center = origin.map_or_else(
        || m.vertices.first().copied().unwrap_or([0.; 3]),
        |base| add(base, mul(moment, 1. / area)),
    );
    Ok((area, center))
}
/// Oriented surface integral. Rejects open/non-manifold/inconsistent topology;
/// intersecting or incorrectly nested shells can still give misleading results.
pub fn signed_volume(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<f64, String> {
    let r = audit(m, stop)?;
    if m.triangles.is_empty() || !r.closed_oriented() {
        return Err("体積には閉じた一貫したメッシュが必要です。".into());
    }
    // A shared world origin produces cancellation between distant shells, and
    // an unused vertex must not choose the origin. After the manifold audit,
    // vertex-connected components and surface shells are the same here.
    let mut shells: Vec<usize> = (0..m.vertices.len()).collect();
    for (i, &[a, b, c]) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        union(&mut shells, a as usize, b as usize);
        union(&mut shells, a as usize, c as usize);
    }
    let (mut sum, mut correction) = (0., 0.);
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let origin = m.vertices[root(&mut shells, t[0] as usize)];
        let [a, b, c] = t.map(|v| sub(m.vertices[v as usize], origin));
        let x = dot(a, cross(b, c)) / 6. - correction;
        let next = sum + x;
        correction = (next - sum) - x;
        sum = next;
    }
    if sum.is_finite() {
        Ok(sum)
    } else {
        Err("体積が有限ではありません。".into())
    }
}
pub fn weld_exact(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    let mut ids = HashMap::new();
    let mut vertices = Vec::new();
    let mut map = Vec::with_capacity(m.vertices.len());
    for (i, &p) in m.vertices.iter().enumerate() {
        tick(i, stop)?;
        let id = *ids.entry(pos_key(p)).or_insert_with(|| {
            let id = vertices.len() as u32;
            vertices.push(p);
            id
        });
        map.push(id);
    }
    let mut triangles = Vec::with_capacity(m.triangles.len());
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        triangles.push(t.map(|v| map[v as usize]));
    }
    let out = Mesh {
        vertices,
        triangles,
    };
    validate_mesh(&out, stop)?;
    Ok(out)
}
/// Orient neighbors consistently without guessing the exterior of nested shells.
pub fn unify(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    validate_mesh(m, stop)?;
    let edges = topology(m, stop)?;
    let mut adjacency = vec![Vec::<(usize, bool)>::new(); m.triangles.len()];
    for (i, us) in edges.values().enumerate() {
        tick(i, stop)?;
        match us.as_slice() {
            [_] => (),
            [(a, x), (b, y)] => {
                adjacency[*a].push((*b, x == y));
                adjacency[*b].push((*a, x == y));
            }
            _ => return Err("非多様体の辺は法線統一できません。".into()),
        }
    }
    let mut flip = vec![None; m.triangles.len()];
    let mut q = VecDeque::new();
    for start in 0..flip.len() {
        tick(start, stop)?;
        if flip[start].is_some() {
            continue;
        }
        flip[start] = Some(false);
        q.push_back(start);
        let mut visited = 0;
        while let Some(f) = q.pop_front() {
            tick(visited, stop)?;
            visited += 1;
            let sign = flip[f].ok_or("面の向きが未確定です。")?;
            for &(g, x) in &adjacency[f] {
                let required = sign ^ x;
                match flip[g] {
                    Some(v) if v != required => {
                        return Err("一貫した向きにできないメッシュです。".into());
                    }
                    Some(_) => (),
                    None => {
                        flip[g] = Some(required);
                        q.push_back(g);
                    }
                }
            }
        }
    }
    let mut out = m.clone();
    for (i, t) in out.triangles.iter_mut().enumerate() {
        tick(i, stop)?;
        if flip[i] == Some(true) {
            t.swap(1, 2);
        }
    }
    Ok(out)
}
/// Scales each axis about the centre of the bounding box, so the part stays where it is.
/// A scale of 1 on every axis leaves the vertices exactly as they are.
fn scale_about_centre(m: &Mesh, s: [f64; 3], stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if s.iter().any(|v| !v.is_finite() || *v <= 0.) {
        return Err("倍率は 0 より大きい数で指定してください。".into());
    }
    if s == [1., 1., 1.] {
        return Ok(m.clone());
    }
    let (lo, hi) = bounds(m)?;
    let centre = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.);
    let mut out = m.clone();
    for (i, p) in out.vertices.iter_mut().enumerate() {
        tick(i, stop)?;
        for (k, c) in p.iter_mut().enumerate() {
            *c = centre[k] + (*c - centre[k]) * s[k];
        }
    }
    Ok(out)
}

/// Solves a 3 x 3 system by Cramer's rule. `None` when the matrix is singular.
fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(a);
    if !(d.is_finite() && d.abs() > 1e-300) {
        return None;
    }
    let mut x = [0.; 3];
    for (k, xk) in x.iter_mut().enumerate() {
        let mut mk = a;
        for (i, row) in mk.iter_mut().enumerate() {
            row[k] = b[i];
        }
        *xk = det(mk) / d;
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Offsets the surface by `distance` along the face normals (+ is outward). Each vertex
/// moves so that every face it touches moves by `distance`, so corners keep their angles
/// and a hole's wall moves radially. Topology is unchanged. Vertices whose solution is
/// unusably long (very sharp spikes) fall back to the mean normal.
pub fn offset_mitred(m: &Mesh, distance: f64, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !distance.is_finite() {
        return Err("オフセット量が無効です。".into());
    }
    if distance == 0. {
        return Ok(m.clone());
    }
    let nv = m.vertices.len();
    let mut normal_sq = vec![[[0.0f64; 3]; 3]; nv];
    let mut normal_sum = vec![[0.0f64; 3]; nv];
    for (k, t) in m.triangles.iter().enumerate() {
        tick(k, stop)?;
        let corners = t.map(|v| m.vertices.get(v as usize).copied());
        let [Some(p), Some(q), Some(r)] = corners else {
            return Err("メッシュの頂点番号が無効です。".into());
        };
        let c = cross(sub(q, p), sub(r, p));
        let len = dot(c, c).sqrt();
        if !(len.is_finite() && len > 1e-18) {
            continue;
        }
        let n = c.map(|x| x / len);
        for &v in t {
            let v = v as usize;
            for (i, s) in normal_sum[v].iter_mut().enumerate() {
                *s += n[i];
            }
            for (i, row) in normal_sq[v].iter_mut().enumerate() {
                for (j, cell) in row.iter_mut().enumerate() {
                    *cell += n[i] * n[j];
                }
            }
        }
    }
    let mut vertices = Vec::with_capacity(nv);
    for (v, p) in m.vertices.iter().enumerate() {
        tick(v, stop)?;
        let sum = normal_sum[v];
        let len = dot(sum, sum).sqrt();
        if len.partial_cmp(&1e-12) != Some(std::cmp::Ordering::Greater) {
            vertices.push(*p);
            continue;
        }
        let trace = normal_sq[v][0][0] + normal_sq[v][1][1] + normal_sq[v][2][2];
        let ridge = 1e-12 * trace.max(1.);
        let mut a = normal_sq[v];
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += ridge;
        }
        let rhs = sum.map(|c| c * distance);
        let limit = 10. * distance.abs();
        let step = solve3(a, rhs)
            .filter(|x| dot(*x, *x).sqrt() <= limit)
            .unwrap_or_else(|| sum.map(|c| c * distance / len));
        vertices.push(add(*p, step));
    }
    let moved = vertices.clone();
    let out = Mesh {
        vertices,
        triangles: m.triangles.clone(),
    };
    crate::mesh_tools::check_offset_sweep(m, &moved, stop)?;
    Ok(out)
}

pub fn smooth(
    m: &Mesh,
    iterations: usize,
    amount: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    validate_mesh(m, stop)?;
    if iterations > 20 || !amount.is_finite() || !(0.0..=1.0).contains(&amount) {
        return Err("平滑化の設定が範囲外です。".into());
    }
    let r = audit(m, stop)?;
    if r.non_manifold_edges > 0 || r.non_manifold_vertices > 0 || r.duplicate_faces > 0 {
        return Err("平滑化には多様体メッシュが必要です。".into());
    }
    if iterations == 0 || amount == 0. {
        cancelled(stop)?;
        return Ok(m.clone());
    }
    let edges = topology(m, stop)?;
    let mut neighbors = vec![Vec::<usize>::new(); m.vertices.len()];
    let mut fixed = vec![false; m.vertices.len()];
    for (i, (&(a, b), us)) in edges.iter().enumerate() {
        tick(i, stop)?;
        let (a, b) = (a as usize, b as usize);
        neighbors[a].push(b);
        neighbors[b].push(a);
        if us.len() == 1 {
            fixed[a] = true;
            fixed[b] = true;
        }
    }
    // Release the temporary edge map and reuse two Jacobi buffers. Fixed and
    // isolated vertices are initialized identically in both and never written.
    drop(edges);
    let mut out = m.clone();
    let mut next = out.vertices.clone();
    for _ in 0..iterations {
        cancelled(stop)?;
        for (i, ns) in neighbors.iter().enumerate() {
            tick(i, stop)?;
            if fixed[i] || ns.is_empty() {
                continue;
            }
            let mean = mul(
                ns.iter().fold([0.; 3], |s, &j| add(s, out.vertices[j])),
                1. / ns.len() as f64,
            );
            next[i] = add(mul(out.vertices[i], 1. - amount), mul(mean, amount));
        }
        std::mem::swap(&mut out.vertices, &mut next);
        validate_mesh(&out, stop)?;
    }
    Ok(out)
}
fn limits(v: usize, t: usize) -> Result<(), String> {
    checked_size(v, t)?;
    if v.saturating_add(t.saturating_mul(3)) > MAX_TOTAL_WEIGHT / 2 {
        return Err("細分化結果がノードの計算量上限を超えます。".into());
    }
    Ok(())
}
/// Split each triangle into four, sharing one midpoint per indexed edge.
pub fn subdivide(m: &Mesh, levels: usize, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    validate_mesh(m, stop)?;
    if levels > 5 {
        return Err("細分化は5段までです。".into());
    }
    let mut out = m.clone();
    for _ in 0..levels {
        cancelled(stop)?;
        let edges = topology(&out, stop)?;
        limits(out.vertices.len() + edges.len(), out.triangles.len() * 4)?;
        let mut mid = BTreeMap::new();
        for (i, &(a, b)) in edges.keys().enumerate() {
            tick(i, stop)?;
            let id = out.vertices.len() as u32;
            out.vertices
                .push(midpoint(out.vertices[a as usize], out.vertices[b as usize]));
            mid.insert((a, b), id);
        }
        let mut faces = Vec::with_capacity(out.triangles.len() * 4);
        for (i, &[a, b, c]) in out.triangles.iter().enumerate() {
            tick(i, stop)?;
            let (ab, bc, ca) = (mid[&edge(a, b)], mid[&edge(b, c)], mid[&edge(c, a)]);
            faces.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        out.triangles = faces;
    }
    validate_mesh(&out, stop)?;
    Ok(out)
}
/// A finite Catmull-Clark approximation. Internally retain quads between levels.
/// Boundary edges use midpoint rules; interior creases are not implemented.
pub fn catmull_clark(m: &Mesh, levels: usize, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    validate_mesh(m, stop)?;
    if levels > 5 {
        return Err("Catmull–Clarkは5段までです。".into());
    }
    if levels == 0 {
        return Ok(m.clone());
    }
    let report = audit(m, stop)?;
    if report.non_manifold_edges > 0
        || report.non_manifold_vertices > 0
        || report.orientation_conflicts > 0
        || report.duplicate_faces > 0
        || report.isolated_vertices > 0
    {
        return Err("SubDには向きのそろった多様体制御メッシュが必要です。".into());
    }
    let mut points = m.vertices.clone();
    let mut faces: Vec<Vec<u32>> = m.triangles.iter().map(|t| t.to_vec()).collect();
    for _ in 0..levels {
        cancelled(stop)?;
        let n = points.len();
        let mut edges: BTreeMap<Edge, Vec<usize>> = BTreeMap::new();
        let mut fpoints = Vec::with_capacity(faces.len());
        let mut fsum = vec![[0.; 3]; n];
        let mut fcount = vec![0usize; n];
        let mut quads = 0usize;
        for (f, vs) in faces.iter().enumerate() {
            tick(f, stop)?;
            quads += vs.len();
            let p = mul(
                vs.iter().fold([0.; 3], |s, &v| add(s, points[v as usize])),
                1. / vs.len() as f64,
            );
            fpoints.push(p);
            for (k, &v) in vs.iter().enumerate() {
                let i = v as usize;
                fsum[i] = add(fsum[i], p);
                fcount[i] += 1;
                edges
                    .entry(edge(v, vs[(k + 1) % vs.len()]))
                    .or_default()
                    .push(f);
            }
        }
        limits(n + edges.len() + faces.len(), quads * 2)?;
        let mut next = points.clone();
        let mut esum = vec![[0.; 3]; n];
        let mut ecount = vec![0usize; n];
        let mut boundary = vec![Vec::<u32>::new(); n];
        let mut ids = BTreeMap::new();
        for (i, (&(a, b), adj)) in edges.iter().enumerate() {
            tick(i, stop)?;
            let (u, v) = (points[a as usize], points[b as usize]);
            let mid = midpoint(u, v);
            for k in [a as usize, b as usize] {
                esum[k] = add(esum[k], mid);
                ecount[k] += 1;
            }
            let p = match adj.as_slice() {
                [_] => {
                    boundary[a as usize].push(b);
                    boundary[b as usize].push(a);
                    mid
                }
                [f, g] => mul(add(add(u, v), add(fpoints[*f], fpoints[*g])), 0.25),
                _ => return Err("SubDの非多様体辺です。".into()),
            };
            ids.insert((a, b), next.len() as u32);
            next.push(p);
        }
        for i in 0..n {
            tick(i, stop)?;
            next[i] = match boundary[i].as_slice() {
                [a, b] => add(
                    mul(points[i], 0.75),
                    mul(add(points[*a as usize], points[*b as usize]), 0.125),
                ),
                [] if fcount[i] > 0 && ecount[i] == fcount[i] => {
                    let v = fcount[i] as f64;
                    mul(
                        add(
                            add(mul(fsum[i], 1. / v), mul(esum[i], 2. / v)),
                            mul(points[i], v - 3.),
                        ),
                        1. / v,
                    )
                }
                _ => return Err("SubDの境界または頂点ファンが無効です。".into()),
            };
        }
        let face_start = next.len() as u32;
        next.extend(fpoints);
        let mut refined = Vec::with_capacity(quads);
        for (f, vs) in faces.iter().enumerate() {
            tick(f, stop)?;
            for (k, &v) in vs.iter().enumerate() {
                let a = vs[(k + 1) % vs.len()];
                let b = vs[(k + vs.len() - 1) % vs.len()];
                refined.push(vec![
                    v,
                    ids[&edge(v, a)],
                    face_start + f as u32,
                    ids[&edge(b, v)],
                ]);
            }
        }
        points = next;
        faces = refined;
    }
    let mut triangles = Vec::with_capacity(faces.len() * 2);
    for (i, q) in faces.iter().enumerate() {
        tick(i, stop)?;
        triangles.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
    }
    let out = Mesh {
        vertices: points,
        triangles,
    };
    validate_mesh(&out, stop)?;
    Ok(out)
}
fn closest_segment(p: P, a: P, b: P) -> P {
    let d = sub(b, a);
    let dd = dot(d, d);
    if dd == 0. {
        a
    } else {
        add(a, mul(d, (dot(sub(p, a), d) / dd).clamp(0., 1.)))
    }
}
/// All node-local outputs refer to the same winning triangle and query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshClosestHit {
    pub point: [f64; 3],
    /// Zero-based index into the original NODES triangle array.
    pub face_index: usize,
    /// Unsigned Euclidean distance in model coordinate units.
    pub distance: f64,
    /// Triangle-local weights in vertex order, not a native GH Mesh Parameter.
    /// None if numerical conditioning prevents a meaningful parameter.
    pub barycentric: Option<[f64; 3]>,
}

/// Preserve the existing point-only API and saved graph output.
pub fn closest_point(m: &Mesh, p: P, stop: &dyn Fn() -> bool) -> Result<P, String> {
    Ok(closest_point_hit(m, p, stop)?.point)
}

/// Keep the existing full triangle scan and candidate selection; retain the
/// winning original face index rather than attempting a second search.
pub fn closest_point_hit(
    m: &Mesh,
    p: P,
    stop: &dyn Fn() -> bool,
) -> Result<MeshClosestHit, String> {
    validate_mesh(m, stop)?;
    if !finite_point(p) {
        return Err("無効な点です。".into());
    }
    let (point, face_index) = closest_index::scan_hit(m, p, stop)?;
    let [a, b, c] = m.triangles[face_index].map(|v| m.vertices[v as usize]);
    let d = sub(p, point);
    Ok(MeshClosestHit {
        point,
        face_index,
        distance: dot(d, d).sqrt(),
        barycentric: triangle_weights(point, a, b, c),
    })
}

/// Convert the selected point to triangle-local coordinates without changing
/// the nearest-point search. Keep poorly conditioned parameters unavailable.
fn triangle_weights(p: P, a: P, b: P, c: P) -> Option<P> {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let n = cross(ab, ac);
    let nn = dot(n, n);
    let v = dot(cross(ap, ac), n) / nn;
    let w = dot(cross(ab, ap), n) / nn;
    let weights = [1. - v - w, v, w];
    weights
        .into_iter()
        .all(|x| (-1e-9..=1. + 1e-9).contains(&x))
        .then_some(weights)
}
fn bounds(m: &Mesh) -> Result<(P, P), String> {
    let mut lo = *m.vertices.first().ok_or("頂点がありません。")?;
    let mut hi = lo;
    for p in &m.vertices {
        for j in 0..3 {
            lo[j] = lo[j].min(p[j]);
            hi[j] = hi[j].max(p[j]);
        }
    }
    Ok((lo, hi))
}
/// Bounds of actual fabrication geometry. The caller has run raw_check,
/// so every index is valid. Orphan vertices remain available for audit/editing.
fn face_bounds(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<(P, P), String> {
    let first = m.triangles.first().ok_or("メッシュに面がありません。")?[0];
    let mut lo = m.vertices[first as usize];
    let mut hi = lo;
    for (i, face) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        for &id in face {
            let p = m.vertices[id as usize];
            for axis in 0..3 {
                lo[axis] = lo[axis].min(p[axis]);
                hi[axis] = hi[axis].max(p[axis]);
            }
        }
    }
    Ok((lo, hi))
}
fn mesh_arg<'a>(a: &[&'a Value]) -> Result<&'a Mesh, String> {
    match shape(a)? {
        Value::Mesh(m) => Ok(m),
        _ => Err("メッシュを接続してください。".into()),
    }
}
/// Node-local grouped outputs, ready for the native multi-port migration.
/// Argument order stays Mesh, Point for existing NODES projects.
pub fn run_closest_outputs(
    a: &[&Value],
    stop: &dyn Fn() -> bool,
) -> Result<MeshClosestHit, String> {
    let m = mesh_arg(a)?;
    let Some(Value::Point(p)) = a.get(1) else {
        return Err("点を接続してください。".into());
    };
    closest_point_hit(m, *p, stop)
}

fn numbers(a: impl IntoIterator<Item = f64>) -> Vec<Value> {
    a.into_iter().map(Value::Number).collect()
}
fn count(n: usize) -> Result<(), String> {
    if n > MAX_ITEMS {
        Err("取り出す要素が8192個を超えます。".into())
    } else {
        Ok(())
    }
}
const M: InputSpec = g("mesh", "メッシュ", DataType::Mesh);
macro_rules! specs{
    ($($kind:ident => ($label:literal,$description:literal,$keywords:literal,$output:ident,[$($input:expr),*]);)+)=>{
        pub fn spec(kind:NodeKind)->&'static NodeSpec{
            match kind{
                $(NodeKind::$kind=>{static S:NodeSpec=NodeSpec{label:$label,category:"立体",
                    description:$description,keywords:$keywords,inputs:&[$($input),*],output:DataType::$output};&S},)+
                _=>unreachable!("mesh node dispatch"),
            }
        }
    }
}
specs! {
    MeshArea => ("メッシュ面積","三角形の表面積の合計。","mesh area 面積",Number,[M]);
    MeshVolume => ("メッシュ符号付き体積","閉じた向きのそろったメッシュの符号付き体積。交差・入れ子は未検査。","mesh signed volume 体積",Number,[M]);
    MeshCenter => ("メッシュ表面重心","面積で重み付けした表面の中心。質量重心ではありません。","mesh surface centroid center 重心",Point,[M]);
    MeshDimensions => ("メッシュ寸法","XYZ方向の外接箱の長さを点の3成分として出力。","mesh dimensions bounds size 寸法",Point,[M]);
    MeshMass => ("材料重量概算","符号付き体積と密度から100%充填相当のgを概算。交差・入れ子・実際のスライスは未検査。座標はmm。","mesh material mass weight density 重量",Number,[M,n("density","密度 g/cm³",1.24,0.01,30.,0.01)]);
    MeshAudit => ("メッシュ診断","境界辺、非多様体辺、面方向不一致、非多様体頂点、同一座標頂点、重複面、退化面、孤立頂点の順に8数値を出力。自己交差は未検査。","mesh topology audit diagnostics nonmanifold 検査",Number,[M]);
    MeshVertices => ("メッシュ頂点","頂点をインデックス順のリストに取り出します（8192点まで）。","mesh vertices deconstruct 頂点",Point,[M]);
    MeshFaces => ("メッシュ面番号","三角形の頂点番号を3個ずつ連続して出力（0始まり、8192数値まで）。","mesh faces indices deconstruct 面",Number,[M]);
    MeshNormals => ("メッシュ面法線","単位面法線をXYZ点として出力（8192面まで）。","mesh face normals 法線",Point,[M]);
    MeshEdges => ("メッシュ辺","インデックスで共有する辺を1本ずつ線分として出力（8192本まで）。","mesh edges topology 辺",Curve,[M]);
    MeshBoundary => ("メッシュ裸辺（Naked Edges）","1面だけが接続する辺を線分として出力。線分の向きは接続面の頂点順に従います。非多様体辺そのものは除外しますが、分岐頂点の裸辺は返します。退化面はエラーです（8192本まで）。","mesh naked edges boundary edges open border 開境界 裸辺",Curve,[M]);
    MeshClosest => ("メッシュ最近点","全三角形を走査し、指定点に最も近い表面上の点を返します。","mesh closest point 最近点",Point,[M,g("point","点",DataType::Point)]);
    MeshFlip => ("メッシュ反転","全三角形の頂点順を反転します。","mesh flip normals 反転",Mesh,[M]);
    MeshWeldExact => ("メッシュ同一点結合","完全に同じXYZの頂点だけを結合。面の崩壊はエラー。Booleanではありません。","mesh weld merge exact vertices 溶接",Mesh,[M]);
    MeshUnweld => ("メッシュ全辺分離","各三角形を独立した頂点に分離します。","mesh unweld split faces 分離",Mesh,[M]);
    MeshUnify => ("メッシュ法線統一","隣接面の向きを一貫させます。内外は自動決定しません。","mesh unify normals 法線統一",Mesh,[M]);
    MeshSmooth => ("メッシュ平滑化","境界を固定したLaplacian平滑化。体積維持・自己交差防止は保証しません。","mesh smooth laplacian 平滑化",Mesh,[M,i("iterations","反復",1.,0.,20.),n("amount","強さ",0.25,0.,1.,0.05)]);
    MeshTolerance => ("公差・収縮補正","軸ごとの倍率（bbox 中心基準）を先に掛け、そのあと全面に mm のオフセットを足します（+で外側）。穴の直径を d 増やすには「穴の直径の補正」に d を入れます（内部では −d/2 のオフセット。外形も同じ量だけ縮みます。穴だけを変える補正は未対応）。角は面の法線を合わせて動かします。実機の収縮量は未検証です。","mesh tolerance shrink compensation scale axis hole offset 公差 収縮 補正 穴 倍率 オフセット",Mesh,[M,n("sx","X 倍率",1.,0.01,100.,0.001),n("sy","Y 倍率",1.,0.01,100.,0.001),n("sz","Z 倍率",1.,0.01,100.,0.001),n("offset","オフセット mm（+外側）",0.,-100.,100.,0.01),n("hole","穴の直径の補正 mm（+で広げる）",0.,-100.,100.,0.01)]);
    MeshSubdivide => ("メッシュ中点細分化","面を4分割し共有辺を保ちます。曲面への平滑化は行いません。","mesh midpoint subdivide 細分化",Mesh,[M,i("levels","段数",1.,0.,5.)]);
    MeshCatmullClark => ("SubD Catmull–Clark近似","三角形制御メッシュから有限回の四角形細分化。境界ルールあり。極限曲面・内部クリースは未実装。","subd catmull clark subdivision 細分化",Mesh,[M,i("levels","段数",1.,0.,5.)]);
    MeshOnBed => ("メッシュ床置き","面から参照される頂点のXY外接箱の中心を原点、最低Zを0に移動。配置同士の衝突は未検査。","mesh bed center placement 造形台",Mesh,[M]);
    MeshDeleteFace => ("メッシュ面削除","0始まりの面番号を1枚削除します。穴が開く可能性があります。","mesh delete face cull 面削除",Mesh,[M,i("index","面番号",0.,0.,499999.)]);
    MeshSelfContact => ("メッシュ自己接触候補","共有頂点のない面同士の接触ペア数。近似判定。隣接面の重なりは未検査。上限超過はエラー。","mesh self intersection contact 自己交差",Number,[M]);
    MeshThicknessSample => ("肉厚サンプル推定","面中心から内向き法線に沿った出口距離の最小サンプル値と実サンプル数。真の最小肉厚ではありません。","mesh thickness thin wall sample 肉厚",Number,[M,i("samples","サンプル数",64.,1.,512.)]);
    MeshMinThickness => ("最小肉厚の色分け検査","各三角形について、重心と辺の中点から内側へ最短で壁に届く距離を測り、最小肉厚より薄い面を分類します。出力は面の順に 0=十分・1=薄い・2=判定不能の数値。閉じて向きのそろったメッシュが必要。サンプル点による近似で、真の最小肉厚の厳密値ではありません。上限 100,000 面。","mesh minimum thickness wall thin color 最小肉厚 薄い 色分け 肉厚",Number,[M,n("min","最小肉厚 mm",0.8,0.01,100.,0.01)]);
    MeshBedFit => ("ベッド収まり確認","面から参照される頂点の外接箱の大きさ（いまの向きのまま）を機種のベッドと比べ、[はみ出し X, Y, Z (mm。収まる軸は 0), 収まるなら 1・収まらないなら 0] を出力。機種 0=Bambu A1 mini（角）1=同（中心）2=FlashForge Creator 5 3=粘土 4=Marlin 汎用。機種名のある設定はメーカー公表の造形寸法です。Marlin 汎用の寸法は例です。ベッドの XYZ を 0 より大きくすると機種の値の代わりに使います。","mesh bed fit build volume overflow print ベッド はみ出し 範囲 収まり 印刷",Number,[M,i("preset","機種（0〜4）",0.,0.,4.),n("bed_x","ベッドX（0=機種の値）",0.,0.,1000.,1.),n("bed_y","ベッドY（0=機種の値）",0.,0.,1000.,1.),n("bed_z","ベッド高さ（0=機種の値）",0.,0.,1000.,1.)]);
    MeshCompact => ("未使用頂点削除","面が参照しない頂点を削除して面番号を更新します。","mesh compact cull unused vertices 整理",Mesh,[M]);
    MeshNonManifold => ("メッシュ非多様体辺","3枚以上の面が共有する辺を線分で出力（8192本まで）。","mesh non manifold edges 非多様体 辺",Curve,[M]);
    MeshContactPairs => ("メッシュ間接触ペア","2メッシュの接触三角形ペア数。点・辺・共面接触を含む近似診断。包含判定やBooleanではありません。","mesh contacts intersection triangle pairs 接触 交差",Number,[M,g("other","比較メッシュ",DataType::Mesh)]);
    MeshExactContactPairs => ("厳密メッシュ接触ペア","入力の浮動小数点座標について認証符号で接触ペア数を求めます。近接と接触を区別し、共面・点・辺を含みます。包含・交線・Booleanは未対応。計算上限でエラー。","mesh exact triangle contact intersection certified 厳密 接触 交差",Number,[M,g("other","比較メッシュ",DataType::Mesh)]);
    MeshSplitPlane => ("メッシュ平面切断","横断平面で分割。蓋は閉メッシュの単一輪郭のみ。平面上の頂点・公差内・穴付きの蓋はエラー。出力は非空の正側・負側の順。側0=両側、1=正、2=負。","mesh split plane clip cut cap 平面 切断 分割",Mesh,[M,g("origin","平面上の点",DataType::Point),g("normal","法線XYZ",DataType::Point),i("cap","蓋（0/1）",1.,0.,1.),i("side","側（0/1/2）",0.,0.,2.)]);
    MeshOrthogonalUnion => ("直交メッシュ和（Boolean）","2つの閉じた軸平行メッシュの和。非多様体・斜面・公差内の座標平面・計算上限はエラー。空の結果は空リスト。","mesh orthogonal boolean union 直交 和 ブーリアン",Mesh,[M,g("other","比較メッシュ B",DataType::Mesh)]);
    MeshOrthogonalDifference => ("直交メッシュ差（Boolean）","AからBの内部を取り除きます。軸平行の閉メッシュ限定。非多様体・斜面・公差内の座標平面・計算上限はエラー。空の結果は空リスト。","mesh orthogonal boolean difference 直交 差 ブーリアン",Mesh,[M,g("other","比較メッシュ B",DataType::Mesh)]);
    MeshOrthogonalIntersection => ("直交メッシュ積（Boolean）","2つの閉じた軸平行メッシュの重複体積。非多様体・斜面・公差内の座標平面・計算上限はエラー。空の結果は空リスト。","mesh orthogonal boolean intersection 直交 積 ブーリアン",Mesh,[M,g("other","比較メッシュ B",DataType::Mesh)]);
    MeshBoundaryLoops => ("メッシュ境界ループ・穴の輪郭","向きのそろった多様体メッシュの全境界を、面の向きに沿った閉じたポリラインとして出力。外周と複数の穴の輪郭を含みます。穴埋めや外周/穴の分類は行いません。分岐、非多様体、面方向不一致、退化・重複面はエラー。","mesh boundary loops hole outlines naked edge ring outer perimeter holes 境界 輪郭 穴",Curve,[M]);
    MeshIslands => ("メッシュ島分離","共有辺でつながる面を独立したメッシュに分けます。頂点だけの接触は別の島。未使用頂点を除き、Booleanや修復は行いません。","mesh islands connected components shells 分離 連結成分",Mesh,[M]);
    MeshTopologyStats => ("メッシュ位相統計","頂点数、辺数、面数、孤立頂点数、辺連結の面成分数、境界辺数、全頂点を含むEuler標数、面だけのEuler標数の順に8数値。自己交差や内外は未検査。","mesh topology Euler characteristic components 位相 統計",Number,[M]);
    MeshConstruct => ("メッシュ構築","各枝の点リストと0始まりの三角形番号列（3個ずつ）を使用。","construct mesh from points indices 構築",Mesh,[g("vertices","頂点リスト",DataType::Point),g("faces","面番号リスト",DataType::Number)]);
}
pub fn run_list(lists: &[&[Value]], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let pts = lists.first().ok_or("頂点リストがありません。")?;
    let ids = lists.get(1).ok_or("面番号リストがありません。")?;
    if pts.is_empty() || ids.is_empty() || ids.len() % 3 != 0 {
        return Err("頂点と3個単位の面番号が必要です。".into());
    }
    limits(pts.len(), ids.len() / 3)?;
    let mut vertices = Vec::with_capacity(pts.len());
    for (k, v) in pts.iter().enumerate() {
        tick(k, stop)?;
        let Value::Point(p) = v else {
            return Err(format!("頂点 {k} は点である必要があります。"));
        };
        if !finite_point(*p) {
            return Err(format!("頂点 {k} の座標が無効です。"));
        }
        vertices.push(*p);
    }
    let mut triangles = Vec::with_capacity(ids.len() / 3);
    for (k, vs) in ids.as_chunks::<3>().0.iter().enumerate() {
        tick(k, stop)?;
        let mut t = [0; 3];
        for j in 0..3 {
            let x = vs[j]
                .number()
                .map_err(|_| format!("面 {k} の頂点番号 {j} は有限の数値が必要です。"))?;
            if x < 0. || x.fract() != 0. || x >= vertices.len() as f64 {
                return Err(format!("面 {k} の頂点番号 {j} ({x}) が無効です。"));
            }
            t[j] = x as u32;
        }
        if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
            return Err(format!("面 {k} に同じ頂点番号が複数あります。"));
        }
        triangles.push(t);
    }
    as_mesh(
        Mesh {
            vertices,
            triangles,
        },
        stop,
    )
}
pub fn run_item(
    kind: NodeKind,
    a: &[&Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    if kind == MeshClosest {
        // Repeated queries of one mesh skip the per-call mesh checks.
        return closest_index::run(a, stop);
    }
    let m = mesh_arg(a)?;
    raw_check(m, stop)?;
    match kind {
        MeshArea => Ok(numbers([area_center(m, stop)?.0])),
        MeshVolume => Ok(numbers([signed_volume(m, stop)?])),
        MeshCenter => {
            let (area, p) = area_center(m, stop)?;
            if area == 0. {
                return Err("面積がありません。".into());
            }
            Ok(vec![Value::Point(p)])
        }
        MeshDimensions => {
            let (lo, hi) = bounds(m)?;
            Ok(vec![Value::Point(sub(hi, lo))])
        }
        MeshMass => {
            let v = signed_volume(m, stop)?;
            if v <= 0. {
                return Err("正の体積が必要です。面方向を確認してください。".into());
            }
            Ok(numbers([v * num(a, 1)? / 1000.]))
        }
        MeshAudit => {
            let r = audit(m, stop)?;
            Ok(numbers(
                [
                    r.boundary_edges,
                    r.non_manifold_edges,
                    r.orientation_conflicts,
                    r.non_manifold_vertices,
                    r.duplicate_vertices,
                    r.duplicate_faces,
                    r.degenerate_faces,
                    r.isolated_vertices,
                ]
                .map(|x| x as f64),
            ))
        }
        MeshVertices => {
            count(m.vertices.len())?;
            Ok(m.vertices.iter().copied().map(Value::Point).collect())
        }
        MeshFaces => {
            count(3 * m.triangles.len())?;
            Ok(numbers(m.triangles.iter().flatten().map(|&x| x as f64)))
        }
        MeshNormals => {
            count(m.triangles.len())?;
            let mut values = Vec::new();
            for (i, t) in m.triangles.iter().enumerate() {
                tick(i, stop)?;
                let [a, b, c] = t.map(|v| m.vertices[v as usize]);
                let n = cross(sub(b, a), sub(c, a));
                let l = length(n);
                if l < 1e-12 {
                    return Err("退化面の法線は未定義です。".into());
                }
                values.push(Value::Point(mul(n, 1. / l)));
            }
            Ok(values)
        }
        MeshBoundaryLoops => {
            let rings = boundary_loops(m, stop)?;
            count(rings.len())?;
            let mut values = Vec::with_capacity(rings.len());
            for (i, ring) in rings.into_iter().enumerate() {
                tick(i, stop)?;
                let mut points = Vec::with_capacity(ring.len());
                for (j, v) in ring.into_iter().enumerate() {
                    tick(j, stop)?;
                    points.push(m.vertices[v as usize]);
                }
                values.push(Value::Curve(Arc::new(Curve {
                    points,
                    closed: true,
                    geometry: None,
                })));
            }
            Ok(values)
        }
        MeshIslands => {
            let islands = split_islands(m, stop)?;
            let mut values = Vec::with_capacity(islands.len());
            for island in islands {
                values.extend(as_mesh(island, stop)?);
            }
            Ok(values)
        }
        MeshTopologyStats => {
            let s = topology_summary(m, stop)?;
            Ok(numbers([
                s.vertices as f64,
                s.edges as f64,
                s.faces as f64,
                s.isolated_vertices as f64,
                s.edge_components as f64,
                s.boundary_edges as f64,
                s.euler_all as f64,
                s.euler_surface as f64,
            ]))
        }
        MeshEdges | MeshBoundary | MeshNonManifold => {
            // A naked edge is a valid, non-degenerate face half-edge used once.
            // Keep this local to extraction; other topology consumers retain their
            // existing raw-index contract and non-manifold edges remain reportable.
            if kind == MeshBoundary {
                validate_mesh(m, stop)?;
            }
            let es = topology(m, stop)?;
            let select = |uses: &Vec<(usize, bool)>| {
                kind == MeshEdges
                    || (kind == MeshBoundary && uses.len() == 1)
                    || (kind == MeshNonManifold && uses.len() > 2)
            };
            let total = es.values().filter(|us| select(us)).count();
            count(total)?;
            let mut values = Vec::new();
            for (i, (&(a, b), us)) in es.iter().enumerate() {
                tick(i, stop)?;
                if select(us) {
                    // The stored flag records whether the face traverses the
                    // sorted edge from low to high. Preserve that winding for
                    // naked edges instead of emitting every segment low-to-high.
                    let (from, to) = if kind == MeshBoundary
                        && us.first().is_some_and(|(_, forward)| *forward)
                    {
                        (a, b)
                    } else if kind == MeshBoundary {
                        (b, a)
                    } else {
                        (a, b)
                    };
                    values.push(Value::Curve(Arc::new(Curve {
                        points: vec![m.vertices[from as usize], m.vertices[to as usize]],
                        closed: false,
                        geometry: None,
                    })));
                }
            }
            Ok(values)
        }
        MeshSelfContact => Ok(numbers([
            crate::mesh_geometry_checks::nonadjacent_contacts(m, stop)? as f64,
        ])),
        MeshContactPairs | MeshExactContactPairs => {
            let Some(Value::Mesh(other)) = a.get(1) else {
                return Err("比較メッシュを接続してください。".into());
            };
            let count = if kind == MeshExactContactPairs {
                crate::mesh_geometry_checks::mesh_exact_contacts(m, other, stop)?
            } else {
                crate::mesh_geometry_checks::mesh_contacts(m, other, stop)?
            };
            Ok(numbers([count as f64]))
        }
        MeshOrthogonalUnion | MeshOrthogonalDifference | MeshOrthogonalIntersection => {
            use crate::mesh_geometry_checks::{OrthogonalOp, orthogonal_boolean};
            let Some(Value::Mesh(other)) = a.get(1) else {
                return Err("比較メッシュを接続してください。".into());
            };
            let op = match kind {
                MeshOrthogonalUnion => OrthogonalOp::Union,
                MeshOrthogonalDifference => OrthogonalOp::Difference,
                MeshOrthogonalIntersection => OrthogonalOp::Intersection,
                _ => return Err("直交Boolean: 不明な演算です。".into()),
            };
            let mesh = orthogonal_boolean(m, other, op, stop)?;
            if mesh.triangles.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![Value::Mesh(Arc::new(mesh))])
            }
        }
        MeshSplitPlane => {
            let (Some(Value::Point(origin)), Some(Value::Point(normal))) = (a.get(1), a.get(2))
            else {
                return Err("平面上の点と法線XYZを接続してください。".into());
            };
            let cap = match num(a, 3)? {
                0. => false,
                1. => true,
                _ => return Err("蓋は0または1です。".into()),
            };
            let side = num(a, 4)?;
            if !matches!(side, 0. | 1. | 2.) {
                return Err("側は0、1、2のいずれかです。".into());
            }
            let (positive, negative) =
                crate::mesh_geometry_checks::split_by_plane(m, *origin, *normal, cap, stop)?;
            let meshes = match side {
                1. => vec![positive],
                2. => vec![negative],
                _ => vec![positive, negative],
            };
            Ok(meshes
                .into_iter()
                .filter(|mesh| !mesh.triangles.is_empty())
                .map(|mesh| Value::Mesh(Arc::new(mesh)))
                .collect())
        }
        MeshThicknessSample => {
            let (w, n) =
                crate::mesh_geometry_checks::sampled_thickness(m, num(a, 1)? as usize, stop)?;
            Ok(numbers([w, n as f64]))
        }
        MeshMinThickness => {
            let limit = num(a, 1)?;
            if !(limit.is_finite() && limit > 0.) {
                return Err("最小肉厚は 0 より大きい値にしてください。".into());
            }
            if !audit(m, stop)?.closed_oriented() {
                return Err(
                    "閉じて向きのそろったメッシュだけ検査できます。境界や面の向きを確認してください。"
                        .into(),
                );
            }
            if signed_volume(m, stop)? <= 0. {
                return Err("正の向き付き体積が必要です。面方向を確認してください。".into());
            }
            let walls = crate::mesh_geometry_checks::wall_distances(m, stop)?;
            Ok(numbers(walls.into_iter().map(|w| match w {
                Some(d) if d >= limit => 0.,
                Some(_) => 1.,
                None => 2.,
            })))
        }
        MeshBedFit => {
            let spec = crate::printer_presets::by_index(num(a, 1)? as i64)
                .ok_or("機種の番号が表にありません。")?;
            let mut bed = spec.bed_mm;
            for (axis, slot) in bed.iter_mut().enumerate() {
                let v = num(a, 2 + axis)?;
                if v > 0. {
                    *slot = v;
                }
            }
            let (lo, hi) = face_bounds(m, stop)?;
            let size = sub(hi, lo);
            let over: Vec<f64> = (0..3).map(|k| (size[k] - bed[k]).max(0.)).collect();
            let fits = if over.iter().all(|v| *v <= 1e-9) {
                1.
            } else {
                0.
            };
            Ok(numbers([over[0], over[1], over[2], fits]))
        }
        MeshCompact => {
            let mut used = vec![false; m.vertices.len()];
            for (i, t) in m.triangles.iter().enumerate() {
                tick(i, stop)?;
                for &v in t {
                    used[v as usize] = true;
                }
            }
            let mut out = Mesh::default();
            let mut map = vec![0u32; m.vertices.len()];
            for (i, &p) in m.vertices.iter().enumerate() {
                tick(i, stop)?;
                if used[i] {
                    map[i] = out.vertices.len() as u32;
                    out.vertices.push(p);
                }
            }
            for (i, t) in m.triangles.iter().enumerate() {
                tick(i, stop)?;
                out.triangles.push(t.map(|v| map[v as usize]));
            }
            as_mesh(out, stop)
        }
        MeshClosest => closest_index::run(a, stop),
        MeshFlip => {
            let mut out = m.clone();
            for (i, t) in out.triangles.iter_mut().enumerate() {
                tick(i, stop)?;
                t.swap(1, 2);
            }
            as_mesh(out, stop)
        }
        MeshTolerance => {
            let scaled = scale_about_centre(m, [num(a, 1)?, num(a, 2)?, num(a, 3)?], stop)?;
            // A hole grows by its diameter change, so its wall moves by half of it.
            let distance = num(a, 4)? - num(a, 5)? / 2.;
            as_mesh(offset_mitred(&scaled, distance, stop)?, stop)
        }
        MeshWeldExact => as_mesh(weld_exact(m, stop)?, stop),
        MeshUnweld => {
            let n = 3 * m.triangles.len();
            limits(n, m.triangles.len())?;
            let mut out = Mesh::default();
            for (i, t) in m.triangles.iter().enumerate() {
                tick(i, stop)?;
                let start = out.vertices.len() as u32;
                out.vertices.extend(t.map(|v| m.vertices[v as usize]));
                out.triangles.push([start, start + 1, start + 2]);
            }
            as_mesh(out, stop)
        }
        MeshUnify => as_mesh(unify(m, stop)?, stop),
        MeshSmooth => {
            let iterations = num(a, 1)?;
            if !(0.0..=20.0).contains(&iterations) || iterations.fract() != 0. {
                return Err("平滑化の反復回数は0〜20の整数です。".into());
            }
            as_mesh(smooth(m, iterations as usize, num(a, 2)?, stop)?, stop)
        }
        MeshSubdivide => as_mesh(subdivide(m, num(a, 1)? as usize, stop)?, stop),
        MeshCatmullClark => as_mesh(catmull_clark(m, num(a, 1)? as usize, stop)?, stop),
        MeshOnBed => {
            let (lo, hi) = face_bounds(m, stop)?;
            let origin = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, lo[2]];
            let mut out = m.clone();
            for (i, p) in out.vertices.iter_mut().enumerate() {
                tick(i, stop)?;
                *p = sub(*p, origin);
            }
            as_mesh(out, stop)
        }
        MeshDeleteFace => {
            let k = num(a, 1)? as usize;
            if k >= m.triangles.len() {
                return Err("面番号が範囲外です。".into());
            }
            let mut out = m.clone();
            out.triangles.remove(k);
            as_mesh(out, stop)
        }
        _ => Err("メッシュノードの評価方式が不正です。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_capacity_estimates_stay_exact_for_stock_and_cap_large_inputs() {
        assert_eq!(audit_capacity_estimates(96), (96, 144));
        assert_eq!(audit_capacity_estimates(11_808), (11_808, 17_712));
        assert_eq!(audit_capacity_estimates(12_160), (12_160, 18_240));
        assert_eq!(audit_capacity_estimates(16_384), (16_384, 24_576));
        assert_eq!(audit_capacity_estimates(2_000_000), (16_384, 24_576));
    }

    #[test]
    fn csr_audit_counts_hand_checked_topologies() {
        let tetra = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        assert_eq!(audit_topology(4, &tetra, &no).unwrap(), Audit::default());
        // One face reversed: each of its three edges is traversed twice the same way.
        let flipped = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 3, 0]];
        let r = audit_topology(4, &flipped, &no).unwrap();
        assert_eq!((r.orientation_conflicts, r.boundary_edges), (3, 0));
        // Two triangles touching at vertex 2 only: a bow-tie.
        let bowtie = [[0, 1, 2], [2, 3, 4]];
        let r = audit_topology(5, &bowtie, &no).unwrap();
        assert_eq!((r.boundary_edges, r.non_manifold_vertices), (6, 1));
        // Three faces on one edge, a repeated face in either winding, an
        // unused vertex and a face that repeats a vertex.
        let messy = [[0, 1, 2], [1, 0, 3], [0, 1, 4], [2, 1, 0], [5, 5, 6]];
        let r = audit_topology(8, &messy, &no).unwrap();
        assert_eq!(r.non_manifold_edges, 1);
        assert_eq!(r.duplicate_faces, 1);
        assert_eq!(r.isolated_vertices, 1);
        assert_eq!(
            audit_topology(2, &[[0, 1, 2]], &no),
            Err("面の頂点番号が範囲外です。".into())
        );
    }

    #[test]
    fn csr_audit_matches_the_hash_map_reference_on_random_meshes() {
        use std::collections::hash_map::RandomState;
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % u64::from(n)) as u32
        };
        for case in 0..400 {
            // Few vertices force shared, repeated, reversed and degenerate faces.
            let vertices = 1 + next(if case % 2 == 0 { 8 } else { 40 });
            let faces = next(60) as usize;
            let triangles: Vec<[u32; 3]> = (0..faces)
                .map(|_| [next(vertices), next(vertices), next(vertices)])
                .collect();
            let extra = next(3) as usize;
            assert_eq!(
                audit_topology(vertices as usize + extra, &triangles, &no),
                audit_topology_hashed::<RandomState>(vertices as usize + extra, &triangles, &no),
                "case {case}: {triangles:?}"
            );
            if let Some(cut) = (vertices as usize).checked_sub(1)
                && !triangles.is_empty()
            {
                assert_eq!(
                    audit_topology(cut, &triangles, &no),
                    audit_topology_hashed::<RandomState>(cut, &triangles, &no)
                );
            }
        }
        for side in [2_u32, 7, 40] {
            let mut grid = Vec::new();
            for y in 0..side - 1 {
                for x in 0..side - 1 {
                    let a = y * side + x;
                    grid.extend([[a, a + 1, a + side + 1], [a, a + side + 1, a + side]]);
                }
            }
            let n = (side * side) as usize;
            assert_eq!(
                audit_topology(n, &grid, &no),
                audit_topology_hashed::<RandomState>(n, &grid, &no)
            );
        }
    }

    #[test]
    fn csr_audit_checks_cancellation_in_every_pass() {
        use std::cell::Cell;
        // 2,000 copies of one face (both windings) over three vertices. The
        // five passes tick every 512 faces or groups: index scan 4, CSR fill
        // 4, duplicate count 1 (3 vertices), edge groups 1 (3 edges), corner
        // roots 4, plus the initial check.
        let triangles: Vec<[u32; 3]> = (0..2_000)
            .map(|f| if f % 2 == 0 { [0, 1, 2] } else { [2, 1, 0] })
            .collect();
        let calls = Cell::new(0);
        let counting = || {
            calls.set(calls.get() + 1);
            false
        };
        audit_topology(3, &triangles, &counting).unwrap();
        assert_eq!(calls.get(), 15);
        let stopped = cancelled(&|| true).unwrap_err();
        // Stopping at any one check, including those inside the CSR fill
        // (checks 6 to 9), returns the stop error and no partial audit.
        for stop_at in 1..=15 {
            let calls = Cell::new(0);
            let stop = || {
                calls.set(calls.get() + 1);
                calls.get() == stop_at
            };
            assert_eq!(
                audit_topology(3, &triangles, &stop),
                Err(stopped.clone()),
                "stop at check {stop_at}"
            );
            assert_eq!(calls.get(), stop_at);
        }
    }

    #[test]
    fn duplicate_heavy_audit_matches_the_reference_within_its_memory_bound() {
        use std::collections::hash_map::RandomState;
        // 12 bytes per face corner: the documented transient bound.
        assert_eq!(std::mem::size_of::<EdgeUse>(), 12);
        let triangles: Vec<[u32; 3]> = (0..60_000)
            .map(|f| match f % 3 {
                0 => [0, 1, 2],
                1 => [2, 1, 0],
                _ => [1, 2, 0],
            })
            .collect();
        let r = audit_topology(3, &triangles, &no).unwrap();
        assert_eq!(r.duplicate_faces, 59_999);
        assert_eq!(r.non_manifold_edges, 3);
        assert_eq!(r.non_manifold_vertices, 3);
        assert_eq!(
            Ok(r),
            audit_topology_hashed::<RandomState>(3, &triangles, &no)
        );
    }

    #[test]
    fn audit_topology_handles_duplicate_faces_past_the_eager_cap() {
        let triangles = vec![[0_u32, 1, 2]; 20_000];
        let r = audit_topology(3, &triangles, &no).unwrap();
        assert_eq!(r.duplicate_faces, 19_999);
        assert_eq!(r.non_manifold_edges, 3);
    }

    #[test]
    fn area_and_center_ignore_an_unreferenced_vertex() {
        let h = 2_f64.powi(-11) + 2_f64.powi(-25);
        let a = [0., 0., 0.];
        let b = [25., 0., 0.];
        let c = [0., h, 0.];
        let near = Mesh {
            vertices: vec![a, b, c],
            triangles: vec![[0, 1, 2]],
        };
        let with_stray = Mesh {
            vertices: vec![[1e9, 1e9, 1e9], a, b, c],
            triangles: vec![[1, 2, 3]],
        };
        let (area, center) = area_center(&near, &no).unwrap();
        assert_eq!(area, 25. * h / 2.);
        assert!((center[0] - 25. / 3.).abs() < 1e-14);
        assert!((center[1] - h / 3.).abs() < 1e-18);
        assert_eq!(center[2], 0.);
        assert_eq!(area_center(&with_stray, &no).unwrap(), (area, center));
    }

    #[test]
    fn a_distant_measured_face_does_not_round_a_short_local_edge() {
        let h = 2_f64.powi(-11) + 2_f64.powi(-25);
        let far = 1e9;
        let mut mesh = Mesh {
            vertices: vec![
                [far, far, 0.],
                [far - 1., far, 0.],
                [far, far - 1., 0.],
                [0., 0., 0.],
                [25., 0., 0.],
                [0., h, 0.],
            ],
            triangles: vec![[0, 1, 2], [3, 4, 5]],
        };
        let w = 25. * h / 2.;
        let (area, center) = area_center(&mesh, &no).unwrap();
        assert_eq!(area, 0.5 + w);
        let far_center = far - 1. / 3.;
        let expected = [
            (far_center * 0.5 + (25. / 3.) * w) / area,
            (far_center * 0.5 + (h / 3.) * w) / area,
            0.,
        ];
        mesh.triangles.reverse();
        let (reversed_area, reversed_center) = area_center(&mesh, &no).unwrap();
        assert_eq!(reversed_area, area);
        for ([a, b], want) in center
            .into_iter()
            .zip(reversed_center)
            .map(|(a, b)| [a, b])
            .zip(expected)
        {
            assert!((a - want).abs() < 1e-6 && (b - want).abs() < 1e-6);
        }
    }

    #[test]
    fn area_keeps_empty_degenerate_and_validation_controls() {
        let p = [5., 7., 9.];
        let m = Mesh {
            vertices: vec![p, [3., 0., 0.], [2., 0., 0.], [1., 0., 0.]],
            triangles: vec![[1, 3, 2]],
        };
        assert_eq!(area_center(&m, &no).unwrap(), (0., p));
        assert_eq!(area_center(&Mesh::default(), &no).unwrap(), (0., [0.; 3]));
        assert!(area_center(&m, &|| true).is_err());

        let broken = Mesh {
            triangles: vec![[1, 3, 4]],
            ..m
        };
        assert!(area_center(&broken, &no).is_err());
        let invalid = Mesh {
            vertices: vec![[f64::NAN, 0., 0.]],
            triangles: vec![],
        };
        assert!(area_center(&invalid, &no).is_err());
    }

    fn tetra() -> Mesh {
        Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        }
    }
    fn no() -> bool {
        false
    }
    #[test]
    fn legacy_mesh_generation_construct_preserves_indices_and_winding() {
        let points = [
            [1., 2., 0.],
            [4., 2., 0.],
            [4., 5., 0.],
            [1., 5., 0.],
            [9., 9., 9.], // Keep the unused vertex; construction must not weld or compact.
        ];
        let vertices = points.map(Value::Point);
        let indices = [2., 0., 1., 3., 0., 2.].map(Value::Number);
        let out = run_list(&[&vertices, &indices], &no).unwrap();
        let Value::Mesh(mesh) = &out[0] else {
            panic!("expected constructed mesh");
        };
        assert_eq!(mesh.vertices.as_slice(), &points);
        assert_eq!(mesh.triangles.as_slice(), &[[2, 0, 1], [3, 0, 2]]);
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
            assert!(cross(sub(b, a), sub(c, a))[2] > 0.);
        }

        let reverse = [1., 0., 2.].map(Value::Number);
        let out = run_list(&[&vertices, &reverse], &no).unwrap();
        let Value::Mesh(mesh) = &out[0] else {
            panic!("expected constructed mesh");
        };
        assert_eq!(mesh.triangles.as_slice(), &[[1, 0, 2]]);
        let [a, b, c] = mesh.triangles[0].map(|i| mesh.vertices[i as usize]);
        assert!(cross(sub(b, a), sub(c, a))[2] < 0.);
    }

    #[test]
    fn legacy_mesh_generation_construct_invalid_inputs_are_rejected() {
        let vertices = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]].map(Value::Point);
        let valid = [0., 1., 2.].map(Value::Number);
        assert!(run_list(&[&vertices, &[]], &no).is_err());
        assert!(run_list(&[&vertices, &valid[..2]], &no).is_err());
        assert!(run_list(&[&[], &valid], &no).is_err());
        for bad in [-1., 0.5, 3., f64::NAN, f64::INFINITY] {
            let indices = [0., 1., bad].map(Value::Number);
            assert!(run_list(&[&vertices, &indices], &no).is_err());
        }
        let repeated = [0., 1., 1.].map(Value::Number);
        assert!(
            run_list(&[&vertices, &repeated], &no)
                .unwrap_err()
                .contains("面 0")
        );
        let mut invalid = vertices.clone();
        invalid[1] = Value::Point([f64::NAN, 0., 0.]);
        assert!(
            run_list(&[&invalid, &valid], &no)
                .unwrap_err()
                .contains("頂点 1")
        );
        invalid[1] = Value::Number(5.);
        assert!(run_list(&[&invalid, &valid], &no).is_err());
        invalid[1] = Value::Point([0., 1., 0.]);
        assert!(run_list(&[&invalid, &valid], &no).is_err());
        assert!(run_list(&[&vertices, &valid], &|| true).is_err());
    }

    #[test]
    fn closed_and_open() {
        let mut m = tetra();
        assert!(audit(&m, &no).unwrap().closed_oriented());
        assert!((signed_volume(&m, &no).unwrap() - 1. / 6.).abs() < 1e-12);
        assert!((area_center(&m, &no).unwrap().0 - (1.5 + 3f64.sqrt() / 2.)).abs() < 1e-12);
        m.triangles.pop();
        assert_eq!(audit(&m, &no).unwrap().boundary_edges, 3);
        assert!(signed_volume(&m, &no).is_err());
    }
    #[test]
    fn reversed_and_unified() {
        let mut m = tetra();
        m.triangles[1].swap(1, 2);
        assert_eq!(audit(&m, &no).unwrap().orientation_conflicts, 3);
        let fixed = unify(&m, &no).unwrap();
        assert!(audit(&fixed, &no).unwrap().closed_oriented());
        assert!((signed_volume(&fixed, &no).unwrap() - 1. / 6.).abs() < 1e-12);
    }
    #[test]
    fn vertex_bowtie() {
        let mut m = tetra();
        m.vertices
            .extend([[0., 0., -1.], [-1., 0., 0.], [0., -1., 0.]]);
        m.triangles
            .extend([[0, 4, 5], [0, 6, 4], [4, 6, 5], [5, 6, 0]]);
        assert_eq!(audit(&m, &no).unwrap().non_manifold_vertices, 1);
        assert!(signed_volume(&m, &no).is_err());
    }
    #[test]
    fn midpoint_and_subd() {
        let m = tetra();
        let s = subdivide(&m, 2, &no).unwrap();
        assert_eq!(s.triangles.len(), 64);
        assert!(audit(&s, &no).unwrap().closed_oriented());
        assert!((signed_volume(&s, &no).unwrap() - 1. / 6.).abs() < 1e-12);
        let c = catmull_clark(&m, 2, &no).unwrap();
        assert_eq!(c.triangles.len(), 96);
        assert!(audit(&c, &no).unwrap().closed_oriented());
    }
    #[test]
    fn subd_boundary() {
        let m = Mesh {
            vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let s = catmull_clark(&m, 1, &no).unwrap();
        assert_eq!(s.vertices[0], [0.25, 0.25, 0.]);
        assert_eq!(s.triangles.len(), 6);
        assert_eq!(audit(&s, &no).unwrap().boundary_edges, 6);
    }
    #[test]
    fn weld_and_nearest() {
        let mut m = tetra();
        m.vertices.push([-0., 0., 0.]);
        m.triangles[0][0] = 4;
        assert_eq!(audit(&m, &no).unwrap().duplicate_vertices, 1);
        assert_eq!(weld_exact(&m, &no).unwrap(), tetra());
        assert_eq!(
            closest_point(&tetra(), [0.25, 0.25, -1.], &no).unwrap(),
            [0.25, 0.25, 0.]
        );
    }
    #[test]
    fn malformed_and_cancelled() {
        let mut m = tetra();
        m.triangles[0][0] = 100;
        assert!(audit(&m, &no).is_err());
        assert!(subdivide(&tetra(), 1, &|| true).is_err());
        assert!(catmull_clark(&tetra(), 6, &no).is_err());
    }
    #[test]
    fn smooth_boundary_fixed() {
        let m = Mesh {
            vertices: vec![[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        assert_eq!(smooth(&m, 5, 0.5, &no).unwrap(), m);
    }

    /// Closed ring-shaped solid: outer radius `ro`, hole radius `ri`, height `h`, `n` sides.
    fn washer(n: usize, ro: f64, ri: f64, h: f64) -> Mesh {
        let ring = |r: f64, z: f64| {
            (0..n).map(move |j| {
                let a = std::f64::consts::TAU * j as f64 / n as f64;
                [r * a.cos(), r * a.sin(), z]
            })
        };
        let mut vertices: Vec<P> = Vec::new();
        vertices.extend(ring(ro, 0.));
        vertices.extend(ring(ro, h));
        vertices.extend(ring(ri, 0.));
        vertices.extend(ring(ri, h));
        let (ob, ot, ib, it) = (0, n as u32, 2 * n as u32, 3 * n as u32);
        let mut triangles = Vec::new();
        for j in 0..n as u32 {
            let k = (j + 1) % n as u32;
            triangles.extend([
                [ob + j, ob + k, ot + k],
                [ob + j, ot + k, ot + j],
                [ib + j, it + k, ib + k],
                [ib + j, it + j, it + k],
                [ot + j, ot + k, it + k],
                [ot + j, it + k, it + j],
                [ob + j, ib + k, ob + k],
                [ob + j, ib + j, ib + k],
            ]);
        }
        Mesh {
            vertices,
            triangles,
        }
    }

    /// Unit cube with the outward triangles used by the tests.
    fn unit_cube() -> Mesh {
        Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [1., 0., 1.],
                [1., 1., 1.],
                [0., 1., 1.],
            ],
            triangles: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        }
    }

    fn tolerance(m: &Mesh, settings: [f64; 5]) -> Result<Mesh, String> {
        let value = Value::Mesh(std::sync::Arc::new(m.clone()));
        let numbers: Vec<Value> = settings.iter().map(|v| Value::Number(*v)).collect();
        let mut args: Vec<&Value> = vec![&value];
        args.extend(numbers.iter());
        match run_item(NodeKind::MeshTolerance, &args, &|| false)?.as_slice() {
            [Value::Mesh(out)] => Ok((**out).clone()),
            _ => Err("no mesh".into()),
        }
    }

    #[test]
    fn tolerance_grows_a_hole_by_its_diameter_change_and_keeps_it_closed() {
        let m = washer(64, 20., 5., 2.);
        // A diameter change of +0.2 mm moves the hole wall by 0.1 mm, so the offset is -0.1.
        let out = offset_mitred(&m, -0.1, &|| false).unwrap();
        let hole_radii: Vec<f64> = out.vertices[128..192]
            .iter()
            .map(|p| p[0].hypot(p[1]))
            .collect();
        let (lo, hi) = (
            hole_radii.iter().copied().fold(f64::INFINITY, f64::min),
            hole_radii.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        assert!((hi - lo).abs() < 1e-9, "the hole stays round");
        assert!((2. * hi - 10.2).abs() < 0.01, "diameter {}", 2. * hi);
        assert!(
            out.vertices[64..128]
                .iter()
                .all(|p| (p[2] - 1.9).abs() < 1e-9)
        );
        assert_eq!(out.triangles, m.triangles, "topology is unchanged");
        assert!(audit(&out, &|| false).unwrap().closed_oriented());
    }

    #[test]
    fn tolerance_keeps_corner_angles_and_zero_leaves_vertices_alone() {
        let cube = unit_cube();
        let grown = offset_mitred(&cube, 0.5, &|| false).unwrap();
        assert!(
            near(grown.vertices[0], [-0.5, -0.5, -0.5]),
            "{:?}",
            grown.vertices[0]
        );
        assert!(
            near(grown.vertices[6], [1.5, 1.5, 1.5]),
            "{:?}",
            grown.vertices[6]
        );
        assert_eq!(offset_mitred(&cube, 0., &|| false).unwrap(), cube);
        assert_eq!(tolerance(&cube, [1., 1., 1., 0., 0.]).unwrap(), cube);
        assert!(offset_mitred(&cube, f64::NAN, &|| false).is_err());
    }

    #[test]
    fn tolerance_scales_one_axis_about_the_centre() {
        let m = washer(64, 20., 5., 2.);
        let out = tolerance(&m, [1.01, 1., 1., 0., 0.]).unwrap();
        let extent = |mesh: &Mesh, axis: usize| {
            let v: Vec<f64> = mesh.vertices.iter().map(|p| p[axis]).collect();
            v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - v.iter().copied().fold(f64::INFINITY, f64::min)
        };
        assert!((extent(&out, 0) / extent(&m, 0) - 1.01).abs() < 1e-9);
        assert!((extent(&out, 1) - extent(&m, 1)).abs() < 1e-9);
        assert!((extent(&out, 2) - extent(&m, 2)).abs() < 1e-9);
        assert!(tolerance(&m, [0., 1., 1., 0., 0.]).is_err());
    }

    fn near(p: [f64; 3], q: [f64; 3]) -> bool {
        (0..3).all(|k| (p[k] - q[k]).abs() < 1e-9)
    }
}
