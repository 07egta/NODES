//! Faces the structured grid cannot take (planar faces, trimmed faces, holes): a constrained
//! Delaunay triangulation of the boundary loops in (u, v) scaled by the surface's mean metric,
//! seeded with an equilateral lattice, refined wherever a triangle sags more than the
//! tolerance from the surface, has a side longer than the target or bends more than
//! the facet angle, then Ruppert refinement for shape. Constraint edges are never split, so the
//! boundary stays exactly the shared edge nodes.

use std::collections::HashMap;

use solidcraft_geom::Vec3;

use super::size::Turn;
use spade::handles::FixedVertexHandle;
use spade::{AngleLimit, ConstrainedDelaunayTriangulation, Point2, RefinementParameters, Triangulation};

type Cdt = ConstrainedDelaunayTriangulation<Point2<f64>>;

/// Smallest angle Ruppert refinement aims for.
const MIN_ANGLE_DEG: f64 = 25.0;
/// A side is split once it is this many times the target length (the lattice's own sides,
/// exactly the target, and the slightly longer ones where it meets the boundary, stay whole).
const LONG: f64 = 1.5;
/// Seeds closer than this fraction of the side length to the boundary are left out (the
/// boundary nodes are already there; a seed beside them makes a sliver).
const CLEARANCE: f64 = 0.5;

/// Rounds of sag refinement.
const SAG_ROUNDS: usize = 16;

/// The surface, for refining where the triangles leave it.
pub(crate) struct Sag<'a> {
    /// Point and unit normal (when not degenerate) at (u, v).
    pub eval: &'a dyn Fn(f64, f64) -> Option<(Vec3, Option<Vec3>)>,
    pub tol: f64,
    /// Longest triangle side (mm).
    pub h: f64,
    /// The facet angle, if any: corner normals turning more get a point in the middle.
    pub turn: Option<Turn>,
    /// Scale of u and v in the triangulation (the surface's mean |S_u|, |S_v|).
    pub scale: [f64; 2],
}

/// How to fill the inside of the loops.
pub(crate) struct Fill<'a> {
    /// Interior points (already inside the loops).
    pub seeds: &'a [[f64; 2]],
    /// Refinement, adding at most this many points in all.
    pub refine: Option<(Sag<'a>, usize)>,
    /// Ruppert refinement for shape after it. Shape matters for shading only where the normal
    /// varies: a plane is shaded the same by any triangles, so planar faces skip it (around many
    /// small holes it grades out from each rim and multiplies the triangles).
    pub shape: bool,
    /// A side crossing one already kept is left out instead of refusing the loops (the last
    /// resort for a boundary that crosses itself, see `fallback`).
    pub lenient: bool,
}

/// Boundaries with more nodes than this are inserted in a biased randomized order. Inserting
/// nodes one after another along the loop is quadratic when the loop is a long, nearly
/// straight sliver (each insertion flips edges back along the whole chain): a 27 m sliver of a
/// face with 20 000 nodes took 7 s per triangulation. Smaller boundaries keep loop order, so
/// their triangles are exactly what they were.
const SPREAD_BOUNDARY: usize = 1024;

/// The order to insert `n` boundary nodes in. Up to [`SPREAD_BOUNDARY`] nodes: loop order.
/// Beyond it: a biased randomized insertion order (Amenta, Choi & Rote 2003) — each node gets a
/// round from a fixed pseudo-random sequence (round k holds about half the nodes of round
/// k + 1), rounds go from the sparsest, and nodes keep loop order within a round so each
/// insertion starts its search beside the previous one. Randomized insertion bounds the
/// expected edge flips to O(n) whatever the shape; deterministic, so a face always meshes the
/// same way.
fn insertion_order(n: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    if n > SPREAD_BOUNDARY {
        let mut x = 0x9E37_79B9_7F4A_7C15_u64;
        let round: Vec<u32> = (0..n)
            .map(|_| {
                // xorshift64
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x.trailing_zeros()
            })
            .collect();
        order.sort_by_key(|&i| std::cmp::Reverse(round[i]));
    }
    order
}

/// Triangulate the region bounded by `loops` (ranges of `boundary`, each closed). Boundary
/// vertices keep their indices; added points follow. Triangles are counter-clockwise in
/// (u, v). `None` when a loop cannot be kept as constraints (it crosses itself or another).
pub(crate) fn triangulate(boundary: &[[f64; 2]], loops: &[std::ops::Range<usize>], fill: Fill) -> Option<(Vec<[f64; 2]>, Vec<[u32; 3]>)> {
    if boundary.iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    let scale = match &fill.refine {
        Some((sag, _)) if sag.scale.iter().all(|k| k.is_finite() && *k > 0.0) => sag.scale,
        _ => [1.0, 1.0],
    };
    // spade refuses coordinates below about 1e-43 in magnitude (other than zero), which
    // projection leaves where a parameter is zero in exact arithmetic.
    let to = |p: &[f64; 2]| spade::mitigate_underflow(Point2::new(p[0] * scale[0], p[1] * scale[1]));
    let from = |p: Point2<f64>| [p.x / scale[0], p.y / scale[1]];
    let mut cdt = Cdt::new();
    // Each insertion starts its search at the vertex inserted before it.
    let mut handles: Vec<Option<FixedVertexHandle>> = vec![None; boundary.len()];
    for i in insertion_order(boundary.len()) {
        *handles.get_mut(i)? = Some(cdt.insert(to(boundary.get(i)?)).ok()?);
    }
    let handles: Vec<FixedVertexHandle> = handles.into_iter().collect::<Option<_>>()?;
    for r in loops {
        let n = r.len();
        for k in 0..n {
            let (a, b) = (*handles.get(r.start + k)?, *handles.get(r.start + (k + 1) % n)?);
            if a == b || cdt.exists_constraint(a, b) {
                continue;
            }
            if !cdt.can_add_constraint(a, b) {
                if fill.lenient {
                    continue;
                }
                return None;
            }
            cdt.add_constraint(a, b);
        }
    }
    let mut index: HashMap<FixedVertexHandle, u32> = HashMap::new();
    for (i, h) in handles.iter().enumerate() {
        index.entry(*h).or_insert(u32::try_from(i).ok()?);
    }
    let constraints = cdt.num_constraints();
    for s in fill.seeds {
        if s.iter().all(|x| x.is_finite()) {
            // Edge samples are owned by both adjacent faces. A seed landing
            // directly on a constraint must not introduce a face-local split.
            let _ = insert_off_boundary(&mut cdt, to(s));
        }
    }
    if cdt.num_constraints() != constraints {
        return None;
    }
    if let Some((sag, budget)) = &fill.refine {
        let added = refine_sag(&mut cdt, sag, *budget, &from);
        if fill.shape {
            let params = RefinementParameters::<f64>::new()
                .keep_constraint_edges()
                .exclude_outer_faces(true)
                .with_angle_limit(AngleLimit::from_deg(MIN_ANGLE_DEG))
                .with_max_additional_vertices(budget.saturating_sub(added));
            let before = cdt.num_vertices();
            cdt.refine(params);
            let shaped = cdt.num_vertices().saturating_sub(before);
            // Shaping flips sides and adds points of its own; the triangles it leaves may
            // sag again (a long strip round a cylinder), so the sag is checked once more.
            if shaped > 0 {
                refine_sag(&mut cdt, sag, budget.saturating_sub(added + shaped), &from);
            }
        }
        // A split constraint would put a point on the boundary the neighbour does not have.
        if cdt.num_constraints() != constraints {
            return None;
        }
    }
    let mut uv: Vec<[f64; 2]> = boundary.to_vec();
    let mut tris = Vec::new();
    let region = region(&cdt);
    for face in cdt.inner_faces() {
        if !region.get(face.index()).copied().unwrap_or(false) {
            continue;
        }
        let vs = face.vertices();
        let mut t = [0u32; 3];
        for (slot, v) in t.iter_mut().zip(vs) {
            *slot = match index.get(&v.fix()) {
                Some(&i) => i,
                None => {
                    let i = u32::try_from(uv.len()).ok()?;
                    uv.push(from(v.position()));
                    index.insert(v.fix(), i);
                    i
                }
            };
        }
        tris.push(t);
    }
    let extra = uv.split_off(boundary.len());
    Some((extra, tris))
}

/// The band between a face's boundary `loops` (ranges of the first `n` points of `points`) and
/// the staircase around a block of grid cells inside it (`stairs`, sides between grid points
/// of `points`): a constrained Delaunay triangulation of both with no point added, keeping the
/// faces inside the boundary and outside the block (an odd number of constraints from the
/// outside). Distances in the metric `scale`. Triangles counter-clockwise in (u, v), indices
/// into `points`; `None` when a constraint cannot be kept (the staircase meets the boundary).
pub(crate) fn band(points: &[[f64; 2]], n: usize, loops: &[std::ops::Range<usize>], stairs: &[(u32, u32)], scale: [f64; 2]) -> Option<Vec<[u32; 3]>> {
    let to = |p: &[f64; 2]| spade::mitigate_underflow(Point2::new(p[0] * scale[0], p[1] * scale[1]));
    let mut cdt = Cdt::new();
    let mut index: HashMap<FixedVertexHandle, u32> = HashMap::new();
    let mut handle: HashMap<u32, FixedVertexHandle> = HashMap::new();
    let mut add = |cdt: &mut Cdt, i: u32| -> Option<FixedVertexHandle> {
        if let Some(h) = handle.get(&i) {
            return Some(*h);
        }
        let p = points.get(i as usize)?;
        if !p.iter().all(|x| x.is_finite()) {
            return None;
        }
        let h = cdt.insert(to(p)).ok()?;
        // Two points at one place (pole copies) share a vertex: the first index names it.
        index.entry(h).or_insert(i);
        handle.insert(i, h);
        Some(h)
    };
    let mut sides: Vec<(FixedVertexHandle, FixedVertexHandle)> = Vec::new();
    for r in loops {
        let len = r.len();
        for k in 0..len {
            let (a, b) = (u32::try_from(r.start + k).ok()?, u32::try_from(r.start + (k + 1) % len).ok()?);
            if (a as usize) >= n || (b as usize) >= n {
                return None;
            }
            sides.push((add(&mut cdt, a)?, add(&mut cdt, b)?));
        }
    }
    for &(a, b) in stairs {
        sides.push((add(&mut cdt, a)?, add(&mut cdt, b)?));
    }
    for (a, b) in sides {
        if a == b || cdt.exists_constraint(a, b) {
            continue;
        }
        if !cdt.can_add_constraint(a, b) {
            return None;
        }
        cdt.add_constraint(a, b);
    }
    let region = region(&cdt);
    let mut tris = Vec::new();
    for face in cdt.inner_faces() {
        if !region.get(face.index()).copied().unwrap_or(false) {
            continue;
        }
        let mut t = [0u32; 3];
        for (slot, v) in t.iter_mut().zip(face.vertices()) {
            *slot = *index.get(&v.fix())?;
        }
        tris.push(t);
    }
    Some(tris)
}

/// Insert interior samples where a triangle exceeds its chord or normal-turn criterion, and
/// under the middle of every non-constraint side that sags more than the tolerance or is
/// longer than [`LONG`] times `h`, until none does or `budget` points were added. Returns the points added.
fn refine_sag(cdt: &mut Cdt, sag: &Sag, budget: usize, from: &dyn Fn(Point2<f64>) -> [f64; 2]) -> usize {
    let mut added = 0;
    // Edge indices are stable while scanning a round, not across CDT insertions.
    let mut edge_off = Vec::new();
    let mut cache: HashMap<FixedVertexHandle, Option<(Vec3, Option<Vec3>)>> = HashMap::new();
    // The widest turn between two corner normals.
    let spread = |n: [Option<Vec3>; 3]| match n {
        [Some(a), Some(b), Some(c)] => [(a, b), (b, c), (c, a)].iter().map(|(x, y)| x.dot(*y).clamp(-1.0, 1.0).acos()).fold(0.0, f64::max),
        _ => 0.0,
    };
    for _ in 0..SAG_ROUNDS {
        if added >= budget {
            break;
        }
        edge_off.clear();
        edge_off.resize(cdt.num_undirected_edges(), None);
        let mut todo: Vec<Point2<f64>> = Vec::new();
        let mut at = |h: FixedVertexHandle, p: Point2<f64>| {
            *cache.entry(h).or_insert_with(|| {
                let q = from(p);
                (sag.eval)(q[0], q[1])
            })
        };
        let region = region(cdt);
        for face in cdt.inner_faces() {
            if !region.get(face.index()).copied().unwrap_or(false) {
                continue;
            }
            let vs = face.vertices();
            let ps = vs.map(|v| v.position());
            let c = Point2::new((ps[0].x + ps[1].x + ps[2].x) / 3.0, (ps[0].y + ps[1].y + ps[2].y) / 3.0);
            let (Some((a, na)), Some((b, nb)), Some((d, nd))) = (at(vs[0].fix(), ps[0]), at(vs[1].fix(), ps[1]), at(vs[2].fix(), ps[2])) else {
                continue;
            };
            // How far the surface lies from the triangle at `q`.
            let gap = |q: Point2<f64>, chord: Vec3| {
                let uv = from(q);
                (sag.eval)(uv[0], uv[1]).map_or(0.0, |(s, _)| s.dist(chord))
            };
            let off = |q: Point2<f64>, chord: Vec3| gap(q, chord) > sag.tol;
            let middle = gap(c, (a + b + d) * (1.0 / 3.0));
            if middle > sag.tol || sag.turn.is_some_and(|t| middle > t.floor && t.exceeds(spread([na, nb, nd]), middle)) {
                todo.push(c);
                continue;
            }
            // The centroid and side midpoints can all miss an asymmetric bulge or
            // inflection. Probe towards each vertex, strictly inside the triangle, so
            // a trim constraint never needs splitting. Reuse the corner evaluations.
            let points = [a, b, d];
            let normals = [na, nb, nd];
            let mut interior = None;
            for i in 0..3 {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                let q = Point2::new(
                    ps[i].x + 0.2 * (ps[j].x - ps[i].x) + 0.2 * (ps[k].x - ps[i].x),
                    ps[i].y + 0.2 * (ps[j].y - ps[i].y) + 0.2 * (ps[k].y - ps[i].y),
                );
                let uv = from(q);
                let Some((p, n)) = (sag.eval)(uv[0], uv[1]) else { continue };
                let chord = points[i] + (points[j] - points[i]) * 0.2 + (points[k] - points[i]) * 0.2;
                let gap = p.dist(chord);
                let turns = || {
                    sag.turn.is_some_and(|t| {
                        gap > t.floor && n.is_some_and(|n| normals.iter().flatten().any(|m| t.exceeds(n.dot(*m).clamp(-1.0, 1.0).acos(), gap)))
                    })
                };
                if gap > sag.tol || turns() {
                    interior = Some(q);
                    break;
                }
            }
            if let Some(q) = interior {
                todo.push(q);
                continue;
            }
            for (e, (pa, pb)) in face.adjacent_edges().into_iter().zip([(a, b), (b, d), (d, a)]) {
                if e.is_constraint_edge() {
                    continue;
                }
                let [p, q] = e.positions();
                let m = Point2::new(0.5 * (p.x + q.x), 0.5 * (p.y + q.y));
                // Both incident faces have the same chord and midpoint. Cache only the
                // sag predicate; retain the existing length test and insertion order.
                if pa.dist(pb) > LONG * sag.h || *edge_off[e.fix().as_undirected().index()].get_or_insert_with(|| off(m, (pa + pb) * 0.5)) {
                    todo.push(m);
                }
            }
        }
        if todo.is_empty() {
            break;
        }
        todo.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        todo.dedup();
        let before = added;
        for p in todo {
            if added >= budget {
                return added;
            }
            if insert_off_boundary(cdt, p) {
                added += 1;
            }
        }
        if added == before {
            break;
        }
    }
    added
}

/// Insert `p` unless it lies exactly on a side of the boundary (the middle of a sliver along
/// it, at a cone's apex): that would split the side, while the face's boundary nodes are shared
/// with its neighbours, which would not have the new one, and the face lost its plan.
fn insert_off_boundary(cdt: &mut Cdt, p: Point2<f64>) -> bool {
    let p = spade::mitigate_underflow(p);
    if !(p.x.is_finite() && p.y.is_finite()) {
        return false;
    }
    if let spade::PositionInTriangulation::OnEdge(e) = cdt.locate(p)
        && cdt.is_constraint_edge(e.as_undirected())
    {
        return false;
    }
    let before = cdt.num_vertices();
    cdt.insert(p).is_ok() && cdt.num_vertices() > before
}

/// Per face (by index): inside the region the constraint loops bound. A flood fill from the
/// outer face that flips parity each time it crosses a constraint edge (holes are out), linear
/// in the number of triangles.
fn region(cdt: &Cdt) -> Vec<bool> {
    use spade::handles::{FixedFaceHandle, InnerTag};
    let mut parity: Vec<Option<bool>> = vec![None; cdt.num_all_faces()];
    let mut todo: Vec<(FixedFaceHandle<InnerTag>, bool)> = Vec::new();
    for e in cdt.convex_hull() {
        // Hull edges have the outer face on one side; the other side is an inner face.
        for side in [e, e.rev()] {
            if let Some(inner) = side.face().as_inner() {
                todo.push((inner.fix(), e.is_constraint_edge()));
            }
        }
    }
    while let Some((h, odd)) = todo.pop() {
        match parity.get_mut(h.index()) {
            Some(slot @ None) => *slot = Some(odd),
            _ => continue,
        }
        for e in cdt.face(h).adjacent_edges() {
            if let Some(next) = e.rev().face().as_inner() {
                todo.push((next.fix(), odd ^ e.is_constraint_edge()));
            }
        }
    }
    parity.into_iter().map(|p| p.unwrap_or(false)).collect()
}

/// Seeds for a face: an equilateral (hexagonal) lattice over the parameter box `bbox` with
/// side `step` in each parameter (rows `step[1]·√3/2` apart, every other row shifted half a
/// step), keeping the points inside the region bounded by the loops (even–odd, so holes are
/// out) and at least [`CLEARANCE`] of a side from the boundary in the metric `scale`.
pub(crate) fn lattice(bbox: [(f64, f64); 2], step: [f64; 2], polys: &[&[[f64; 2]]], scale: [f64; 2]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    if !step.iter().all(|s| s.is_finite() && *s > 0.0) || !bbox.iter().all(|(a, b)| a.is_finite() && b.is_finite() && b > a) {
        return out;
    }
    let row = step[1] * 3f64.sqrt() * 0.5;
    let (rows, cols) = (((bbox[1].1 - bbox[1].0) / row).ceil(), ((bbox[0].1 - bbox[0].0) / step[0]).ceil());
    if !(rows * cols <= MAX_SEEDS as f64) {
        return out;
    }
    let near = Clearance::new(polys, scale, CLEARANCE * step[0] * scale[0]);
    let mut xs: Vec<f64> = Vec::new();
    for j in 1..rows as usize {
        let v = bbox[1].0 + row * j as f64;
        xs.clear();
        for poly in polys {
            let n = poly.len();
            for k in 0..n {
                let (Some(a), Some(b)) = (poly.get(k), poly.get((k + 1) % n)) else { continue };
                if (a[1] > v) != (b[1] > v) {
                    xs.push(a[0] + (v - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        let shift = if j % 2 == 1 { 0.5 * step[0] } else { 0.0 };
        for i in 0..=cols as usize {
            let u = bbox[0].0 + shift + step[0] * i as f64;
            if u < bbox[0].1 && xs.partition_point(|x| *x < u) % 2 == 1 && !near.within([u, v]) {
                out.push([u, v]);
            }
        }
    }
    out
}

/// Most lattice seeds of one face.
const MAX_SEEDS: usize = 200_000;

/// Boundary segments bucketed on a square grid (cell = the clearance), for "is this point
/// within the clearance of the boundary" in constant time per point.
struct Clearance {
    cells: HashMap<(i64, i64), Vec<([f64; 2], [f64; 2])>>,
    scale: [f64; 2],
    r: f64,
}

impl Clearance {
    fn new(polys: &[&[[f64; 2]]], scale: [f64; 2], r: f64) -> Clearance {
        let mut cells: HashMap<(i64, i64), Vec<([f64; 2], [f64; 2])>> = HashMap::new();
        if !(r.is_finite() && r > 0.0) {
            return Clearance { cells, scale, r: 0.0 };
        }
        for poly in polys {
            let n = poly.len();
            for k in 0..n {
                let (Some(a), Some(b)) = (poly.get(k), poly.get((k + 1) % n)) else { continue };
                let (a, b) = ([a[0] * scale[0], a[1] * scale[1]], [b[0] * scale[0], b[1] * scale[1]]);
                let cell = |x: f64| (x / r).floor() as i64;
                let (x0, x1) = (cell(a[0].min(b[0])), cell(a[0].max(b[0])));
                let (y0, y1) = (cell(a[1].min(b[1])), cell(a[1].max(b[1])));
                // A segment much longer than the clearance (a straight side of a large face)
                // is checked from every cell of its box; cap that box.
                if (x1 - x0 + 1).saturating_mul(y1 - y0 + 1) > 4096 {
                    continue;
                }
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        cells.entry((x, y)).or_default().push((a, b));
                    }
                }
            }
        }
        Clearance { cells, scale, r }
    }

    fn within(&self, p: [f64; 2]) -> bool {
        if self.r == 0.0 {
            return false;
        }
        let p = [p[0] * self.scale[0], p[1] * self.scale[1]];
        let (cx, cy) = ((p[0] / self.r).floor() as i64, (p[1] / self.r).floor() as i64);
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                let Some(segs) = self.cells.get(&(x, y)) else { continue };
                if segs.iter().any(|(a, b)| dist_to_segment(p, *a, *b) < self.r) {
                    return true;
                }
            }
        }
        false
    }
}

fn dist_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(uv: &[[f64; 2]], tris: &[[u32; 3]]) -> f64 {
        tris.iter()
            .map(|t| {
                let (a, b, c) = (uv[t[0] as usize], uv[t[1] as usize], uv[t[2] as usize]);
                0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]))
            })
            .sum()
    }

    #[test]
    fn square_with_a_hole_keeps_its_boundary() {
        let mut b = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        b.extend([[0.4, 0.4], [0.4, 0.6], [0.6, 0.6], [0.6, 0.4]]);
        let loops = [0..4, 4..8];
        let flat = |u: f64, v: f64| Some((Vec3::new(u, v, 0.0), Some(Vec3::Z)));
        for refine in [false, true] {
            let refine = refine.then_some((Sag { eval: &flat, tol: 1e-3, h: 0.1, turn: None, scale: [2.0, 1.0] }, 2000));
            let label = refine.is_some();
            let Some((extra, tris)) = triangulate(&b, &loops, Fill { seeds: &[[0.2, 0.2], [0.5, 0.5]], refine, shape: true, lenient: false }) else {
                panic!("meshes")
            };
            let mut uv = b.clone();
            uv.extend(extra);
            assert!((area(&uv, &tris) - 0.96).abs() < 1e-12, "refined: {label}");
            // No added point on the boundary: boundary segments stay whole.
            for r in &loops {
                for k in r.clone() {
                    let next = if k + 1 == r.end { r.start } else { k + 1 };
                    let (p, q) = (k as u32, next as u32);
                    let uses =
                        tris.iter().filter(|t| (0..3).any(|e| (t[e] == p && t[(e + 1) % 3] == q) || (t[e] == q && t[(e + 1) % 3] == p))).count();
                    assert_eq!(uses, 1, "segment {p}-{q}");
                }
            }
        }
    }

    #[test]
    fn fill_seeds_do_not_split_original_outer_or_hole_edges() {
        let b = [[0., 0.], [1., 0.], [1., 1.], [0., 1.], [0.25, 0.25], [0.25, 0.75], [0.75, 0.75], [0.75, 0.25]];
        let ranges = [0..4, 4..8]; // outer CCW and hole CW.
        let outer_mid = [0.5, 0.];
        let hole_mid = [0.25, 0.5];
        let valid = [0.125, 0.5];
        let noisy = [outer_mid, hole_mid, valid, valid, b[0]];
        let flat = |u, v| Some((Vec3::new(u, v, 0.), Some(Vec3::Z)));
        for shape in [false, true] {
            let run = |seeds: &[[f64; 2]]| {
                triangulate(
                    &b,
                    &ranges,
                    Fill {
                        seeds,
                        refine: shape.then_some((Sag { eval: &flat, tol: 1e-3, h: 100., turn: None, scale: [2., 1.] }, 0)),
                        shape,
                        lenient: false,
                    },
                )
                .expect("ignoring on-edge seeds must retain a usable region")
            };
            let reference = run(&[valid]);
            let actual = run(&noisy);
            assert_eq!(actual, reference, "seed insertion must not subdivide original outer or hole constraints");
            let mut points = b.to_vec();
            points.extend(&actual.0);
            assert!((area(&points, &actual.1) - 0.75).abs() < 1e-12);
            assert!(actual.0.contains(&valid) && !actual.0.contains(&outer_mid) && !actual.0.contains(&hole_mid));
            for range in &ranges {
                for j in range.clone() {
                    let (p, q) = (j as u32, (if j + 1 == range.end { range.start } else { j + 1 }) as u32);
                    let directed = |a, b| actual.1.iter().filter(|t| (0..3).any(|k| t[k] == a && t[(k + 1) % 3] == b)).count();
                    assert_eq!((directed(p, q), directed(q, p)), (1, 0), "exact directed {p}→{q} boundary");
                }
            }
        }
    }

    #[test]
    fn lattice_seeds_keep_long_hole_boundary_intact() {
        let boundary = [[0., 0.], [8., 0.], [8., 3000.], [0., 3000.], [3., 100.], [3., 2700.], [5., 2700.], [5., 100.]];
        let loops = [0..4, 4..8];
        let generated = lattice([(0., 8.), (0., 3000.)], [1., 1.], &[&boundary[..4], &boundary[4..]], [1., 1.]);
        // A long edge can be beyond the clearance bucket budget. At this
        // even scan row the grid hits exactly x=3 while x=1 is a safe point.
        let v = 1000. * (3_f64.sqrt() * 0.5);
        let interior = [1., v];
        let hole_edge = [3., v];
        let candidates: Vec<_> = generated.into_iter().filter(|p| *p == interior || *p == hole_edge).collect();
        assert!(candidates.contains(&interior), "real lattice must supply the safe sample");
        let run = |seeds: &[[f64; 2]]| triangulate(&boundary, &loops, Fill { seeds, refine: None, shape: false, lenient: false }).unwrap();
        let from_generator = run(&candidates);
        let expected = run(&[interior]);
        assert_eq!(from_generator, expected, "actual lattice must not divide a long hole boundary");
        let mut points = boundary.to_vec();
        points.extend(&from_generator.0);
        assert!((area(&points, &from_generator.1) - 18800.).abs() < 1e-8);
        let original = [4_u32, 5_u32];
        let count = from_generator.1.iter().filter(|t| (0..3).any(|i| t[i] == original[0] && t[(i + 1) % 3] == original[1])).count();
        assert_eq!(count, 1, "entire original directed hole edge must stay one segment");
    }

    #[test]
    fn a_point_on_a_boundary_side_is_not_inserted() {
        let mut cdt = Cdt::new();
        let corners = [[0.0, 0.0], [4.0, 0.0], [4.0, 1.0], [0.0, 1.0]];
        let Ok(handles) = corners.iter().map(|p| cdt.insert(Point2::new(p[0], p[1]))).collect::<Result<Vec<_>, _>>() else { panic!("insert") };
        for k in 0..4 {
            cdt.add_constraint(handles[k], handles[(k + 1) % 4]);
        }
        assert!(!insert_off_boundary(&mut cdt, Point2::new(2.0, 0.0)));
        assert!(!insert_off_boundary(&mut cdt, Point2::new(f64::NAN, 0.5)));
        assert_eq!((cdt.num_constraints(), cdt.num_vertices()), (4, 4));
        assert!(insert_off_boundary(&mut cdt, Point2::new(2.0, 0.5)));
        assert_eq!((cdt.num_constraints(), cdt.num_vertices()), (4, 5));
        assert!(!insert_off_boundary(&mut cdt, Point2::new(2.0, 0.5)));
        assert_eq!((cdt.num_constraints(), cdt.num_vertices()), (4, 5));
    }

    #[test]
    fn asymmetric_interior_bulge_is_not_hidden_by_zero_centroid_error() {
        // Polynomial degree four: exactly flat on the three trim edges and
        // at the centroid, but not inside either side of the diagonal u=v.
        // The old centroid-only interior criterion inserted no points.
        let eval = |u: f64, v: f64| {
            let z = 100.0 * u * v * (1.0 - u - v) * (u - v);
            Some((Vec3::new(u, v, z), None))
        };
        let boundary = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let loops = [0..3];
        let tol = 0.01;
        let sag = Sag { eval: &eval, tol, h: 100.0, turn: None, scale: [1.0, 1.0] };
        assert!(eval(1.0 / 3.0, 1.0 / 3.0).unwrap().0.z.abs() < tol);
        assert!(eval(0.6, 0.2).unwrap().0.z.abs() > tol);
        let Some((extra, tris)) = triangulate(&boundary, &loops, Fill { seeds: &[], refine: Some((sag, 1)), shape: false, lenient: false }) else {
            panic!("meshes")
        };
        assert_eq!(extra.len(), 1, "one actual interior insertion");
        assert_eq!(tris.len(), 3);
        assert!(extra[0][0] > 0.0 && extra[0][1] > 0.0 && extra[0][0] + extra[0][1] < 1.0);
        let mut uv = boundary.to_vec();
        uv.extend(extra);
        assert!((area(&uv, &tris) - 0.5).abs() < 1e-12);
        for (p, q) in [(0, 1), (1, 2), (2, 0)] {
            let uses = tris.iter().filter(|t| t.contains(&p) && t.contains(&q)).count();
            assert_eq!(uses, 1, "shared boundary segment {p}-{q}");
        }
    }

    #[test]
    fn interior_normal_turn_respects_the_existing_sag_floor() {
        let eval = |u: f64, v: f64| {
            let (a, b) = (1.0 - u - v, u - v);
            let z = 100.0 * u * v * a * b;
            let du = 100.0 * v * (a * b + u * (a - b));
            let dv = 100.0 * u * (a * b - v * (a + b));
            Some((Vec3::new(u, v, z), Vec3::new(-du, -dv, 1.0).normalized()))
        };
        let boundary = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let loops = [0..3];
        // Chord tolerance alone cannot request refinement. The corners have
        // identical normals; only the new interior probes detect the turn.
        for (floor, expected) in [(0.01, 1), (2.0, 0)] {
            let turn = Turn { angle: 0.2, floor };
            let sag = Sag { eval: &eval, tol: 10.0, h: 100.0, turn: Some(turn), scale: [1.0, 1.0] };
            let Some((extra, _)) = triangulate(&boundary, &loops, Fill { seeds: &[], refine: Some((sag, 1)), shape: false, lenient: false }) else {
                panic!("meshes")
            };
            assert_eq!(extra.len(), expected, "floor {floor}");
        }
    }

    #[test]
    fn shared_edge_midpoint_is_evaluated_once_and_zero_budget_does_not_sample() {
        use std::cell::Cell;

        let boundary = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let loops = std::slice::from_ref(&(0..4));
        let count = Cell::new(0usize);
        let eval = |u: f64, v: f64| {
            count.set(count.get() + 1);
            Some((Vec3::new(u, v, 0.0), Some(Vec3::Z)))
        };
        for (budget, expected) in [(1, 13), (0, 0)] {
            count.set(0);
            let sag = Sag { eval: &eval, tol: 1e-6, h: 10.0, turn: None, scale: [1.0, 1.0] };
            let fill = Fill { seeds: &[], refine: Some((sag, budget)), shape: false, lenient: false };
            let (extra, tris) = triangulate(&boundary, loops, fill).unwrap();
            assert!(extra.is_empty());
            assert_eq!(tris.len(), 2);
            assert!((area(&boundary, &tris) - 1.0).abs() < 1e-12);
            // Four corners, two centroids, six interior probes and one shared midpoint.
            assert_eq!(count.get(), expected);
        }
    }

    /// Isolate the CDT path from exact-solid construction and downstream rendering.
    /// Copy this fixture to the baseline for an apples-to-apples release comparison.
    #[test]
    #[ignore = "manual release scaled analytic CDT comparison"]
    fn benchmark_scaled_cdt_sampling() {
        use std::cell::Cell;
        use std::time::Instant;

        let boundary = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let loops = std::slice::from_ref(&(0..4));
        for side in [32, 96] {
            let seeds: Vec<[f64; 2]> =
                (1..side).flat_map(|i| (1..side).map(move |j| [f64::from(i) / f64::from(side), f64::from(j) / f64::from(side)])).collect();
            for scale in [1e-6, 1.0, 1e6] {
                let count = Cell::new(0usize);
                let eval = |u: f64, v: f64| {
                    count.set(count.get() + 1);
                    Some((Vec3::new(scale * u, scale * v, scale * (u * u + v * v)), Vec3::new(-2.0 * u, -2.0 * v, 1.0).normalized()))
                };
                let tol = scale * 1e-4;
                let build = || {
                    count.set(0);
                    let sag = Sag { eval: &eval, tol, h: scale, turn: None, scale: [1.0, 1.0] };
                    triangulate(&boundary, loops, Fill { seeds: &seeds, refine: Some((sag, 20_000)), shape: false, lenient: false }).unwrap()
                };
                let _ = build();
                let mut elapsed = Vec::new();
                let mut last = None;
                for _ in 0..3 {
                    let start = Instant::now();
                    let result = build();
                    elapsed.push(start.elapsed().as_secs_f64() * 1000.0);
                    last = Some(result);
                }
                elapsed.sort_by(f64::total_cmp);
                let (extra, tris) = last.unwrap();
                let calls = count.get();
                assert!(extra.len() <= seeds.len() + 20_000);
                let mut uv = boundary.to_vec();
                uv.extend(extra);
                assert!((area(&uv, &tris) - 1.0).abs() < 1e-9);
                // Independent analytic paraboloid gap at a dense barycentric grid.
                let mut gap = 0.0f64;
                for t in &tris {
                    let p = t.map(|i| uv[i as usize]);
                    for i in 0..=8 {
                        for j in 0..=8 - i {
                            let w = [f64::from(i) / 8.0, f64::from(j) / 8.0, f64::from(8 - i - j) / 8.0];
                            let u = (0..3).map(|k| w[k] * p[k][0]).sum::<f64>();
                            let v = (0..3).map(|k| w[k] * p[k][1]).sum::<f64>();
                            let z = (0..3).map(|k| w[k] * (p[k][0] * p[k][0] + p[k][1] * p[k][1])).sum::<f64>();
                            gap = gap.max(scale * (z - u * u - v * v).abs());
                        }
                    }
                }
                println!(
                    "side={side} scale={scale:e} tol={tol:e} p50_ms={:.3} triangles={} eval_calls={calls} sampled_gap={gap:e} gap_over_tol={:.6}",
                    elapsed[1],
                    tris.len(),
                    gap / tol
                );
            }
        }
    }

    /// Run on the same hardware, tolerance and release build on main and the candidate.
    /// Fixture construction and quality sampling are deliberately outside the timed region.
    #[test]
    #[ignore = "manual release tessellation quality and timing comparison"]
    fn benchmark_native_tessellation_quality() {
        use solidcraft_geom::{Loop2, Plane, Vec2};
        use std::time::Instant;

        let box_body = crate::box_solid(Vec3::ZERO, Vec3::new(10.0, 10.0, 4.0)).unwrap();
        let pin = crate::cylinder(Vec3::new(5.0, 5.0, -1.0), Vec3::Z, 2.0, 6.0).unwrap();
        let cross = crate::cylinder(Vec3::new(5.0, -1.0, 2.0), Vec3::Y, 1.0, 12.0).unwrap();
        let cut_box = crate::boolean(&box_body, &pin, crate::BoolOp::Cut).unwrap().unwrap();
        let cut_cyl = crate::boolean(&pin, &cross, crate::BoolOp::Cut).unwrap().unwrap();
        let section = |z: f64, x: f64, w: f64, h: f64| {
            let plane = Plane::new(Vec3::new(x, 0.0, z), Vec3::X, Vec3::Y).unwrap();
            let ring = Loop2::polygon(&[Vec2::new(-w, -h), Vec2::new(w, -h), Vec2::new(w, h), Vec2::new(-w, h)]);
            (plane, ring)
        };
        let loft = crate::loft(&[section(0.0, 0.0, 2.0, 3.0), section(4.0, 1.0, 3.0, 2.0), section(9.0, -1.0, 1.5, 3.0)]).unwrap();
        let cases = [
            ("sphere", crate::sphere(Vec3::ZERO, 5.0).unwrap()),
            ("cylinder", pin),
            ("torus", crate::torus(Vec3::ZERO, 6.0, 1.5).unwrap()),
            ("loft", loft),
            ("box_hole", cut_box),
            ("cross_hole", cut_cyl),
            ("closed_box", box_body),
        ];
        for (name, body) in cases {
            for tol in [0.05, 0.01] {
                let build = || {
                    let turn = Turn { angle: crate::DISPLAY_ANGLE, floor: tol * 1e-3 };
                    let (p, stats) = super::super::plan(&body.solid, tol, Some(turn), body.boundary_tol).unwrap();
                    let mesh = p.evaluate();
                    (p, mesh, stats)
                };
                let _ = build(); // warm up
                let mut elapsed = Vec::new();
                let mut last = None;
                for _ in 0..3 {
                    let start = Instant::now();
                    let result = build();
                    elapsed.push(start.elapsed().as_secs_f64() * 1000.0);
                    last = Some(result);
                }
                elapsed.sort_by(f64::total_cmp);
                let (plan, mesh, stats) = last.unwrap();
                let mut worst_gap = 0.0f64;
                let mut worst_angle = 0.0f64;
                let mut min_angle = 180.0f64;
                let mut samples = 0usize;
                let mut missing = 0usize;
                let mut degenerate = 0usize;
                let mut base = 0usize;
                for face in &plan.faces {
                    let surface = face.surface.and_then(|i| plan.surfaces.get(i as usize));
                    for t in &face.triangles {
                        let uv = t.map(|i| face.uv[i as usize]);
                        let [a, b, c] = t.map(|i| mesh.positions[base + i as usize]);
                        let normal = (b - a).cross(c - a).normalized();
                        if normal.is_none() {
                            degenerate += 1;
                        }
                        for (p, q, r) in [(a, b, c), (b, c, a), (c, a, b)] {
                            if let (Some(u), Some(v)) = ((q - p).normalized(), (r - p).normalized()) {
                                min_angle = min_angle.min(u.dot(v).clamp(-1.0, 1.0).acos().to_degrees());
                            }
                        }
                        // Different interior barycentric weights from the mesher, to
                        // avoid measuring only the points it already tried to satisfy.
                        for (j, k) in [(0.25, 0.25), (0.5, 0.25), (0.25, 0.5), (0.125, 0.375), (0.375, 0.125)] {
                            let q: [f64; 2] = std::array::from_fn(|d| uv[0][d] + j * (uv[1][d] - uv[0][d]) + k * (uv[2][d] - uv[0][d]));
                            let Some(s) = surface else {
                                missing += 1;
                                continue;
                            };
                            if s.derivs(q[0], q[1]).is_none() {
                                missing += 1;
                                continue;
                            }
                            let (p, n) = s.eval(q[0], q[1]);
                            let chord = a + (b - a) * j + (c - a) * k;
                            worst_gap = worst_gap.max(p.dist(chord));
                            if let Some(normal) = normal {
                                let n = if face.flip { -n } else { n };
                                worst_angle = worst_angle.max(normal.dot(n).clamp(-1.0, 1.0).acos().to_degrees());
                            }
                            samples += 1;
                        }
                    }
                    base += face.uv.len();
                }
                // Match exact coordinates as the shared-edge contract requires.
                let mut balance = HashMap::new();
                let key = |i: u32| {
                    let p = mesh.positions[i as usize];
                    [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits(), (p.z + 0.0).to_bits()]
                };
                for t in &mesh.triangles {
                    for i in 0..3 {
                        let (a, b) = (key(t[i]), key(t[(i + 1) % 3]));
                        if a != b {
                            let (edge, sign) = if a < b { ((a, b), 1i64) } else { ((b, a), -1i64) };
                            *balance.entry(edge).or_insert(0i64) += sign;
                        }
                    }
                }
                let unmatched = balance.values().filter(|&&n| n != 0).count();
                println!(
                    "{name} tol={tol} p50_ms={:.3} triangles={} sampled_gap={worst_gap:.6} sampled_angle={worst_angle:.3} min_angle={min_angle:.3} samples={samples} missing={missing} degenerate={degenerate} unmatched_edges={unmatched} {stats:?}",
                    elapsed[1],
                    mesh.triangles.len()
                );
            }
        }
    }

    #[test]
    fn a_long_sliver_boundary_triangulates_in_near_linear_time() {
        // A 27 m long, 10 mm wide face outline with 40 000 nodes (as a malformed B-spline
        // edge produced): inserted in loop order this was quadratic, about half a minute.
        let n = 20_000;
        let out = (0..n).map(|i| i as f64 / n as f64).map(|t| [10.0 + 27_000.0 * t, 6.0 * t.powf(1.5)]);
        let back = (0..n).map(|i| 1.0 - i as f64 / n as f64).map(|t| [10.0 + 27_000.0 * t, 10.0 - 2.0 * (1.0 - t).powi(2)]);
        let b: Vec<[f64; 2]> = out.chain(back).collect();
        let whole = 0..b.len();
        let started = std::time::Instant::now();
        let Some((extra, tris)) = triangulate(&b, std::slice::from_ref(&whole), Fill { seeds: &[], refine: None, shape: false, lenient: false })
        else {
            panic!("meshes")
        };
        let took = started.elapsed();
        // A simple polygon of m nodes and no inner points: m - 2 triangles, every side kept.
        assert!(extra.is_empty());
        assert_eq!(tris.len(), b.len() - 2);
        let sides: std::collections::HashSet<(u32, u32)> = tris.iter().flat_map(|t| (0..3).map(move |k| (t[k], t[(k + 1) % 3]))).collect();
        let m = b.len() as u32;
        assert!((0..m).all(|i| sides.contains(&(i, (i + 1) % m))), "a boundary side is missing or reversed");
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn crossing_loops_are_refused() {
        let b = [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]];
        let whole = std::slice::from_ref(&(0..4));
        assert!(triangulate(&b, whole, Fill { seeds: &[], refine: None, shape: false, lenient: false }).is_none());
    }

    #[test]
    fn lattice_seeds_are_equilateral_and_clear_of_the_boundary() {
        let outer = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let hole = [[4.0, 4.0], [4.0, 6.0], [6.0, 6.0], [6.0, 4.0]];
        let seeds = lattice([(0.0, 10.0), (0.0, 10.0)], [1.0, 1.0], &[&outer, &hole], [1.0, 1.0]);
        assert!(!seeds.is_empty());
        for p in &seeds {
            let clear = |poly: &[[f64; 2]]| (0..4).all(|k| dist_to_segment(*p, poly[k], poly[(k + 1) % 4]) >= 0.5);
            assert!(clear(&outer) && clear(&hole), "{p:?}");
        }
        // Nearest neighbours one side apart, six of them in the open.
        let near = |p: [f64; 2]| seeds.iter().filter(|q| ((q[0] - p[0]).hypot(q[1] - p[1]) - 1.0).abs() < 1e-9).count();
        assert!(seeds.iter().any(|p| near(*p) == 6));
        assert!(seeds.iter().all(|p| seeds.iter().all(|q| p == q || (q[0] - p[0]).hypot(q[1] - p[1]) > 1.0 - 1e-9)));
    }

    #[test]
    fn coordinates_that_underflow_are_taken_as_zero() {
        // A parameter that is zero in exact arithmetic, left at 1e-300 by projection.
        let b = [[1e-300, 0.0], [1.0, -1e-310], [1.0, 1.0], [0.0, 1.0]];
        let whole = std::slice::from_ref(&(0..4));
        let Some((extra, tris)) = triangulate(&b, whole, Fill { seeds: &[], refine: None, shape: false, lenient: false }) else { panic!("meshes") };
        assert!(extra.is_empty());
        assert_eq!(tris.len(), 2);
    }
}
