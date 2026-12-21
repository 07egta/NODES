//! Mesh editing tools (independent NODES code, written from the textbook definitions;
//! no GPL/LGPL code was read). Loop subdivision, face splitting, Taubin smoothing,
//! isotropic remeshing, hole filling, offsetting and thickening of indexed triangle meshes.
//!
//! Every function checks the input, honours `stop` (cancel) and refuses results larger
//! than the model limits. Nothing here panics on hostile meshes.
#![allow(clippy::needless_range_loop)]
pub mod incremental_normals;
pub(crate) mod manifold_boolean;
pub mod normal_sampling;

use crate::engine::cancelled;
use crate::model::{MAX_TRIANGLES, MAX_VERTICES, Mesh};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type P = [f64; 3];
pub type Stop<'a> = &'a dyn Fn() -> bool;
type Tri = [u32; 3];
type EdgeMap = BTreeMap<(u32, u32), Vec<EdgeUse>>;

pub(crate) fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn mul(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub(crate) fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}
pub(crate) fn unit(a: P) -> Option<P> {
    let l = len(a);
    (l.is_finite() && l > 1e-300).then(|| mul(a, 1. / l))
}
fn mid(a: P, b: P) -> P {
    mul(add(a, b), 0.5)
}
fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}
fn at(v: &[P], i: u32) -> P {
    v.get(i as usize).copied().unwrap_or([0.; 3])
}
pub(crate) fn tick(i: usize, stop: Stop) -> Result<(), String> {
    if i.is_multiple_of(256) {
        cancelled(stop)?;
    }
    Ok(())
}
fn finite(p: P) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() <= 1e9)
}

/// One use of an edge by a triangle: the directed edge `from -> to` and the third corner.
#[derive(Clone, Copy, Debug)]
pub struct EdgeUse {
    pub face: usize,
    pub from: u32,
    pub to: u32,
    pub opposite: u32,
}

/// Size, index and coordinate check of a hostile input mesh.
pub fn raw_check(m: &Mesh, stop: Stop) -> Result<(), String> {
    if m.vertices.len() > MAX_VERTICES || m.triangles.len() > MAX_TRIANGLES {
        return Err("メッシュが上限を超えています。".into());
    }
    for (i, p) in m.vertices.iter().enumerate() {
        tick(i, stop)?;
        if !finite(*p) {
            return Err("無効な頂点座標があります。".into());
        }
    }
    let n = m.vertices.len();
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        if t.iter().any(|&v| v as usize >= n) {
            return Err("面の頂点番号が範囲外です。".into());
        }
    }
    Ok(())
}
fn limits(vertices: usize, triangles: usize) -> Result<(), String> {
    if vertices > MAX_VERTICES || triangles > MAX_TRIANGLES {
        Err("結果が大きすぎます。段数や細かさを減らしてください。".into())
    } else {
        Ok(())
    }
}

pub fn edge_map(tris: &[Tri], stop: Stop) -> Result<EdgeMap, String> {
    let mut edges = EdgeMap::new();
    for (f, t) in tris.iter().enumerate() {
        tick(f, stop)?;
        for k in 0..3 {
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            edges.entry(key(a, b)).or_default().push(EdgeUse {
                face: f,
                from: a,
                to: b,
                opposite: c,
            });
        }
    }
    Ok(edges)
}
/// Vertices on an edge that does not have exactly two faces.
pub fn boundary_flags(count: usize, edges: &EdgeMap) -> Vec<bool> {
    let mut flags = vec![false; count];
    for (&(a, b), uses) in edges {
        if uses.len() != 2 {
            for v in [a, b] {
                if let Some(f) = flags.get_mut(v as usize) {
                    *f = true;
                }
            }
        }
    }
    flags
}
/// Sorted neighbour IDs. Canonical edge keys are ordered by the smaller
/// endpoint, then the larger one, so lower IDs are visited before higher IDs.
pub fn neighbours(count: usize, edges: &EdgeMap) -> Vec<Vec<u32>> {
    let mut n = vec![Vec::new(); count];
    for &(a, b) in edges.keys() {
        if let Some(l) = n.get_mut(a as usize) {
            l.push(b);
        }
        if let Some(l) = n.get_mut(b as usize) {
            l.push(a);
        }
    }
    n
}
/// Area-weighted vertex normals (zero for vertices without a usable face).
pub fn vertex_normals(v: &[P], tris: &[Tri]) -> Vec<P> {
    let mut n = vec![[0.; 3]; v.len()];
    for t in tris {
        let c = cross(sub(at(v, t[1]), at(v, t[0])), sub(at(v, t[2]), at(v, t[0])));
        for &i in t {
            if let Some(s) = n.get_mut(i as usize) {
                *s = add(*s, c);
            }
        }
    }
    n.into_iter().map(|s| unit(s).unwrap_or([0.; 3])).collect()
}
fn tri_normal(v: &[P], t: Tri) -> P {
    cross(sub(at(v, t[1]), at(v, t[0])), sub(at(v, t[2]), at(v, t[0])))
}
fn edge_len(v: &[P], a: u32, b: u32) -> f64 {
    len(sub(at(v, a), at(v, b)))
}

// ---------------------------------------------------------------- Loop subdivision

/// Loop subdivision (Loop 1987): every triangle becomes four; interior vertices and edge
/// points use the standard masks. Boundary and non-manifold edges stay creases.
pub fn loop_subdivide(m: &Mesh, levels: usize, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !(1..=4).contains(&levels) {
        return Err("Loop 細分化は 1〜4 段です。".into());
    }
    let mut cur = m.clone();
    for _ in 0..levels {
        cancelled(stop)?;
        cur = loop_level(&cur, stop)?;
    }
    Ok(cur)
}
fn loop_level(m: &Mesh, stop: Stop) -> Result<Mesh, String> {
    let edges = edge_map(&m.triangles, stop)?;
    let nv = m.vertices.len();
    limits(nv + edges.len(), m.triangles.len() * 4)?;
    let mut index: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut edge_pts: Vec<P> = Vec::with_capacity(edges.len());
    let mut ring: Vec<Vec<u32>> = vec![Vec::new(); nv];
    let mut crease: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for (k, (&(a, b), uses)) in edges.iter().enumerate() {
        tick(k, stop)?;
        let (pa, pb) = (at(&m.vertices, a), at(&m.vertices, b));
        let p = match uses.as_slice() {
            [u, w] => add(
                mul(add(pa, pb), 3. / 8.),
                mul(
                    add(at(&m.vertices, u.opposite), at(&m.vertices, w.opposite)),
                    1. / 8.,
                ),
            ),
            _ => mid(pa, pb),
        };
        if let Some(r) = ring.get_mut(a as usize) {
            r.push(b);
        }
        if let Some(r) = ring.get_mut(b as usize) {
            r.push(a);
        }
        if uses.len() != 2 {
            if let Some(r) = crease.get_mut(a as usize) {
                r.push(b);
            }
            if let Some(r) = crease.get_mut(b as usize) {
                r.push(a);
            }
        }
        index.insert((a, b), (nv + edge_pts.len()) as u32);
        edge_pts.push(p);
    }
    let mut vertices: Vec<P> = Vec::with_capacity(nv + edge_pts.len());
    for i in 0..nv {
        tick(i, stop)?;
        let p = at(&m.vertices, i as u32);
        let (r, c) = (&ring[i], &crease[i]);
        let q = if r.is_empty() {
            p
        } else if c.is_empty() {
            let n = r.len() as f64;
            let beta = if r.len() == 3 {
                3. / 16.
            } else {
                let t = 3. / 8. + 0.25 * (std::f64::consts::TAU / n).cos();
                (5. / 8. - t * t) / n
            };
            let sum = r.iter().fold([0.; 3], |s, &j| add(s, at(&m.vertices, j)));
            add(mul(p, 1. - n * beta), mul(sum, beta))
        } else if let [c0, c1] = c.as_slice() {
            add(
                mul(p, 0.75),
                mul(add(at(&m.vertices, *c0), at(&m.vertices, *c1)), 0.125),
            )
        } else {
            p
        };
        vertices.push(q);
    }
    vertices.extend(edge_pts);
    let mut tris = Vec::with_capacity(m.triangles.len() * 4);
    for (i, &[a, b, c]) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let get = |x: u32, y: u32| {
            index
                .get(&key(x, y))
                .copied()
                .ok_or("辺の索引が壊れています。")
        };
        let (ab, bc, ca) = (get(a, b)?, get(b, c)?, get(c, a)?);
        tris.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
    }
    Ok(Mesh {
        vertices,
        triangles: tris,
    })
}

// ---------------------------------------------------------------- face splitting

fn split_triangle(t: Tri, midpoints: &BTreeMap<(u32, u32), u32>, v: &[P], out: &mut Vec<Tri>) {
    let e = [key(t[0], t[1]), key(t[1], t[2]), key(t[2], t[0])];
    let mk = [
        midpoints.get(&e[0]).copied(),
        midpoints.get(&e[1]).copied(),
        midpoints.get(&e[2]).copied(),
    ];
    match mk.iter().flatten().count() {
        0 => out.push(t),
        1 => {
            let u = mk.iter().position(|m| m.is_some()).unwrap_or(0);
            let (a, b, c) = (t[u], t[(u + 1) % 3], t[(u + 2) % 3]);
            if let Some(m) = mk[u] {
                out.push([a, m, c]);
                out.push([m, b, c]);
            }
        }
        2 => {
            let u = mk.iter().position(|m| m.is_none()).unwrap_or(2);
            let s = (u + 1) % 3;
            let (a, b, c) = (t[s], t[(s + 1) % 3], t[(s + 2) % 3]);
            let (Some(m1), Some(m2)) = (mk[s], mk[(s + 1) % 3]) else {
                out.push(t);
                return;
            };
            out.push([m1, b, m2]);
            if len(sub(at(v, m1), at(v, c))) <= len(sub(at(v, a), at(v, m2))) {
                out.push([a, m1, c]);
                out.push([m1, m2, c]);
            } else {
                out.push([a, m1, m2]);
                out.push([a, m2, c]);
            }
        }
        _ => {
            if let [Some(m0), Some(m1), Some(m2)] = mk {
                let (a, b, c) = (t[0], t[1], t[2]);
                out.extend([[a, m0, m2], [m0, b, m1], [m2, m1, c], [m0, m1, m2]]);
            } else {
                out.push(t);
            }
        }
    }
}
/// Split every triangle into three around its centroid, `levels` times.
pub fn split_centroid(m: &Mesh, levels: usize, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !(1..=4).contains(&levels) {
        return Err("面分割は 1〜4 段です。".into());
    }
    let mut cur = m.clone();
    for _ in 0..levels {
        cancelled(stop)?;
        limits(
            cur.vertices.len() + cur.triangles.len(),
            cur.triangles.len() * 3,
        )?;
        let mut tris = Vec::with_capacity(cur.triangles.len() * 3);
        for (i, &[a, b, c]) in cur.triangles.iter().enumerate() {
            tick(i, stop)?;
            let centre = cur.vertices.len() as u32;
            let p = mul(
                add(
                    add(at(&cur.vertices, a), at(&cur.vertices, b)),
                    at(&cur.vertices, c),
                ),
                1. / 3.,
            );
            cur.vertices.push(p);
            tris.extend([[a, b, centre], [b, c, centre], [c, a, centre]]);
        }
        cur.triangles = tris;
    }
    Ok(cur)
}
/// Bisect every edge longer than `max_len` (conforming, no T-junctions) until none is.
pub fn split_long_edges(m: &Mesh, max_len: f64, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !(max_len.is_finite() && max_len > 0.) {
        return Err("最大辺長は正の数にしてください。".into());
    }
    let mut cur = m.clone();
    split_long(&mut cur.vertices, &mut cur.triangles, max_len, stop)?;
    Ok(cur)
}
fn split_long(v: &mut Vec<P>, f: &mut Vec<Tri>, max_len: f64, stop: Stop) -> Result<(), String> {
    for _ in 0..24 {
        cancelled(stop)?;
        let mut marked: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for (i, t) in f.iter().enumerate() {
            tick(i, stop)?;
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if edge_len(v, a, b) > max_len {
                    marked.entry(key(a, b)).or_insert(0);
                }
            }
        }
        if marked.is_empty() {
            return Ok(());
        }
        limits(v.len() + marked.len(), f.len().saturating_mul(4))?;
        for (&(a, b), id) in marked.iter_mut() {
            *id = v.len() as u32;
            let p = mid(at(v, a), at(v, b));
            v.push(p);
        }
        let mut out = Vec::with_capacity(f.len() * 2);
        for (i, &t) in f.iter().enumerate() {
            tick(i, stop)?;
            split_triangle(t, &marked, v, &mut out);
        }
        *f = out;
    }
    Err("辺の分割が収束しません。最大辺長を大きくしてください。".into())
}

// ---------------------------------------------------------------- Taubin smoothing

/// Taubin lambda|mu smoothing: a shrink step followed by an inflate step, so the shape
/// keeps its volume. `strength` is lambda; mu follows from a 0.1 pass-band frequency.
pub fn taubin(
    m: &Mesh,
    iterations: usize,
    strength: f64,
    fix_boundary: bool,
    stop: Stop,
) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if iterations == 0 || iterations > 200 || !(0.01..=0.95).contains(&strength) {
        return Err("平滑化の設定が範囲外です。".into());
    }
    let lambda = strength;
    let mu = 1. / (0.1 - 1. / lambda);
    let edges = edge_map(&m.triangles, stop)?;
    let nb = neighbours(m.vertices.len(), &edges);
    let fixed = if fix_boundary {
        boundary_flags(m.vertices.len(), &edges)
    } else {
        vec![false; m.vertices.len()]
    };
    // Adjacency and boundary flags own their data; the edge map is no longer needed.
    drop(edges);
    let mut v = m.vertices.clone();
    // Both buffers start with the original fixed/isolated vertices. Every other
    // vertex is overwritten on each pass, so neither buffer needs a full copy.
    let mut next = v.clone();
    for _ in 0..iterations {
        for factor in [lambda, mu] {
            cancelled(stop)?;
            for (i, ns) in nb.iter().enumerate() {
                tick(i, stop)?;
                if ns.is_empty() || fixed[i] {
                    continue;
                }
                let avg = mul(
                    ns.iter().fold([0.; 3], |s, &j| add(s, at(&v, j))),
                    1. / ns.len() as f64,
                );
                next[i] = add(v[i], mul(sub(avg, v[i]), factor));
            }
            std::mem::swap(&mut v, &mut next);
        }
    }
    drop(next);
    Ok(Mesh {
        vertices: v,
        triangles: m.triangles.clone(),
    })
}

// ---------------------------------------------------------------- spatial grid

pub fn closest_on_triangle(p: P, a: P, b: P, c: P) -> P {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0. && d2 <= 0. {
        return a;
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0. && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. && d1 - d3 != 0. {
        return add(a, mul(ab, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0. && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. && d2 - d6 != 0. {
        return add(a, mul(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 - d3 >= 0. && d5 - d6 >= 0. && (d4 - d3) + (d5 - d6) != 0. {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add(b, mul(sub(c, b), w));
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-300 {
        return a;
    }
    add(a, add(mul(ab, vb / sum), mul(ac, vc / sum)))
}

/// Uniform grid over the triangles of a mesh, for nearest-point queries that only need to
/// look at the 3x3x3 block of cells around the query.
pub struct TriGrid {
    cell: f64,
    origin: P,
    cells: HashMap<(i64, i64, i64), Vec<u32>>,
    verts: Vec<P>,
    tris: Vec<Tri>,
}
/// A nearest-point hit: the point on the surface, the face normal and the distance.
pub struct Hit {
    pub point: P,
    pub normal: P,
    pub distance: f64,
}
impl TriGrid {
    pub fn new(m: &Mesh, min_cell: f64, stop: Stop) -> Result<Self, String> {
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for p in &m.vertices {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if m.vertices.is_empty() || m.triangles.is_empty() {
            return Err("空のメッシュです。".into());
        }
        let extent = (0..3).map(|k| hi[k] - lo[k]).fold(0., f64::max);
        let cell = min_cell.max(extent / 200.).max(1e-9);
        let mut grid = Self {
            cell,
            origin: lo,
            cells: HashMap::new(),
            verts: m.vertices.clone(),
            tris: m.triangles.clone(),
        };
        let mut inserted = 0usize;
        for (f, t) in m.triangles.iter().enumerate() {
            tick(f, stop)?;
            let ps = t.map(|i| at(&m.vertices, i));
            let (mut a, mut b) = ([i64::MAX; 3], [i64::MIN; 3]);
            for p in ps {
                let c = grid.cell_of(p);
                for k in 0..3 {
                    a[k] = a[k].min(c[k]);
                    b[k] = b[k].max(c[k]);
                }
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        inserted += 1;
                        if inserted > 4_000_000 {
                            return Err("衝突判定の格子が大きすぎます。".into());
                        }
                        grid.cells.entry((x, y, z)).or_default().push(f as u32);
                    }
                }
            }
        }
        Ok(grid)
    }
    fn cell_of(&self, p: P) -> [i64; 3] {
        let mut c = [0i64; 3];
        for k in 0..3 {
            c[k] = ((p[k] - self.origin[k]) / self.cell)
                .floor()
                .clamp(-1e12, 1e12) as i64;
        }
        c
    }
    pub fn cell_size(&self) -> f64 {
        self.cell
    }
    /// Nearest surface point among the triangles in the 3x3x3 cells around `p`.
    pub fn nearest(&self, p: P) -> Option<Hit> {
        let c = self.cell_of(p);
        let mut best: Option<Hit> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = self.cells.get(&(c[0] + dx, c[1] + dy, c[2] + dz)) else {
                        continue;
                    };
                    for &f in list {
                        let Some(t) = self.tris.get(f as usize) else {
                            continue;
                        };
                        let [a, b, cc] = t.map(|i| at(&self.verts, i));
                        let q = closest_on_triangle(p, a, b, cc);
                        let d = len(sub(p, q));
                        if best.as_ref().is_none_or(|h| d < h.distance) {
                            let normal = unit(cross(sub(b, a), sub(cc, a))).unwrap_or([0., 0., 1.]);
                            best = Some(Hit {
                                point: q,
                                normal,
                                distance: d,
                            });
                        }
                    }
                }
            }
        }
        best
    }
}

// ---------------------------------------------------------------- isotropic remeshing

/// Isotropic remeshing toward `target` edge length (0 = the current mean edge length).
/// Splits long edges, collapses short ones, flips toward valence 6 and smooths inside the
/// tangent plane, projecting back onto the input surface. Boundary and sharp-feature
/// vertices stay in place; long feature edges may be split without moving their endpoints.
/// Upper bound on neighbourhood visits in one remesh call (deterministic cost cap).
const REMESH_WORK_LIMIT: usize = 40_000_000;

// Conservative default for CAD creases, without changing existing node ports.
const REMESH_CREASE_COS: f64 = std::f64::consts::FRAC_1_SQRT_2;

fn lock_sharp_vertices(
    v: &[P],
    f: &[Tri],
    edges: &EdgeMap,
    locked: &mut [bool],
    stop: Stop,
) -> Result<(), String> {
    for (i, (&(a, b), uses)) in edges.iter().enumerate() {
        tick(i, stop)?;
        if locked[a as usize] && locked[b as usize] {
            continue;
        }
        let [u0, u1] = uses.as_slice() else {
            continue; // Boundary and non-manifold edges are already locked.
        };
        let (n0, n1) = (
            unit(tri_normal(v, f[u0.face])),
            unit(tri_normal(v, f[u1.face])),
        );
        let sharp = match (n0, n1) {
            (Some(n0), Some(n1)) => dot(n0, n1) <= REMESH_CREASE_COS,
            _ => true,
        };
        if sharp || u0.from != u1.to || u0.to != u1.from {
            locked[a as usize] = true;
            locked[b as usize] = true;
        }
    }
    Ok(())
}

fn bounding_box(points: &[P]) -> (P, P) {
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for p in points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

pub fn remesh(m: &Mesh, target: f64, iterations: usize, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if m.triangles.is_empty() {
        return Err("面のないメッシュです。".into());
    }
    if iterations == 0 || iterations > 10 || !target.is_finite() || target < 0. {
        return Err("再メッシュの設定が範囲外です。".into());
    }
    let mut area = 0.;
    let mut total = 0.;
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let double_area = len(tri_normal(&m.vertices, *t));
        if !double_area.is_finite() || double_area <= 0. {
            return Err("退化した面を修復してから再メッシュしてください。".into());
        }
        area += 0.5 * double_area;
        for k in 0..3 {
            total += edge_len(&m.vertices, t[k], t[(k + 1) % 3]);
        }
    }
    let mean = total / (3. * m.triangles.len() as f64);
    let l = if target > 0. { target } else { mean };
    if !(l.is_finite() && l > 1e-9) {
        return Err("辺の長さを決められません。".into());
    }
    if area / (0.433 * l * l) > MAX_TRIANGLES as f64 / 2. {
        return Err("辺の長さが短すぎて面が多くなりすぎます。長くしてください。".into());
    }
    // A target edge longer than the whole input has no meaningful triangles; collapsing
    // every edge into hub vertices is the slow case, so reject the range up front.
    let (lo_box, hi_box) = bounding_box(&m.vertices);
    let diagonal = len(sub(hi_box, lo_box));
    if l > diagonal {
        return Err(
            "辺の長さが形状の大きさより大きすぎます。形状の大きさ以下にしてください。".into(),
        );
    }
    // A cell far larger than the input's own edges would put every triangle in a few
    // cells and make each projection scan them all (quadratic time).
    let grid = TriGrid::new(m, (l * 2.).min(mean * 16.), stop)?;
    let (hi, lo) = (l * 4. / 3., l * 4. / 5.);
    let mut v = m.vertices.clone();
    let mut f = m.triangles.clone();
    let mut work = 0usize;
    // IDs remain stable until final compaction. Keep previously protected
    // vertices locked even if a later local normal no longer meets the cutoff.
    let mut locked = vec![false; v.len()];
    for _ in 0..iterations {
        cancelled(stop)?;
        split_long(&mut v, &mut f, hi, stop)?;
        locked.resize(v.len(), false);
        collapse_pass(&mut v, &mut f, lo, hi, &mut work, &mut locked, stop)?;
        flip_pass(&v, &mut f, &mut locked, stop)?;
        smooth_pass(&mut v, &f, &grid, &mut locked, stop)?;
    }
    compact(&v, &f)
}
fn compact(v: &[P], f: &[Tri]) -> Result<Mesh, String> {
    let mut map = vec![u32::MAX; v.len()];
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(f.len());
    for t in f {
        let mut n = [0u32; 3];
        for (k, &i) in t.iter().enumerate() {
            let slot = map.get_mut(i as usize).ok_or("頂点番号が範囲外です。")?;
            if *slot == u32::MAX {
                *slot = vertices.len() as u32;
                vertices.push(at(v, i));
            }
            n[k] = *slot;
        }
        triangles.push(n);
    }
    Ok(Mesh {
        vertices,
        triangles,
    })
}
fn collapse_link_matches(mut left: &[u32], mut right: &[u32], opposite: [u32; 2]) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};

    let mut shared = [0; 2];
    let mut count = 0;
    while let (Some((&a, left_tail)), Some((&b, right_tail))) =
        (left.split_first(), right.split_first())
    {
        match a.cmp(&b) {
            Less => left = left_tail,
            Greater => right = right_tail,
            Equal => {
                let Some(slot) = shared.get_mut(count) else {
                    return false;
                };
                *slot = a;
                count += 1;
                // Keep membership semantics even for repeated IDs on the input mesh.
                left = left_tail;
            }
        }
    }
    count == shared.len() && opposite.iter().all(|id| shared.contains(id))
}

// Common neighbour IDs alone do not certify a simplicial link. In particular,
// collapsing a tetrahedral edge would identify the two other faces.
fn collapse_creates_duplicate_face(edges: &EdgeMap, a: u32, b: u32, c: u32, d: u32) -> bool {
    c == d
        || edges.get(&key(c, d)).is_some_and(|uses| {
            uses.iter().any(|u| u.opposite == a) && uses.iter().any(|u| u.opposite == b)
        })
}

fn collapse_pass(
    v: &mut [P],
    f: &mut Vec<Tri>,
    lo: f64,
    hi: f64,
    work: &mut usize,
    locked: &mut [bool],
    stop: Stop,
) -> Result<(), String> {
    let edges = edge_map(f, stop)?;
    let nb = neighbours(v.len(), &edges);
    for (flag, boundary) in locked.iter_mut().zip(boundary_flags(v.len(), &edges)) {
        *flag |= boundary;
    }
    lock_sharp_vertices(v, f, &edges, locked, stop)?;
    let mut vf: Vec<Vec<usize>> = vec![Vec::new(); v.len()];
    for (i, t) in f.iter().enumerate() {
        tick(i, stop)?;
        for &x in t {
            if let Some(l) = vf.get_mut(x as usize) {
                l.push(i);
            }
        }
    }
    let mut cands: Vec<(f64, u32, u32)> = Vec::new();
    for (i, (&(a, b), uses)) in edges.iter().enumerate() {
        tick(i, stop)?;
        let (ai, bi) = (a as usize, b as usize);
        if uses.len() == 2 && !locked[ai] && !locked[bi] {
            let l = edge_len(v, a, b);
            if l < lo {
                cands.push((l, a, b));
            }
        }
    }
    cands.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut touched = vec![false; v.len()];
    let mut remap: Vec<u32> = (0..v.len() as u32).collect();
    let mut dead = vec![false; f.len()];
    for (k, &(_, a, b)) in cands.iter().enumerate() {
        tick(k, stop)?;
        let (ai, bi) = (a as usize, b as usize);
        if touched[ai] || touched[bi] {
            continue;
        }
        *work += vf[ai].len() + vf[bi].len() + nb[ai].len() + nb[bi].len() + 1;
        if *work > REMESH_WORK_LIMIT {
            return Err("再メッシュの計算量が上限を超えました。辺の長さを大きくするか、面を減らしてください。".into());
        }
        let Some(uses) = edges.get(&(a, b)) else {
            continue;
        };
        let [u0, u1] = uses.as_slice() else {
            continue;
        };
        if !collapse_link_matches(&nb[ai], &nb[bi], [u0.opposite, u1.opposite])
            || collapse_creates_duplicate_face(&edges, a, b, u0.opposite, u1.opposite)
        {
            continue;
        }
        let p = mid(v[ai], v[bi]);
        let mut ok = true;
        for &face in vf[ai].iter().chain(vf[bi].iter()) {
            if face == u0.face || face == u1.face {
                continue;
            }
            let old = f[face];
            let new = old.map(|x| if x == a || x == b { u32::MAX } else { x });
            let pos = |x: u32| if x == u32::MAX { p } else { at(v, x) };
            let n_old = tri_normal(v, old);
            let n_new = cross(sub(pos(new[1]), pos(new[0])), sub(pos(new[2]), pos(new[0])));
            if dot(n_old, n_new) <= 0.25 * len(n_old) * len(n_new) || len(n_new) < 1e-12 {
                ok = false;
                break;
            }
            for j in 0..3 {
                let (x, y) = (new[j], new[(j + 1) % 3]);
                if (x == u32::MAX || y == u32::MAX) && len(sub(pos(x), pos(y))) > hi {
                    ok = false;
                }
            }
            if !ok {
                break;
            }
        }
        if !ok {
            continue;
        }
        v[bi] = p;
        remap[ai] = b;
        dead[u0.face] = true;
        dead[u1.face] = true;
        for x in [a, b] {
            touched[x as usize] = true;
            for &n in &nb[x as usize] {
                touched[n as usize] = true;
            }
        }
    }
    // The read index never precedes the write index, so compact in place
    // rather than allocating a second complete triangle array.
    let mut write = 0;
    for read in 0..f.len() {
        tick(read, stop)?;
        if !dead[read] {
            let t = f[read].map(|x| remap[x as usize]);
            f[write] = t;
            write += 1;
        }
    }
    f.truncate(write);
    Ok(())
}
fn flip_pass(v: &[P], f: &mut [Tri], locked: &mut [bool], stop: Stop) -> Result<(), String> {
    let edges = edge_map(f, stop)?;
    let boundary = boundary_flags(v.len(), &edges);
    for (flag, &boundary) in locked.iter_mut().zip(&boundary) {
        *flag |= boundary;
    }
    lock_sharp_vertices(v, f, &edges, locked, stop)?;
    let mut nb: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); v.len()];
    for &(a, b) in edges.keys() {
        nb[a as usize].insert(b);
        nb[b as usize].insert(a);
    }
    let target = |i: u32| if boundary[i as usize] { 4i64 } else { 6i64 };
    let mut used = vec![false; f.len()];
    for (k, uses) in edges.values().enumerate() {
        tick(k, stop)?;
        let [u0, u1] = uses.as_slice() else {
            continue;
        };
        if u0.from != u1.to || u0.to != u1.from || used[u0.face] || used[u1.face] {
            continue;
        }
        let (x, y, c, d) = (u0.from, u0.to, u0.opposite, u1.opposite);
        if locked[x as usize] || locked[y as usize] || c == d || nb[c as usize].contains(&d) {
            continue;
        }
        let val = |i: u32| nb[i as usize].len() as i64;
        let cost = |i: u32, delta: i64| (val(i) + delta - target(i)).pow(2);
        let before = cost(x, 0) + cost(y, 0) + cost(c, 0) + cost(d, 0);
        let after = cost(x, -1) + cost(y, -1) + cost(c, 1) + cost(d, 1);
        if after >= before {
            continue;
        }
        let (t1, t2) = ([x, d, c], [d, y, c]);
        let (o1, o2) = (tri_normal(v, f[u0.face]), tri_normal(v, f[u1.face]));
        let (n1, n2) = (tri_normal(v, t1), tri_normal(v, t2));
        let good = |n: P| len(n) > 1e-12 && dot(n, o1) > 0. && dot(n, o2) > 0.;
        if !good(n1) || !good(n2) {
            continue;
        }
        f[u0.face] = t1;
        f[u1.face] = t2;
        used[u0.face] = true;
        used[u1.face] = true;
        nb[x as usize].remove(&y);
        nb[y as usize].remove(&x);
        nb[c as usize].insert(d);
        nb[d as usize].insert(c);
    }
    Ok(())
}
fn smooth_pass(
    v: &mut [P],
    f: &[Tri],
    grid: &TriGrid,
    locked: &mut [bool],
    stop: Stop,
) -> Result<(), String> {
    let edges = edge_map(f, stop)?;
    for (flag, boundary) in locked.iter_mut().zip(boundary_flags(v.len(), &edges)) {
        *flag |= boundary;
    }
    lock_sharp_vertices(v, f, &edges, locked, stop)?;
    let nb = neighbours(v.len(), &edges);
    let normals = vertex_normals(v, f);
    let mut next = v.to_vec();
    for (i, ns) in nb.iter().enumerate() {
        tick(i, stop)?;
        if ns.is_empty() || locked[i] {
            continue;
        }
        let avg = mul(
            ns.iter().fold([0.; 3], |s, &j| add(s, at(v, j))),
            1. / ns.len() as f64,
        );
        let delta = sub(avg, v[i]);
        let n = normals[i];
        let tangent = sub(delta, mul(n, dot(delta, n)));
        let q = add(v[i], mul(tangent, 0.5));
        if q != v[i] {
            // A failed projection must not move a point off the input surface.
            next[i] = grid
                .nearest(q)
                .filter(|h| dot(h.normal, n) > 0.5)
                .map_or(v[i], |h| h.point);
        }
    }
    commit_safe_smoothing(v, f, next, stop)
}

// Simultaneous vertex proposals can invert a face even when each proposal
// would be safe on its own. Revert the vertices of unsafe faces, then recheck
// adjacent faces affected by those reversions. Keep the original mesh if the
// bounded rollback does not settle; no unvalidated proposals are committed.
fn commit_safe_smoothing(
    v: &mut [P],
    f: &[Tri],
    mut next: Vec<P>,
    stop: Stop,
) -> Result<(), String> {
    for _ in 0..8 {
        cancelled(stop)?;
        let mut changed = false;
        for (i, &t) in f.iter().enumerate() {
            tick(i, stop)?;
            let ids = t.map(|x| x as usize);
            if ids.iter().all(|&j| v[j] == next[j]) {
                continue;
            }
            let old = tri_normal(v, t);
            let new = tri_normal(&next, t);
            let (old_len, new_len) = (len(old), len(new));
            if new_len >= old_len * 1e-6 && dot(old, new) > 0.25 * old_len * new_len {
                continue;
            }
            for j in ids {
                next[j] = v[j];
            }
            changed = true;
        }
        if !changed {
            v.copy_from_slice(&next);
            return Ok(());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- hole filling

/// Cap simple planar oriented boundary loops up to the requested size.
/// Larger loops stay open. Ambiguous or degenerate caps are explicit errors.
/// This does not certify geometric intersection or decide whether an opening
/// was intentional; callers should inspect the result.
pub fn fill_holes(m: &Mesh, max_edges: usize, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !(3..=300).contains(&max_edges) {
        return Err("穴の最大辺数は 3〜300 です。".into());
    }
    let rings = crate::mesh_fabrication::boundary_loops(m, stop)?;
    let mut out = m.clone();
    for (i, mut ring) in rings.into_iter().enumerate() {
        tick(i, stop)?;
        if ring.len() > max_edges {
            continue;
        }
        ring.reverse();
        let indices: Vec<usize> = ring.into_iter().map(|v| v as usize).collect();
        let caps = crate::polygon_triangulation::triangulate_indexed(&m.vertices, &indices, stop)?;
        limits(out.vertices.len(), out.triangles.len() + caps.len())?;
        out.triangles
            .extend(caps.into_iter().map(|t| t.map(|v| v as u32)));
    }
    if out.triangles.len() != m.triangles.len() {
        let report = crate::mesh_fabrication::audit(&out, stop)?;
        if report.non_manifold_edges != 0
            || report.non_manifold_vertices != 0
            || report.orientation_conflicts != 0
            || report.duplicate_faces != 0
            || report.degenerate_faces != 0
        {
            return Err("穴埋めで不正な位相が生じました。境界を確認してください。".into());
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- offset and thickening

// The face normal is quadratic throughout a linear vertex motion. Check the
// 3D area at its projected zeroes and minimum, so rotating through an
// orthogonal normal does not count as a collapse.
pub(crate) fn check_offset_sweep(m: &Mesh, moved: &[P], stop: Stop) -> Result<(), String> {
    for (i, face) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let [a, b, c] = face.map(|v| m.vertices[v as usize]);
        let [p, q, r] = face.map(|v| moved[v as usize]);
        let (u, v) = (sub(b, a), sub(c, a));
        let (end_u, end_v) = (sub(q, p), sub(r, p));
        if face_collapses_during_offset(u, v, end_u, end_v) {
            return Err(format!(
                "面 {i} のオフセット途中に面積が消失する可能性があります。距離・厚みを小さくしてください。"
            ));
        }
    }
    Ok(())
}

fn face_collapses_during_offset(u: P, v: P, end_u: P, end_v: P) -> bool {
    let start = cross(u, v);
    let end = cross(end_u, end_v);
    let area_squared = dot(start, start);
    let end_squared = dot(end, end);
    let threshold = area_squared * 1e-20;
    if !(area_squared > 0. && area_squared.is_finite() && end_squared.is_finite())
        || end_squared <= threshold
    {
        return true;
    }

    let (du, dv) = (sub(end_u, u), sub(end_v, v));
    let linear = dot(start, add(cross(du, v), cross(u, dv))) / area_squared;
    let quadratic = dot(start, cross(du, dv)) / area_squared;
    if !(linear.is_finite() && quadratic.is_finite()) {
        return true;
    }

    let end_projection = dot(start, end) / area_squared;
    let minimum_at = -(linear / 2.) / quadratic;
    let interior_minimum = quadratic > 0. && minimum_at > 0. && minimum_at < 1.;
    if end_projection > 1e-10
        && (!interior_minimum
            || quadratic
                .mul_add(minimum_at, linear)
                .mul_add(minimum_at, 1.)
                > 1e-10)
    {
        return false;
    }

    // Scale the coefficients before solving 1 + linear*t + quadratic*t².
    // Using both forms of the roots avoids cancellation in the smaller root.
    let roots = if quadratic == 0. {
        [-1. / linear, f64::NAN]
    } else {
        let scale = linear.abs().max(quadratic.abs()).max(1.);
        let (a, b, c) = (quadratic / scale, linear / scale, 1. / scale);
        let discriminant = b.mul_add(b, -4. * a * c);
        let numerator = -0.5 * (b + discriminant.sqrt().copysign(b));
        [numerator / a, c / numerator]
    };
    [roots[0], roots[1], minimum_at].into_iter().any(|t| {
        if !(t > 0. && t < 1.) {
            return false;
        }
        let at_u = std::array::from_fn(|i| du[i].mul_add(t, u[i]));
        let at_v = std::array::from_fn(|i| dv[i].mul_add(t, v[i]));
        let normal = cross(at_u, at_v);
        dot(normal, normal) <= threshold
    })
}

pub(crate) fn check_offset_source(m: &Mesh, stop: Stop) -> Result<(), String> {
    let audit = crate::mesh_fabrication::audit(m, stop)?;
    if m.triangles.is_empty() {
        return Err("面のないメッシュです。".into());
    }
    if audit.non_manifold_edges != 0
        || audit.non_manifold_vertices != 0
        || audit.orientation_conflicts != 0
        || audit.duplicate_faces != 0
        || audit.degenerate_faces != 0
        || audit.isolated_vertices != 0
    {
        return Err("面の向き、重複面、退化面、非多様体や孤立頂点を修正してください。".into());
    }
    check_offset_contacts(m, stop)
}

fn check_offset_contacts(m: &Mesh, stop: Stop) -> Result<(), String> {
    let count = crate::mesh_geometry_checks::nonadjacent_contacts(m, stop)?;
    if count != 0 {
        return Err(format!(
            "共有頂点のない面の自己接触候補が {count} 組あります。厚みや元の形状の隙間を確認してください。"
        ));
    }
    Ok(())
}

pub(crate) fn check_closed_offset(m: &Mesh, stop: Stop) -> Result<f64, String> {
    let volume = crate::mesh_fabrication::signed_volume(m, stop)?;
    if volume == 0. {
        return Err("厚み付け後のメッシュの体積がありません。".into());
    }
    check_offset_contacts(m, stop)?;
    Ok(volume)
}

/// Move every vertex along its normal by `distance` (topology unchanged).
pub fn offset(m: &Mesh, distance: f64, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !distance.is_finite() {
        return Err("距離が無効です。".into());
    }
    if distance == 0. {
        return Ok(m.clone());
    }
    check_offset_source(m, stop)?;
    let n = vertex_normals(&m.vertices, &m.triangles);
    let vertices: Vec<P> = m
        .vertices
        .iter()
        .zip(&n)
        .map(|(p, n)| add(*p, mul(*n, distance)))
        .collect();
    check_offset_sweep(m, &vertices, stop)?;
    let out = Mesh {
        vertices,
        triangles: m.triangles.clone(),
    };
    check_offset_contacts(&out, stop)?;
    Ok(out)
}
/// Turn a surface into a solid shell. The outer skin is `outer` along the normal and the
/// inner skin `inner` (outer > inner); open edges get side walls. Closed meshes become
/// hollow shells with outward normals on the outer skin.
pub fn thicken(m: &Mesh, outer: f64, inner: f64, stop: Stop) -> Result<Mesh, String> {
    raw_check(m, stop)?;
    if !(outer.is_finite() && inner.is_finite() && outer > inner) {
        return Err("厚みの設定が無効です。".into());
    }
    check_offset_source(m, stop)?;
    let nv = m.vertices.len();
    let edges = edge_map(&m.triangles, stop)?;
    let open: Vec<&EdgeUse> = edges
        .values()
        .filter_map(|u| match u.as_slice() {
            [one] => Some(one),
            _ => None,
        })
        .collect();
    limits(nv * 2, m.triangles.len() * 2 + open.len() * 2)?;
    let n = vertex_normals(&m.vertices, &m.triangles);
    let mut vertices = Vec::with_capacity(nv * 2);
    vertices.extend(
        m.vertices
            .iter()
            .zip(&n)
            .map(|(p, n)| add(*p, mul(*n, outer))),
    );
    vertices.extend(
        m.vertices
            .iter()
            .zip(&n)
            .map(|(p, n)| add(*p, mul(*n, inner))),
    );
    check_offset_sweep(m, &vertices[..nv], stop)?;
    check_offset_sweep(m, &vertices[nv..], stop)?;
    let off = nv as u32;
    let mut triangles = m.triangles.clone();
    triangles.extend(
        m.triangles
            .iter()
            .map(|t| [t[0] + off, t[2] + off, t[1] + off]),
    );
    for u in open {
        let (a, b) = (u.from, u.to);
        triangles.push([b, a, a + off]);
        triangles.push([b, a + off, b + off]);
    }
    let out = Mesh {
        vertices,
        triangles,
    };
    if check_closed_offset(&out, stop)? < 0. {
        return Err("厚み付け後の面の向きが反転しています。".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn grid(n: usize, s: f64) -> Mesh {
        let w = (n + 1) as u32;
        let mut vertices = Vec::new();
        for j in 0..=n {
            for i in 0..=n {
                vertices.push([i as f64 * s, j as f64 * s, 0.]);
            }
        }
        let mut triangles = Vec::new();
        for j in 0..n as u32 {
            for i in 0..n as u32 {
                let a = j * w + i;
                triangles.push([a, a + 1, a + w + 1]);
                triangles.push([a, a + w + 1, a + w]);
            }
        }
        Mesh {
            vertices,
            triangles,
        }
    }
    fn area(m: &Mesh) -> f64 {
        m.triangles
            .iter()
            .map(|t| 0.5 * len(tri_normal(&m.vertices, *t)))
            .sum()
    }
    fn no_degenerate(m: &Mesh) -> bool {
        m.triangles
            .iter()
            .all(|t| len(tri_normal(&m.vertices, *t)) > 1e-12)
    }
    const GO: &dyn Fn() -> bool = &|| false;

    #[test]
    fn loop_quadruples_faces_and_keeps_flat_shape_flat() {
        let g = grid(4, 1.);
        let l = loop_subdivide(&g, 1, GO).unwrap();
        assert_eq!(l.triangles.len(), 128);
        assert_eq!(l.vertices.len(), 25 + 56);
        assert!(l.vertices.iter().all(|p| p[2].abs() < 1e-12));
        // Boundary corners are pulled in a little by the boundary mask.
        assert!(area(&l) < 16. && area(&l) > 14.);
        assert!(no_degenerate(&l));
        assert!(loop_subdivide(&g, 0, GO).is_err());
        assert!(loop_subdivide(&g, 5, GO).is_err());
    }
    #[test]
    fn loop_shrinks_a_closed_tetrahedron_smoothly() {
        let t = Mesh {
            vertices: vec![[1., 1., 1.], [-1., -1., 1.], [-1., 1., -1.], [1., -1., -1.]],
            triangles: vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]],
        };
        let l = loop_subdivide(&t, 2, GO).unwrap();
        assert_eq!(l.triangles.len(), 64);
        assert!(no_degenerate(&l));
        assert!(l.vertices.iter().all(|p| len(*p) < 1.75));
    }
    #[test]
    fn splitting_keeps_the_area() {
        let g = grid(4, 1.);
        let c = split_centroid(&g, 1, GO).unwrap();
        assert_eq!(c.triangles.len(), 96);
        assert!((area(&c) - 16.).abs() < 1e-9);
        let s = split_long_edges(&g, 0.8, GO).unwrap();
        assert!((area(&s) - 16.).abs() < 1e-9);
        assert!(no_degenerate(&s));
        for t in &s.triangles {
            for k in 0..3 {
                assert!(edge_len(&s.vertices, t[k], t[(k + 1) % 3]) <= 0.8 + 1e-9);
            }
        }
        assert!(split_long_edges(&g, 0., GO).is_err());
    }
    #[test]
    fn taubin_keeps_a_flat_sheet_and_its_boundary() {
        let mut g = grid(6, 1.);
        g.vertices[24][2] = 0.5;
        let t = taubin(&g, 20, 0.5, true, GO).unwrap();
        assert!(t.vertices[24][2].abs() < 0.5);
        assert_eq!(t.vertices[0], g.vertices[0]);
        assert_eq!(t.vertices[6], g.vertices[6]);
        assert!(taubin(&g, 0, 0.5, true, GO).is_err());
    }
    // Frozen pre-optimization loop: compare exact floating-point output, not a
    // loose geometric tolerance that could hide a change in summation order.
    fn taubin_reference(m: &Mesh, iterations: usize, strength: f64, fix_boundary: bool) -> Mesh {
        let edges = edge_map(&m.triangles, GO).unwrap();
        let nb = neighbours(m.vertices.len(), &edges);
        let fixed = if fix_boundary {
            boundary_flags(m.vertices.len(), &edges)
        } else {
            vec![false; m.vertices.len()]
        };
        let mut v = m.vertices.clone();
        for _ in 0..iterations {
            for factor in [strength, 1. / (0.1 - 1. / strength)] {
                let mut next = v.clone();
                for (i, ns) in nb.iter().enumerate() {
                    if ns.is_empty() || fixed[i] {
                        continue;
                    }
                    let avg = mul(
                        ns.iter().fold([0.; 3], |s, &j| add(s, at(&v, j))),
                        1. / ns.len() as f64,
                    );
                    next[i] = add(v[i], mul(sub(avg, v[i]), factor));
                }
                v = next;
            }
        }
        Mesh {
            vertices: v,
            triangles: m.triangles.clone(),
        }
    }

    #[test]
    fn taubin_reused_buffers_match_reference_bits() {
        let mut g = grid(8, 1.);
        g.vertices[0][2] = -0.0;
        g.vertices[40][2] = 0.75;
        g.vertices.push([17., -0.0, 3.]);
        for fix_boundary in [false, true] {
            for iterations in [1, 2, 20, 200] {
                for strength in [0.01, 0.5, 0.95] {
                    let expected = taubin_reference(&g, iterations, strength, fix_boundary);
                    let actual = taubin(&g, iterations, strength, fix_boundary, GO).unwrap();
                    assert_eq!(actual.triangles, expected.triangles);
                    assert_eq!(actual.vertices.len(), expected.vertices.len());
                    for (a, b) in actual.vertices.iter().zip(&expected.vertices) {
                        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
                    }
                }
            }
        }
    }

    #[test]
    fn taubin_cancels_during_smoothing() {
        use std::cell::Cell;
        let g = grid(8, 1.);
        let calls = Cell::new(0usize);
        // raw_check: 2 calls; edge_map: 1 call; each smoothing pass: 2.
        let result = taubin(&g, 20, 0.5, true, &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 6
        });
        assert!(result.is_err());
        assert_eq!(calls.get(), 6);
    }

    #[test]
    fn fill_holes_restores_a_missing_triangle_and_ear_clips_a_ring() {
        let g = grid(4, 1.);
        let mut h = g.clone();
        // Face 10 is fully interior; face 5 touches the outside at vertex 2.
        assert_eq!(h.triangles.remove(10), [6, 7, 12]);
        let rings = crate::mesh_fabrication::boundary_loops(&h, GO).unwrap();
        assert_eq!(rings.iter().map(Vec::len).collect::<Vec<_>>(), vec![16, 3]);
        let f = fill_holes(&h, 10, GO).unwrap();
        assert_eq!(f.triangles.len(), g.triangles.len());
        assert!((area(&f) - 16.).abs() < 1e-9);
        let report = crate::mesh_fabrication::audit(&f, GO).unwrap();
        assert_eq!(report.boundary_edges, 16);
        assert_eq!(report.non_manifold_vertices, 0);
        assert_eq!(report.orientation_conflicts, 0);
        // A bigger hole: remove every face touching the centre vertex (12).
        let mut big = g.clone();
        big.triangles.retain(|t| !t.contains(&12));
        let removed = g.triangles.len() - big.triangles.len();
        let filled = fill_holes(&big, 10, GO).unwrap();
        assert_eq!(filled.triangles.len(), big.triangles.len() + removed - 2);
        assert!(no_degenerate(&filled));
        // Holes above the size limit stay open.
        assert_eq!(
            fill_holes(&big, 3, GO).unwrap().triangles.len(),
            big.triangles.len()
        );
    }
    #[test]
    fn fill_holes_rejects_a_hole_touching_the_outer_boundary() {
        let mut h = grid(4, 1.);
        assert_eq!(h.triangles.remove(5), [2, 8, 7]);
        let report = crate::mesh_fabrication::audit(&h, GO).unwrap();
        assert_eq!(report.non_manifold_vertices, 1);
        assert!(crate::mesh_fabrication::boundary_loops(&h, GO).is_err());
        assert!(fill_holes(&h, 10, GO).is_err());
    }

    #[test]
    fn thicken_builds_walls_and_offset_moves_along_normals() {
        let g = grid(4, 1.);
        let t = thicken(&g, 0.5, -0.5, GO).unwrap();
        assert_eq!(t.vertices.len(), 50);
        assert_eq!(t.triangles.len(), 64 + 32);
        assert!(no_degenerate(&t));
        let o = offset(&g, 2., GO).unwrap();
        assert!(o.vertices.iter().all(|p| (p[2].abs() - 2.).abs() < 1e-9));
        assert!(thicken(&g, 0., 0., GO).is_err());
    }
    #[test]
    fn offsets_reject_a_face_collapsing_mid_sweep() {
        let tetrahedron = Mesh {
            vertices: vec![[1., 1., 1.], [-1., -1., 1.], [-1., 1., -1.], [1., -1., -1.]],
            triangles: vec![[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]],
        };
        let radial_distance = 3.0_f64.sqrt();
        let through_centre = -2. * radial_distance;
        let small = -0.25 * radial_distance;
        assert!(offset(&tetrahedron, small, GO).is_ok());
        assert!(thicken(&tetrahedron, 0., small, GO).is_ok());
        assert!(
            offset(&tetrahedron, through_centre, GO)
                .unwrap_err()
                .contains("面積が消失")
        );
        assert!(
            thicken(&tetrahedron, 0., through_centre, GO)
                .unwrap_err()
                .contains("面積が消失")
        );
    }

    #[test]
    fn a_face_can_rotate_without_collapsing() {
        assert!(!face_collapses_during_offset(
            [1., 0., 0.],
            [0., 1., 0.],
            [1., 0., 0.],
            [0., -1., 1.],
        ));
    }

    #[test]
    fn thickening_rejects_contact_between_separate_sheets() {
        let mut mesh = grid(1, 10.);
        let other_vertex = mesh.vertices.len() as u32;
        let upper = mesh
            .vertices
            .iter()
            .map(|p| [p[0], p[1], p[2] + 1.])
            .collect::<Vec<_>>();
        let triangles: Vec<_> = mesh
            .triangles
            .iter()
            .map(|t| t.map(|v| v + other_vertex))
            .collect();
        mesh.vertices.extend(upper);
        mesh.triangles.extend(triangles);

        let safe = thicken(&mesh, 0.4, -0.4, GO).unwrap();
        assert!((crate::mesh_fabrication::signed_volume(&safe, GO).unwrap() - 160.).abs() < 1e-9);
        assert!(
            thicken(&mesh, 0.6, -0.6, GO)
                .unwrap_err()
                .contains("自己接触")
        );
    }

    #[test]
    fn legacy_shell_accepts_a_tilted_sheet_thinner_than_its_wall() {
        let mut sheet = grid(1, 10.);
        for p in &mut sheet.vertices {
            p[2] = p[0] * 0.01;
        }
        let shell = crate::gh_nodes::shell(&sheet, 1., GO).unwrap();
        let volume = crate::mesh_fabrication::signed_volume(&shell, GO).unwrap();
        assert!((volume - 100. * 1.0001_f64.sqrt()).abs() < 1e-8);
    }

    #[test]
    fn collapse_link_uses_ordered_neighbours_and_rejects_a_third_common_vertex() {
        let edges = edge_map(&[[0, 1, 4], [1, 0, 3], [0, 2, 5]], GO).unwrap();
        let nb = neighbours(6, &edges);
        assert_eq!(nb[0], [1, 2, 3, 4, 5]);
        assert_eq!(nb[1], [0, 3, 4]);
        assert!(collapse_link_matches(&nb[0], &nb[1], [4, 3]));
        assert!(!collapse_link_matches(&nb[0], &nb[1], [4, 2]));

        let left: Vec<_> = (0..8192).step_by(2).collect();
        let mut right: Vec<_> = (1..8192).step_by(2).chain([2, 4096]).collect();
        right.sort_unstable();
        assert!(collapse_link_matches(&left, &right, [2, 4096]));
        right.insert(3, 4);
        assert!(!collapse_link_matches(&left, &right, [2, 4096]));
        assert!(!collapse_link_matches(&[2, 2], &[2], [2, 3]));
    }

    #[test]
    fn remesh_does_not_collapse_a_tetrahedral_link() {
        let f = [[0, 1, 2], [1, 0, 3], [0, 2, 3], [1, 3, 2]];
        let edges = edge_map(&f, GO).unwrap();
        let nb = neighbours(4, &edges);
        assert!(collapse_link_matches(&nb[0], &nb[1], [2, 3]));
        assert!(collapse_creates_duplicate_face(&edges, 0, 1, 2, 3));
        let open = edge_map(&f[..3], GO).unwrap();
        assert!(!collapse_creates_duplicate_face(&open, 0, 1, 2, 3));
    }

    #[test]
    fn remesh_smoothing_rolls_back_inverted_proposals() {
        let mut v = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let original = v.clone();
        let mut proposed = v.clone();
        proposed[2] = [0., -1., 0.];
        commit_safe_smoothing(&mut v, &[[0, 1, 2]], proposed, GO).unwrap();
        assert_eq!(v, original);
        let mut proposed = v.clone();
        proposed[2] = [0., 2., 0.];
        commit_safe_smoothing(&mut v, &[[0, 1, 2]], proposed, GO).unwrap();
        assert_eq!(v[2], [0., 2., 0.]);
    }

    #[test]
    fn remesh_locks_right_angle_crease_and_boundary() {
        let mut panel = grid(8, 1.);
        for p in &mut panel.vertices {
            if p[0] > 4. {
                p[2] = p[0] - 4.;
                p[0] = 4.;
            }
        }
        let crease: Vec<_> = panel
            .vertices
            .iter()
            .copied()
            .filter(|p| p[0] == 4. && p[2] == 0.)
            .collect();
        let r = remesh(&panel, 1.5, 3, GO).unwrap();
        assert!(no_degenerate(&r));
        for p in crease {
            assert!(r.vertices.contains(&p), "missing crease vertex {p:?}");
        }
        let edges = edge_map(&r.triangles, GO).unwrap();
        for y in 0..8 {
            let a = [4., f64::from(y), 0.];
            let b = [4., f64::from(y + 1), 0.];
            assert!(edges.iter().any(|(&(i, j), uses)| {
                let (p, q) = (at(&r.vertices, i), at(&r.vertices, j));
                uses.len() == 2 && ((p == a && q == b) || (p == b && q == a))
            }));
        }
    }

    #[test]
    fn remesh_rejects_collinear_and_repeated_index_faces() {
        let mut m = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        assert!(remesh(&m, 1., 1, GO).is_err());
        m.triangles[0] = [0, 1, 1];
        assert!(remesh(&m, 1., 1, GO).is_err());
    }

    #[test]
    fn remesh_preserves_closed_calibration_plate() {
        // 20 x 20 x 2 mm, eight corners and outward-oriented faces.
        let plate = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [20., 0., 0.],
                [20., 20., 0.],
                [0., 20., 0.],
                [0., 0., 2.],
                [20., 0., 2.],
                [20., 20., 2.],
                [0., 20., 2.],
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
        };
        let r = remesh(&plate, 4., 2, GO).unwrap();
        assert!(r.triangles.len() > plate.triangles.len());
        assert!(
            crate::mesh_fabrication::audit(&r, GO)
                .unwrap()
                .closed_oriented()
        );
        let volume = crate::mesh_fabrication::signed_volume(&r, GO).unwrap();
        assert!((volume - 800.).abs() < 1e-5, "volume={volume}");
        assert!(plate.vertices.iter().all(|p| r.vertices.contains(p)));
        assert!(r.vertices.iter().all(|p| {
            (-1e-9..=20. + 1e-9).contains(&p[0])
                && (-1e-9..=20. + 1e-9).contains(&p[1])
                && (-1e-9..=2. + 1e-9).contains(&p[2])
        }));
    }

    #[test]
    fn remesh_keeps_a_flat_sheet_flat_and_its_area() {
        let g = grid(8, 1.);
        let r = remesh(&g, 1.5, 3, GO).unwrap();
        assert!(no_degenerate(&r));
        assert!((area(&r) - 64.).abs() < 0.64);
        assert!(r.vertices.iter().all(|p| p[2].abs() < 1e-6));
        assert!(remesh(&g, -1., 3, GO).is_err());
    }
    #[test]
    fn cancel_and_hostile_input_return_errors() {
        let g = grid(4, 1.);
        assert!(loop_subdivide(&g, 1, &|| true).is_err());
        let bad = Mesh {
            vertices: vec![[0.; 3], [1., 0., 0.]],
            triangles: vec![[0, 1, 9]],
        };
        assert!(loop_subdivide(&bad, 1, GO).is_err());
        assert!(remesh(&bad, 1., 1, GO).is_err());
        assert!(fill_holes(&bad, 10, GO).is_err());
    }
}
