//! Bounded approximate geometric diagnostics, distinct from index topology.
//! These tests do not certify printability or exact intersection predicates.
use crate::engine::{cancelled, cross, dot, length, sub, validate_mesh};
use crate::mesh_fabrication::signed_volume;
use crate::model::Mesh;

type P = [f64; 3];
const TOL: f64 = 1e-8; // model units (mm in the printing workflow)
const MAX_PAIRS: usize = 4_000_000;
const MAX_RAY_TESTS: usize = 4_000_000;
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: P, s: f64) -> P {
    a.map(|x| x * s)
}
fn tri(m: &Mesh, i: usize) -> [P; 3] {
    m.triangles[i].map(|v| m.vertices[v as usize])
}
fn edges(t: [P; 3]) -> [P; 3] {
    [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])]
}
fn axis_separates(a: [P; 3], b: [P; 3], axis: P) -> bool {
    let l = length(axis);
    if l <= 1e-30 {
        return false;
    }
    let n = mul(axis, 1. / l);
    let origin = a[0];
    let (mut al, mut ah) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut bl, mut bh) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in a {
        let x = dot(sub(v, origin), n);
        al = al.min(x);
        ah = ah.max(x);
    }
    for v in b {
        let x = dot(sub(v, origin), n);
        bl = bl.min(x);
        bh = bh.max(x);
    }
    ah + TOL < bl || bh + TOL < al
}
fn contact(a: [P; 3], b: [P; 3]) -> bool {
    let ea = edges(a);
    let eb = edges(b);
    let na = cross(ea[0], ea[1]);
    let nb = cross(eb[0], eb[1]);
    if axis_separates(a, b, na) || axis_separates(a, b, nb) {
        return false;
    }
    // Edge cross products cover skew triangles. In-plane axes cover coplanar triangles.
    for x in ea {
        if axis_separates(a, b, cross(na, x)) {
            return false;
        }
        for y in eb {
            if axis_separates(a, b, cross(x, y)) {
                return false;
            }
        }
    }
    for y in eb {
        if axis_separates(a, b, cross(nb, y)) {
            return false;
        }
    }
    true
}
#[derive(Clone, Copy)]
struct Box3 {
    lo: P,
    hi: P,
    face: usize,
}
impl Box3 {
    fn overlap(self, other: Self) -> bool {
        (0..3).all(|j| self.hi[j] + TOL >= other.lo[j] && other.hi[j] + TOL >= self.lo[j])
    }
    fn union(self, other: Self) -> Self {
        Self {
            lo: std::array::from_fn(|j| self.lo[j].min(other.lo[j])),
            hi: std::array::from_fn(|j| self.hi[j].max(other.hi[j])),
            face: self.face,
        }
    }
}
fn aabb(t: [P; 3], face: usize) -> Box3 {
    let mut lo = t[0];
    let mut hi = t[0];
    for v in &t[1..] {
        for j in 0..3 {
            lo[j] = lo[j].min(v[j]);
            hi[j] = hi[j].max(v[j]);
        }
    }
    Box3 { lo, hi, face }
}

// Median partition bounds depth even when all triangle centroids coincide.
// Store leaves as ranges into one reordered array; no per-leaf allocation.
const LEAF_SIZE: usize = 4;
const MAX_TRAVERSAL_WORK: usize = 32_000_000;
struct Bvh {
    bounds: Box3,
    start: usize,
    count: usize,
    children: Option<Box<[Bvh; 2]>>,
}

impl Bvh {
    fn build(boxes: &mut [Box3], start: usize, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        cancelled(stop)?;
        let bounds = boxes
            .iter()
            .copied()
            .reduce(Box3::union)
            .ok_or("接触検査: 空のBVHです。")?;
        let count = boxes.len();
        let children = if count > LEAF_SIZE {
            let center = |b: &Box3, j: usize| b.lo[j] * 0.5 + b.hi[j] * 0.5;
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            for (i, b) in boxes.iter().enumerate() {
                if i % 512 == 0 {
                    cancelled(stop)?;
                }
                for j in 0..3 {
                    let c = center(b, j);
                    lo[j] = lo[j].min(c);
                    hi[j] = hi[j].max(c);
                }
            }
            let axis = (0..3)
                .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
                .unwrap_or(0);
            let mid = count / 2;
            boxes.select_nth_unstable_by(mid, |a, b| {
                center(a, axis)
                    .total_cmp(&center(b, axis))
                    .then(a.face.cmp(&b.face))
            });
            let (left, right) = boxes.split_at_mut(mid);
            Some(Box::new([
                Self::build(left, start, stop)?,
                Self::build(right, start + mid, stop)?,
            ]))
        } else {
            None
        };
        Ok(Self {
            bounds,
            start,
            count,
            children,
        })
    }

    fn faces<'a>(&self, boxes: &'a [Box3]) -> &'a [Box3] {
        &boxes[self.start..self.start + self.count]
    }
}

struct ContactSearch<'a> {
    a: &'a Mesh,
    b: &'a Mesh,
    a_boxes: &'a [Box3],
    b_boxes: &'a [Box3],
    self_contact: bool,
    stop: &'a dyn Fn() -> bool,
    work: usize,
    candidates: usize,
    hits: usize,
}

impl ContactSearch<'_> {
    fn tick(&mut self) -> Result<(), String> {
        self.work += 1;
        if self.work % 512 == 0 {
            cancelled(self.stop)?;
        }
        if self.work > MAX_TRAVERSAL_WORK {
            return Err("接触検査の探索上限です。結果は未判定です。".into());
        }
        Ok(())
    }

    fn pair(&mut self, a: Box3, b: Box3) -> Result<(), String> {
        self.tick()?;
        if !a.overlap(b) {
            return Ok(());
        }
        if self.self_contact {
            let u = self.a.triangles[a.face];
            let v = self.b.triangles[b.face];
            if u.iter().any(|x| v.contains(x)) {
                return Ok(());
            }
        }
        self.candidates += 1;
        if self.candidates > MAX_PAIRS {
            return Err("接触検査の計算上限です。結果は未判定です。".into());
        }
        if contact(tri(self.a, a.face), tri(self.b, b.face)) {
            self.hits += 1;
        }
        Ok(())
    }

    // Traverse two disjoint subtrees once, splitting the larger subtree first.
    // For distinct meshes, triangle indices are local and never identify adjacency.
    fn between(&mut self, a: &Bvh, b: &Bvh) -> Result<(), String> {
        self.tick()?;
        if !a.bounds.overlap(b.bounds) {
            return Ok(());
        }
        match (&a.children, &b.children) {
            (Some(ac), Some(_)) if a.count >= b.count => {
                self.between(&ac[0], b)?;
                self.between(&ac[1], b)?;
            }
            (_, Some(bc)) => {
                self.between(a, &bc[0])?;
                self.between(a, &bc[1])?;
            }
            (Some(ac), None) => {
                self.between(&ac[0], b)?;
                self.between(&ac[1], b)?;
            }
            (None, None) => {
                let a_boxes = self.a_boxes;
                let b_boxes = self.b_boxes;
                for &x in a.faces(a_boxes) {
                    for &y in b.faces(b_boxes) {
                        self.pair(x, y)?;
                    }
                }
            }
        }
        Ok(())
    }

    // Every unordered pair occurs either within one child or across its children.
    fn within(&mut self, node: &Bvh) -> Result<(), String> {
        self.tick()?;
        if let Some(children) = &node.children {
            self.within(&children[0])?;
            self.within(&children[1])?;
            self.between(&children[0], &children[1])?;
        } else {
            let boxes = self.a_boxes;
            let faces = node.faces(boxes);
            for (i, &a) in faces.iter().enumerate() {
                for &b in &faces[i + 1..] {
                    self.pair(a, b)?;
                }
            }
        }
        Ok(())
    }
}

fn triangle_boxes(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<Box3>, String> {
    validate_mesh(m, stop)?;
    cancelled(stop)?;
    let mut boxes = Vec::with_capacity(m.triangles.len());
    for i in 0..m.triangles.len() {
        if i % 512 == 0 {
            cancelled(stop)?;
        }
        boxes.push(aabb(tri(m, i), i));
    }
    Ok(boxes)
}

/// Count approximate contacting triangle pairs without shared vertex indices.
/// Returns an error instead of a partial count if a search budget is exhausted.
/// Contacts at edges/points count, even between otherwise separate bodies.
pub fn nonadjacent_contacts(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<usize, String> {
    let mut boxes = triangle_boxes(m, stop)?;
    if boxes.is_empty() {
        return Ok(0);
    }
    let tree = Bvh::build(&mut boxes, 0, stop)?;
    let mut search = ContactSearch {
        a: m,
        b: m,
        a_boxes: &boxes,
        b_boxes: &boxes,
        self_contact: true,
        stop,
        work: 0,
        candidates: 0,
        hits: 0,
    };
    search.within(&tree)?;
    cancelled(stop)?;
    Ok(search.hits)
}

/// Count approximate contacting triangle pairs across two independent meshes.
/// Includes coplanar overlap and point/edge contact. Open meshes are allowed.
/// Zero contacts does not distinguish containment from separation and is not a
/// Boolean result. Uses the same SAT tolerance and budgets as self contact.
pub fn mesh_contacts(a: &Mesh, b: &Mesh, stop: &dyn Fn() -> bool) -> Result<usize, String> {
    let mut a_boxes = triangle_boxes(a, stop)?;
    let mut b_boxes = triangle_boxes(b, stop)?;
    if a_boxes.is_empty() || b_boxes.is_empty() {
        return Ok(0);
    }
    let a_tree = Bvh::build(&mut a_boxes, 0, stop)?;
    let b_tree = Bvh::build(&mut b_boxes, 0, stop)?;
    let mut search = ContactSearch {
        a,
        b,
        a_boxes: &a_boxes,
        b_boxes: &b_boxes,
        self_contact: false,
        stop,
        work: 0,
        candidates: 0,
        hits: 0,
    };
    search.between(&a_tree, &b_tree)?;
    cancelled(stop)?;
    Ok(search.hits)
}
fn ray_triangle(origin: P, d: P, t: [P; 3]) -> Option<f64> {
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let h = cross(d, e2);
    let det = dot(e1, h);
    let scale = length(e1) * length(e2);
    if det.abs() <= scale * 1e-12 {
        return None;
    }
    let s = sub(origin, t[0]);
    let u = dot(s, h) / det;
    if !(-1e-10..=1. + 1e-10).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    if v < -1e-10 || u + v > 1. + 1e-10 {
        return None;
    }
    let dist = dot(e2, q) / det;
    (dist > TOL).then_some(dist)
}
/// Minimum of sampled inward normal ray exit distances, not global minimum wall thickness.
/// Face-index sampling is deterministic but not area-weighted. Very thin, oblique or
/// unsampled walls can be missed. No result on missing or wrongly oriented exits.
pub fn sampled_thickness(
    m: &Mesh,
    requested: usize,
    stop: &dyn Fn() -> bool,
) -> Result<(f64, usize), String> {
    if requested == 0 || requested > 512 {
        return Err("サンプル数は1〜512です。".into());
    }
    if signed_volume(m, stop)? <= 0. {
        return Err("正の向き付き体積が必要です。".into());
    }
    let n = m.triangles.len();
    let samples = requested.min(n);
    if samples.saturating_mul(n) > MAX_RAY_TESTS {
        return Err("肉厚推定の計算上限です。サンプル数を減らしてください。".into());
    }
    let mut minimum = f64::INFINITY;
    for k in 0..samples {
        cancelled(stop)?;
        let i = k * n / samples;
        let t = tri(m, i);
        let origin = mul(add(add(t[0], t[1]), t[2]), 1. / 3.);
        let normal = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let dir = mul(normal, -1. / length(normal));
        let mut nearest = f64::INFINITY;
        let mut exit = false;
        for j in 0..n {
            if j % 512 == 0 {
                cancelled(stop)?;
            }
            if j == i {
                continue;
            }
            let u = tri(m, j);
            if let Some(d) = ray_triangle(origin, dir, u)
                && d < nearest
            {
                nearest = d;
                exit = dot(cross(sub(u[1], u[0]), sub(u[2], u[0])), dir) > 0.;
            }
        }
        if !nearest.is_finite() || !exit {
            return Err("肉厚の出口を確定できません。法線や形状を確認してください。".into());
        }
        minimum = minimum.min(nearest);
    }
    Ok((minimum, samples))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn no() -> bool {
        false
    }
    #[test]
    fn crossing_and_coplanar() {
        let mut m = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [2., 0., 0.],
                [0., 2., 0.],
                [0.5, 0.5, -1.],
                [0.5, 0.5, 1.],
                [1., 1., 0.],
            ],
            triangles: vec![[0, 1, 2], [3, 4, 5]],
        };
        assert_eq!(nonadjacent_contacts(&m, &no).unwrap(), 1);
        m.vertices[3] = [0.5, 0.5, 0.];
        m.vertices[4] = [1., 0.5, 0.];
        m.vertices[5] = [0.5, 1., 0.];
        assert_eq!(nonadjacent_contacts(&m, &no).unwrap(), 1);
        for p in &mut m.vertices[3..] {
            p[2] += 1.;
        }
        assert_eq!(nonadjacent_contacts(&m, &no).unwrap(), 0);
    }
    #[test]
    fn coplanar_aabbs_overlap_but_triangles_do_not() {
        let m = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [2., 0., 0.],
                [0., 2., 0.],
                [1.2, 1.2, 0.],
                [2., 1.2, 0.],
                [1.2, 2., 0.],
            ],
            triangles: vec![[0, 1, 2], [3, 4, 5]],
        };
        assert_eq!(nonadjacent_contacts(&m, &no).unwrap(), 0);
    }
    fn add_triangle(m: &mut Mesh, points: [P; 3]) {
        let i = m.vertices.len() as u32;
        m.vertices.extend(points);
        m.triangles.push([i, i + 1, i + 2]);
    }

    // Enumerate every pair without using the hierarchy; verifies the broad phase
    // and traversal, not an independent oracle for the existing approximate SAT.
    fn brute(a: &Mesh, b: &Mesh, same: bool) -> usize {
        let mut hits = 0;
        for i in 0..a.triangles.len() {
            let start = if same { i + 1 } else { 0 };
            for j in start..b.triangles.len() {
                if same && a.triangles[i].iter().any(|v| b.triangles[j].contains(v)) {
                    continue;
                }
                let x = tri(a, i);
                let y = tri(b, j);
                if aabb(x, i).overlap(aabb(y, j)) && contact(x, y) {
                    hits += 1;
                }
            }
        }
        hits
    }

    #[test]
    fn bvh_matches_exhaustive_pairs_and_permutations() {
        let mut a = Mesh::default();
        let mut b = Mesh::default();
        for i in 0..47 {
            let x = ((i * 17) % 23) as f64 * 0.25;
            let y = ((i * 11) % 19) as f64 * 0.25;
            let z = ((i * 5) % 7) as f64 * 0.2;
            add_triangle(&mut a, [[x, y, z], [x + 1., y, z], [x, y + 1., z]]);
            add_triangle(
                &mut b,
                [[x, y, z - 0.5], [x, y, z + 0.5], [x + 0.75, y + 0.75, z]],
            );
        }
        let expected = brute(&a, &b, false);
        assert!(expected > 0);
        assert_eq!(mesh_contacts(&a, &b, &no).unwrap(), expected);
        assert_eq!(mesh_contacts(&b, &a, &no).unwrap(), expected);
        let self_expected = brute(&a, &a, true);
        assert_eq!(nonadjacent_contacts(&a, &no).unwrap(), self_expected);
        a.triangles.reverse();
        b.triangles.rotate_left(13);
        assert_eq!(mesh_contacts(&a, &b, &no).unwrap(), expected);
        assert_eq!(nonadjacent_contacts(&a, &no).unwrap(), self_expected);
    }

    #[test]
    fn bvh_prunes_long_disjoint_slivers() {
        let mut m = Mesh::default();
        // All X intervals overlap. The old X sweep exceeded its four-million
        // pair budget despite every triangle having a disjoint Y interval.
        for i in 0..3200 {
            let y = ((i * 1597) % 3200) as f64 * 2.;
            add_triangle(&mut m, [[0., y, 0.], [10000., y, 0.], [0., y + 0.5, 0.]]);
        }
        assert_eq!(nonadjacent_contacts(&m, &no).unwrap(), 0);
        let mut distant = m.clone();
        for p in &mut distant.vertices {
            p[2] += 0.1;
        }
        assert_eq!(mesh_contacts(&m, &distant, &no).unwrap(), 0);
    }

    #[test]
    fn cross_mesh_counts_touch_and_does_not_share_index_namespace() {
        let mut a = Mesh::default();
        add_triangle(&mut a, [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]]);
        let mut b = a.clone();
        assert_eq!(mesh_contacts(&a, &b, &no).unwrap(), 1);
        assert_eq!(nonadjacent_contacts(&a, &no).unwrap(), 0);
        b.vertices = vec![[2., 0., 0.], [3., 0., 0.], [2., 1., 0.]];
        assert_eq!(mesh_contacts(&a, &b, &no).unwrap(), 1);
        for p in &mut b.vertices {
            p[2] += 1e-6;
        }
        assert_eq!(mesh_contacts(&a, &b, &no).unwrap(), 0);
        assert_eq!(mesh_contacts(&a, &Mesh::default(), &no).unwrap(), 0);
        b.triangles[0][2] = 99;
        assert!(mesh_contacts(&a, &b, &no).is_err());
        assert!(mesh_contacts(&a, &a, &|| true).is_err());
        assert!(nonadjacent_contacts(&Mesh::default(), &|| true).is_err());
    }

    #[test]
    fn bvh_overlapping_candidate_limit_fails_closed() {
        let mut m = Mesh::default();
        for _ in 0..2001 {
            add_triangle(&mut m, [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]]);
        }
        let tree_boxes = triangle_boxes(&m, &no).unwrap();
        let mut search = ContactSearch {
            a: &m,
            b: &m,
            a_boxes: &tree_boxes,
            b_boxes: &tree_boxes,
            self_contact: false,
            stop: &no,
            work: 0,
            candidates: MAX_PAIRS,
            hits: 0,
        };
        // Exercise the same guard without executing four million SAT tests.
        assert!(search.pair(tree_boxes[0], tree_boxes[1]).is_err());
        assert_eq!(search.hits, 0);
        search.work = MAX_TRAVERSAL_WORK;
        assert!(search.tick().is_err());
    }

    #[test]
    fn slab() {
        let m = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [10., 0., 0.],
                [10., 10., 0.],
                [0., 10., 0.],
                [0., 0., 0.8],
                [10., 0., 0.8],
                [10., 10., 0.8],
                [0., 10., 0.8],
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
        let (w, n) = sampled_thickness(&m, 12, &no).unwrap();
        assert_eq!(n, 12);
        assert!((w - 0.8).abs() < 1e-9);
        assert_eq!(nonadjacent_contacts(&m, &no).unwrap(), 0);
    }
}
