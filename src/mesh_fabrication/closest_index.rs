//! Repeated Mesh Closest Point queries on one immutable mesh snapshot.
//!
//! The first query of a mesh runs the plain full scan (`closest_point`), so a
//! single query never pays for an index. From the second query of the same
//! `Arc<Mesh>` on, a bounding-volume tree over the triangles prunes faces that
//! cannot hold the answer. The tree returns exactly the point the full scan
//! returns: each triangle's candidates are computed with the same arithmetic,
//! distances are compared with the same exact predicate, and exact ties keep
//! the lowest face index, which is the face the scan keeps.
use super::{P, closest_segment, mul, raw_check, tick};
use crate::engine::{cancelled, cross, dot, finite_point, shape, sub};
use crate::model::{Mesh, Value};
use crate::robust_geometry::compare_squared_distances;
use std::cmp::Ordering;
use std::sync::{Arc, Mutex, Weak};

/// Faces per leaf.
const LEAF: usize = 4;
/// A face with a corner whose angle has a squared sine below this is a sliver:
/// a small angle at the first corner makes its normal poorly conditioned, and a
/// small angle at any corner lets the rounded inside test accept a projected
/// candidate far beyond that corner, off the face's box. Slivers skip the tree
/// and are checked by every query. Elsewhere the sine is at least 1e-4, so a
/// candidate stays within about 1e4 ulps of the coordinate scale of its face.
const SLIVER_SINE_SQUARED: f64 = 1e-8;
/// Pruning slack relative to the coordinate scale. For non-sliver faces the
/// candidate points are within about 1e4 ulps (a relative error near 2e-12 of
/// the scale) of their face; 1e-9 leaves a wide safety factor and costs nothing.
const SLACK: f64 = 1e-9;
/// Above this coordinate magnitude the per-face products (up to four factors)
/// could overflow, so pruning bounds are not trusted and queries use the scan.
const MAGNITUDE_LIMIT: f64 = 1e60;

#[derive(Clone, Copy)]
struct Node {
    lo: P,
    hi: P,
    /// Leaf: first entry in `faces`. Inner: index of the second child (the
    /// first child is the next node).
    start: u32,
    /// Leaf: number of faces. Inner: 0.
    count: u32,
}

pub(super) struct ClosestIndex {
    nodes: Vec<Node>,
    faces: Vec<u32>,
    slivers: Vec<u32>,
    /// Largest absolute vertex coordinate.
    scale: f64,
}

fn corners(m: &Mesh, face: u32) -> [P; 3] {
    m.triangles[face as usize].map(|v| m.vertices[v as usize])
}

impl ClosestIndex {
    /// The mesh must already have passed `validate_mesh`.
    pub(super) fn build(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        let scale = m
            .vertices
            .iter()
            .flatten()
            .fold(0f64, |s, x| s.max(x.abs()));
        let mut faces = Vec::with_capacity(m.triangles.len());
        let mut slivers = Vec::new();
        let mut centre = Vec::with_capacity(m.triangles.len());
        for face in 0..m.triangles.len() as u32 {
            tick(face as usize, stop)?;
            let [a, b, c] = corners(m, face);
            let (e1, e2, e3) = (sub(b, a), sub(c, a), sub(c, b));
            let n = cross(e1, e2);
            let nn = dot(n, n);
            let [l1, l2, l3] = [e1, e2, e3].map(|e| dot(e, e));
            // sin² of a corner is nn over the product of its two squared edge
            // lengths, so the smallest sine pairs with the largest product.
            let widest = (l1 * l2).max(l1 * l3).max(l2 * l3);
            // Zero-area and underflowing faces count as slivers too.
            if !nn.is_normal() || nn < SLIVER_SINE_SQUARED * widest {
                slivers.push(face);
            } else {
                faces.push(face);
            }
            centre.push([0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.));
        }
        let mut index = Self {
            nodes: Vec::with_capacity(2 * faces.len() / LEAF + 1),
            faces,
            slivers,
            scale,
        };
        if index.faces.is_empty() {
            return Ok(index);
        }
        // (node slot, first face, face count)
        let mut work = vec![(None::<usize>, 0usize, index.faces.len())];
        while let Some((parent, start, count)) = work.pop() {
            if index.nodes.len().is_multiple_of(256) {
                cancelled(stop)?;
            }
            let slot = index.nodes.len();
            if let Some(parent) = parent {
                index.nodes[parent].start = slot as u32;
            }
            let range = &mut index.faces[start..start + count];
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            let (mut clo, mut chi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for &face in range.iter() {
                for p in corners(m, face) {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                let c = centre[face as usize];
                for k in 0..3 {
                    clo[k] = clo[k].min(c[k]);
                    chi[k] = chi[k].max(c[k]);
                }
            }
            let axis = (0..3)
                .max_by(|&i, &j| (chi[i] - clo[i]).total_cmp(&(chi[j] - clo[j])))
                .unwrap_or(0);
            if count <= LEAF || chi[axis] - clo[axis] <= 0. {
                index.nodes.push(Node {
                    lo,
                    hi,
                    start: start as u32,
                    count: count as u32,
                });
                continue;
            }
            let half = count / 2;
            range.select_nth_unstable_by(half, |&f, &g| {
                centre[f as usize][axis].total_cmp(&centre[g as usize][axis])
            });
            index.nodes.push(Node {
                lo,
                hi,
                start: 0,
                count: 0,
            });
            // The first child is built next, directly after its parent.
            work.push((Some(slot), start + half, count - half));
            work.push((None, start, half));
        }
        Ok(index)
    }

    /// Same result as `closest_point` on the indexed mesh. `p` must be finite.
    pub(super) fn closest(&self, m: &Mesh, p: P, stop: &dyn Fn() -> bool) -> Result<P, String> {
        let far = p.iter().fold(0f64, |s, x| s.max(x.abs()));
        if self.scale > MAGNITUDE_LIMIT || far > MAGNITUDE_LIMIT {
            return scan(m, p, stop);
        }
        // The scan accepts its very first candidate unconditionally and never
        // replaces a non-finite best; elsewhere non-finite candidates lose.
        let mut first = None;
        if !m.triangles.is_empty() {
            face_candidates(p, corners(m, 0), |x| {
                first.get_or_insert(x);
            });
        }
        if let Some(x) = first.filter(|x| !finite_point(*x)) {
            return Ok(x);
        }
        let mut best = None::<(P, u32)>;
        let mut seen = 0usize;
        let mut visit = |face: u32, best: &mut Option<(P, u32)>| -> Result<(), String> {
            tick(seen, stop)?;
            seen += 1;
            face_candidates(p, corners(m, face), |x| {
                let better = match *best {
                    None => finite_point(x),
                    Some((previous, owner)) => match compare_squared_distances(p, x, previous) {
                        Some(Ordering::Less) => true,
                        // The full scan keeps the first face of an exact tie.
                        Some(Ordering::Equal) => face < owner,
                        _ => false,
                    },
                };
                if better {
                    *best = Some((x, face));
                }
            });
            Ok(())
        };
        for &face in &self.slivers {
            visit(face, &mut best)?;
        }
        let margin = SLACK * (1. + self.scale + far);
        // Squared radius beyond which a box cannot hold a better or tied point.
        let reach = |best: &Option<(P, u32)>| {
            best.map_or(f64::INFINITY, |(x, _)| {
                let d = sub(x, p);
                let r = dot(d, d).sqrt() + margin;
                r * r * (1. + 1e-12)
            })
        };
        let mut stack = Vec::with_capacity(64);
        if let Some(root) = self.nodes.first() {
            stack.push((0usize, box_distance(root, p)));
        }
        while let Some((at, near)) = stack.pop() {
            if near > reach(&best) {
                continue;
            }
            let node = self.nodes[at];
            if node.count > 0 {
                let start = node.start as usize;
                for &face in &self.faces[start..start + node.count as usize] {
                    visit(face, &mut best)?;
                }
                continue;
            }
            let (first, second) = (at + 1, node.start as usize);
            let (d1, d2) = (
                box_distance(&self.nodes[first], p),
                box_distance(&self.nodes[second], p),
            );
            // Push the farther child first so the nearer one is searched first.
            if d1 <= d2 {
                stack.push((second, d2));
                stack.push((first, d1));
            } else {
                stack.push((first, d1));
                stack.push((second, d2));
            }
        }
        best.map(|(x, _)| x)
            .ok_or_else(|| "面がありません。".into())
    }
}

fn box_distance(node: &Node, p: P) -> f64 {
    (0..3)
        .map(|k| {
            let d = (node.lo[k] - p[k]).max(p[k] - node.hi[k]).max(0.);
            d * d
        })
        .sum()
}

/// The full scan behind `closest_point`: every face in order, keeping the
/// first candidate of the smallest exact squared distance. The mesh must have
/// passed `validate_mesh` and `p` must be finite.
pub(super) fn scan(m: &Mesh, p: P, stop: &dyn Fn() -> bool) -> Result<P, String> {
    scan_hit(m, p, stop).map(|(point, _)| point)
}

/// The same full scan, also returning the original index of the winning face.
/// A strict comparison keeps the first face on exact ties.
pub(super) fn scan_hit(m: &Mesh, p: P, stop: &dyn Fn() -> bool) -> Result<(P, usize), String> {
    let mut best = None::<(P, usize)>;
    for face in 0..m.triangles.len() as u32 {
        tick(face as usize, stop)?;
        face_candidates(p, corners(m, face), |x| {
            if best.is_none_or(|(previous, _)| {
                compare_squared_distances(p, x, previous) == Some(Ordering::Less)
            }) {
                best = Some((x, face as usize));
            }
        });
    }
    best.ok_or_else(|| "面がありません。".into())
}

/// The candidates one face offers, in order: the projection onto its plane if
/// that lies inside, otherwise the nearest point of each edge.
fn face_candidates(p: P, [a, b, c]: [P; 3], mut consider: impl FnMut(P)) {
    let n = cross(sub(b, a), sub(c, a));
    let q = sub(p, mul(n, dot(sub(p, a), n) / dot(n, n)));
    let inside = dot(cross(sub(b, a), sub(q, a)), n) >= 0.
        && dot(cross(sub(c, b), sub(q, b)), n) >= 0.
        && dot(cross(sub(a, c), sub(q, c)), n) >= 0.;
    if inside {
        consider(q);
    } else {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            consider(closest_segment(p, u, v));
        }
    }
}

enum State {
    /// Queried once and validated; not indexed yet.
    Validated,
    Indexed(Arc<ClosestIndex>),
}

struct Cached {
    mesh: Weak<Mesh>,
    state: State,
}

// One mesh snapshot at a time. Weak identity cannot match a replaced or
// mutated mesh (Arc::make_mut detaches weak references) and does not keep a
// large mesh alive. Never hold the lock while validating, building or querying.
static LAST: Mutex<Option<Cached>> = Mutex::new(None);

fn lookup(mesh: &Arc<Mesh>) -> Option<Option<Arc<ClosestIndex>>> {
    let cache = LAST.lock().ok()?;
    let entry = cache.as_ref()?;
    (entry.mesh.as_ptr() == Arc::as_ptr(mesh)).then(|| match &entry.state {
        State::Validated => None,
        State::Indexed(index) => Some(Arc::clone(index)),
    })
}

fn remember(mesh: &Arc<Mesh>, state: State) {
    if let Ok(mut cache) = LAST.lock() {
        *cache = Some(Cached {
            mesh: Arc::downgrade(mesh),
            state,
        });
    }
}

/// The Mesh Closest Point node: mesh, point.
pub(super) fn run(a: &[&Value], stop: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let Value::Mesh(mesh) = shape(a)? else {
        return Err("メッシュを接続してください。".into());
    };
    let point = |a: &[&Value]| match a.get(1) {
        Some(Value::Point(p)) => Ok(*p),
        _ => Err("点を接続してください。".to_string()),
    };
    let index = match lookup(mesh) {
        None => {
            raw_check(mesh, stop)?;
            let p = point(a)?;
            let x = super::closest_point(mesh, p, stop)?;
            remember(mesh, State::Validated);
            return Ok(vec![Value::Point(x)]);
        }
        Some(index) => index,
    };
    // The cached snapshot passed raw_check and validate_mesh before.
    let p = point(a)?;
    if !finite_point(p) {
        return Err("無効な点です。".into());
    }
    let index = match index {
        Some(index) => index,
        None => {
            let index = Arc::new(ClosestIndex::build(mesh, stop)?);
            remember(mesh, State::Indexed(Arc::clone(&index)));
            index
        }
    };
    Ok(vec![Value::Point(index.closest(mesh, p, stop)?)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no() -> bool {
        false
    }

    /// Deterministic xorshift64* in [0, 1).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.next()
        }
    }

    fn sphere(rings: usize, segments: usize) -> Mesh {
        let mut vertices = vec![[0., 0., 1.]];
        for i in 1..rings {
            let t = std::f64::consts::PI * i as f64 / rings as f64;
            for j in 0..segments {
                let f = std::f64::consts::TAU * j as f64 / segments as f64;
                vertices.push([t.sin() * f.cos(), t.sin() * f.sin(), t.cos()]);
            }
        }
        vertices.push([0., 0., -1.]);
        let s = segments as u32;
        let ring = |i: usize, j: u32| 1 + (i as u32) * s + j % s;
        let south = vertices.len() as u32 - 1;
        let mut triangles = Vec::new();
        for j in 0..s {
            triangles.push([0, ring(0, j), ring(0, j + 1)]);
            triangles.push([south, ring(rings - 2, j + 1), ring(rings - 2, j)]);
        }
        for i in 0..rings - 2 {
            for j in 0..s {
                triangles.push([ring(i, j), ring(i + 1, j), ring(i + 1, j + 1)]);
                triangles.push([ring(i, j), ring(i + 1, j + 1), ring(i, j + 1)]);
            }
        }
        Mesh {
            vertices,
            triangles,
        }
    }

    /// Overlapping, crossing and duplicated faces, plus a few slivers.
    fn soup(rng: &mut Rng, faces: usize) -> Mesh {
        let mut m = Mesh::default();
        for k in 0..faces {
            let base = [0; 3].map(|_| rng.range(-5., 5.));
            let corner = |rng: &mut Rng| [0; 3].map(|_| rng.range(-1., 1.));
            let (b, c) = (corner(rng), corner(rng));
            let v = m.vertices.len() as u32;
            m.vertices.push(base);
            m.vertices.push(super::super::add(base, b));
            if k % 37 == 0 {
                // Nearly collinear: a sliver with a tiny first-corner angle.
                m.vertices.push(super::super::add(base, mul(b, 2.)));
                m.vertices[v as usize + 2][0] += 1e-5;
            } else if k % 29 == 0 {
                // A right angle at the first corner but a tiny one at the second.
                m.vertices.push(super::super::add(base, mul(c, 1e-6)));
            } else {
                m.vertices.push(super::super::add(base, c));
            }
            m.triangles.push([v, v + 1, v + 2]);
            if k % 11 == 0 {
                m.triangles.push([v + 2, v + 1, v]);
            }
        }
        m
    }

    fn assert_matches_scan(m: &Mesh, queries: &[P]) {
        crate::engine::validate_mesh(m, &no).unwrap();
        let index = ClosestIndex::build(m, &no).unwrap();
        for &p in queries {
            let scan = super::super::closest_point(m, p, &no).unwrap();
            let tree = index.closest(m, p, &no).unwrap();
            assert_eq!(
                scan.map(f64::to_bits),
                tree.map(f64::to_bits),
                "query {p:?}"
            );
        }
    }

    #[test]
    fn indexed_closest_point_equals_full_scan_on_random_queries() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let ball = sphere(40, 64);
        let mut queries: Vec<P> = (0..400)
            .map(|_| [0; 3].map(|_| rng.range(-2.5, 2.5)))
            .collect();
        // Exact vertices and edge midpoints tie between several faces.
        queries.extend(ball.vertices.iter().step_by(7).copied());
        queries.extend(ball.triangles.iter().step_by(13).map(|t| {
            let [a, b, _] = t.map(|v| ball.vertices[v as usize]);
            mul(super::super::add(a, b), 0.5)
        }));
        queries.push([0.; 3]);
        assert_matches_scan(&ball, &queries);

        let mess = soup(&mut rng, 900);
        let mut queries: Vec<P> = (0..400)
            .map(|_| [0; 3].map(|_| rng.range(-8., 8.)))
            .collect();
        queries.extend(mess.vertices.iter().step_by(5).copied());
        assert_matches_scan(&mess, &queries);
        let index = ClosestIndex::build(&mess, &no).unwrap();
        assert!(!index.slivers.is_empty());

        // A tiny angle at any corner, not just the first, makes a sliver.
        let thin = |c: P| Mesh {
            vertices: vec![[0.; 3], [1., 0., 0.], c],
            triangles: vec![[0, 1, 2]],
        };
        for (c, sliver) in [
            ([0., 1e-6, 0.], true),
            ([1., 1e-6, 0.], true),
            ([0.5, 1e-6, 0.], true),
            ([0., 1e-3, 0.], false),
        ] {
            let index = ClosestIndex::build(&thin(c), &no).unwrap();
            assert_eq!(index.slivers.len(), usize::from(sliver), "{c:?}");
        }
    }

    /// Two parallel lattice sheets (z = 0 and z = 2) with every vertex stored
    /// twice, faces in a shuffled order, a few near-degenerate slivers and tiny
    /// faces. Lattice queries sit exactly on vertices, edges and the mid plane,
    /// so many faces tie and only the face order decides the answer.
    fn tied_sheets(rng: &mut Rng, n: u32) -> Mesh {
        let mut m = Mesh::default();
        for z in [0., 2.] {
            let base = m.vertices.len() as u32;
            for j in 0..=n {
                for i in 0..=n {
                    let p = [f64::from(i), f64::from(j), z];
                    // Coincident duplicate vertices.
                    m.vertices.push(p);
                    m.vertices.push(p);
                }
            }
            let at = |i: u32, j: u32, copy: u32| base + 2 * (j * (n + 1) + i) + copy;
            for j in 0..n {
                for i in 0..n {
                    let c = u32::from(rng.next() < 0.5);
                    m.triangles
                        .push([at(i, j, c), at(i + 1, j, 1 - c), at(i + 1, j + 1, c)]);
                    m.triangles
                        .push([at(i, j, 1 - c), at(i + 1, j + 1, c), at(i, j + 1, 0)]);
                }
            }
        }
        for k in 0..2 * n {
            let v = m.vertices.len() as u32;
            let x = f64::from(k % n) + 0.5;
            let y = f64::from(k / n) + 0.25;
            if k % 2 == 0 {
                // A sliver whose area is just above the zero-area limit.
                m.vertices
                    .extend([[x, y, 1.], [x + 1., y, 1.], [x + 0.5, y + 4e-12, 1.]]);
            } else {
                // A tiny but well shaped face.
                m.vertices
                    .extend([[x, y, 1.], [x + 2e-6, y, 1.], [x, y + 2e-6, 1.]]);
            }
            m.triangles.push([v, v + 1, v + 2]);
        }
        // Fisher-Yates shuffle of the face order.
        for i in (1..m.triangles.len()).rev() {
            let j = (rng.next() * (i + 1) as f64) as usize;
            m.triangles.swap(i, j);
        }
        m
    }

    #[test]
    fn indexed_closest_point_keeps_scan_ties_on_degenerate_duplicated_meshes() {
        for seed in 1..=6u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let n = 6 + 2 * seed as u32;
            let m = tied_sheets(&mut rng, n);
            let half = |k: u32| f64::from(k) * 0.5;
            let mut queries = Vec::new();
            for j in 0..=2 * n {
                for i in 0..=2 * n {
                    for z in [-1., 0., 1., 3.] {
                        queries.push([half(i), half(j), z]);
                    }
                }
            }
            let edge = f64::from(n);
            queries.extend((0..300).map(|_| {
                [
                    rng.range(-1., edge + 1.),
                    rng.range(-1., edge + 1.),
                    rng.range(-1., 3.),
                ]
            }));
            queries.extend([[-50., -50., 1.], [edge + 9., 0.5, 1.], [1e6, -1e6, 1e6]]);
            assert_matches_scan(&m, &queries);
            assert!(!ClosestIndex::build(&m, &no).unwrap().slivers.is_empty());
        }
    }

    #[test]
    fn node_reuses_one_index_per_mesh_snapshot_and_matches_scan() {
        let mesh = Arc::new(sphere(12, 16));
        let other = Arc::new(sphere(9, 11));
        let ask = |m: &Arc<Mesh>, p: P| {
            let (mv, pv) = (Value::Mesh(Arc::clone(m)), Value::Point(p));
            match run(&[&mv, &pv], &no).unwrap().as_slice() {
                [Value::Point(x)] => *x,
                other => panic!("unexpected output {other:?}"),
            }
        };
        let mut rng = Rng(7);
        for round in 0..30 {
            let m = if round % 10 == 9 { &other } else { &mesh };
            let p = [0; 3].map(|_| rng.range(-2., 2.));
            let scan = super::super::closest_point(m, p, &no).unwrap();
            assert_eq!(ask(m, p), scan);
        }
        // Invalid inputs still give the node's own messages on a cached mesh.
        ask(&mesh, [0.1, 0.2, 3.]);
        ask(&mesh, [0.3, -0.2, 3.]);
        assert!(matches!(lookup(&mesh), Some(Some(_))));
        let mv = Value::Mesh(Arc::clone(&mesh));
        assert_eq!(
            run(&[&mv, &Value::Number(1.)], &no).unwrap_err(),
            "点を接続してください。"
        );
        assert_eq!(
            run(&[&mv, &Value::Point([f64::NAN, 0., 0.])], &no).unwrap_err(),
            "無効な点です。"
        );
        let cancel = || true;
        assert!(ClosestIndex::build(&sphere(40, 64), &cancel).is_err());
    }

    /// Welded random meshes at several coordinate scales: faces share vertices
    /// from a small pool, every face is stored with its reverse winding and
    /// rotations, and queries sit on vertices, edge midpoints, centroids and
    /// mirror points that are equidistant from several faces.
    #[test]
    fn indexed_closest_point_equals_full_scan_on_welded_random_meshes() {
        for seed in 1..=24u64 {
            let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
            let scale = [1e-3, 1., 1e4][seed as usize % 3];
            let pool = 6 + (seed as usize % 5) * 7;
            let mut m = Mesh {
                vertices: (0..pool)
                    .map(|_| [0; 3].map(|_| scale * rng.range(-1., 1.)))
                    .collect(),
                triangles: Vec::new(),
            };
            // A mirrored copy of a few vertices makes equidistant queries.
            for v in 0..3 {
                let [x, y, z] = m.vertices[v];
                m.vertices.push([-x, y, z]);
            }
            let n = m.vertices.len();
            let pick = |rng: &mut Rng| ((rng.next() * n as f64) as u32).min(n as u32 - 1);
            while m.triangles.len() < 40 + 30 * (seed as usize % 4) {
                let t = [pick(&mut rng), pick(&mut rng), pick(&mut rng)];
                let [a, b, c] = t.map(|v| m.vertices[v as usize]);
                if crate::engine::length(cross(sub(b, a), sub(c, a))) < 1e-12 {
                    continue;
                }
                m.triangles.push(t);
                match rng.next() {
                    r if r < 0.2 => m.triangles.push([t[2], t[1], t[0]]),
                    r if r < 0.3 => m.triangles.push([t[1], t[2], t[0]]),
                    r if r < 0.35 => m.triangles.push(t),
                    _ => {}
                }
            }
            let mut queries: Vec<P> = m.vertices.clone();
            for t in &m.triangles {
                let [a, b, c] = t.map(|v| m.vertices[v as usize]);
                queries.push(mul(super::super::add(a, b), 0.5));
                queries.push([0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.));
            }
            queries.push([0.; 3]);
            queries.extend((0..60).map(|_| [0; 3].map(|_| scale * rng.range(-2., 2.))));
            queries.extend((0..20).map(|_| [0., scale * rng.range(-1., 1.), 0.]));
            assert_matches_scan(&m, &queries);
        }
    }

    /// Timing report, not a check: run with
    /// `cargo test --release --lib bench_indexed_closest_point -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark"]
    fn bench_indexed_closest_point() {
        use std::time::Instant;
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        let m = Arc::new(sphere(201, 500));
        let mut rng = Rng(12345);
        let random: Vec<P> = (0..1000)
            .map(|_| [0; 3].map(|_| rng.range(-2., 2.)))
            .collect();
        let near: Vec<P> = random
            .iter()
            .map(|q| mul(*q, 1.001 / dot(*q, *q).sqrt()))
            .collect();
        let mv = Value::Mesh(Arc::clone(&m));
        let call = |q: P| match run(&[&mv, &Value::Point(q)], &no).unwrap().as_slice() {
            [Value::Point(x)] => *x,
            other => panic!("unexpected output {other:?}"),
        };
        let t = Instant::now();
        let scans: Vec<P> = random[..20]
            .iter()
            .map(|q| super::super::closest_point(&m, *q, &no).unwrap())
            .collect();
        eprintln!("triangles {}", m.triangles.len());
        eprintln!("full scan: {:.3} ms/query", ms(t) / 20.);
        let t = Instant::now();
        call(random[0]);
        eprintln!("node, 1st query (scan): {:.3} ms", ms(t));
        let t = Instant::now();
        call(random[1]);
        eprintln!("node, 2nd query (build + query): {:.3} ms", ms(t));
        let t = Instant::now();
        let index = ClosestIndex::build(&m, &no).unwrap();
        eprintln!("index build alone: {:.3} ms", ms(t));
        for (label, qs) in [("random in box", &random), ("near surface", &near)] {
            let t = Instant::now();
            qs.iter().for_each(|q| {
                call(*q);
            });
            eprintln!("node, later queries {label}: {:.4} ms/query", ms(t) / 1000.);
        }
        let t = Instant::now();
        index.closest(&m, [0.; 3], &no).unwrap();
        eprintln!("centre (equidistant to all faces): {:.3} ms", ms(t));
        for (q, s) in random[..20].iter().zip(&scans) {
            assert_eq!(call(*q), *s);
        }
    }
}
