//! Bounded approximate geometric diagnostics, distinct from index topology.
//! These tests do not certify printability or exact intersection predicates.
use crate::engine::{cancelled, cross, dot, length, sub, validate_mesh};
use crate::mesh_fabrication::signed_volume;
use crate::model::Mesh;
use std::collections::BTreeMap;

mod exact;
mod orthogonal;
pub use exact::triangle_contact;
pub use orthogonal::{OrthogonalOp, inspection, orthogonal_boolean};

type P = [f64; 3];
const TOL: f64 = 1e-8; // model units (mm in the printing workflow)
const MAX_PAIRS: usize = 4_000_000;
const MAX_EXACT_PAIRS: usize = 250_000;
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
                if i.is_multiple_of(512) {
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
    exact: bool,
    stop: &'a dyn Fn() -> bool,
    work: usize,
    candidates: usize,
    hits: usize,
    first: Option<ContactWitness>,
}

/// A bounded diagnostic sample, not the exact intersection point.
#[derive(Clone, Copy, Debug)]
pub struct ContactWitness {
    pub faces: [usize; 2],
    /// Approximate place of the contacting pair (mean of both triangle centroids), in model units.
    pub position: P,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ContactSummary {
    pub count: usize,
    pub first: Option<ContactWitness>,
}

impl ContactSearch<'_> {
    fn tick(&mut self) -> Result<(), String> {
        self.work += 1;
        if self.work.is_multiple_of(512) {
            cancelled(self.stop)?;
        }
        if self.work > MAX_TRAVERSAL_WORK {
            return Err("接触検査の探索上限です。結果は未判定です。".into());
        }
        Ok(())
    }

    fn overlaps(&self, a: Box3, b: Box3) -> bool {
        if self.exact {
            (0..3).all(|j| a.hi[j] >= b.lo[j] && b.hi[j] >= a.lo[j])
        } else {
            a.overlap(b)
        }
    }

    fn pair(&mut self, a: Box3, b: Box3) -> Result<(), String> {
        self.tick()?;
        if !self.overlaps(a, b) {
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
        let limit = if self.exact {
            MAX_EXACT_PAIRS
        } else {
            MAX_PAIRS
        };
        if self.candidates > limit {
            return Err("接触検査の計算上限です。結果は未判定です。".into());
        }
        let a_box = a;
        let b_box = b;
        let a = tri(self.a, a.face);
        let b = tri(self.b, b.face);
        let hit = if self.exact {
            triangle_contact(a, b).ok_or("厳密接触検査: 無効または退化した三角形です。")?
        } else {
            contact(a, b)
        };
        if hit {
            self.hits += 1;
            if self.first.is_none() {
                let centre = |t: [P; 3]| add(add(t[0], t[1]), t[2]);
                self.first = Some(ContactWitness {
                    faces: [a_box.face, b_box.face],
                    position: mul(add(centre(a), centre(b)), 1. / 6.),
                });
            }
        }
        Ok(())
    }

    // Traverse two disjoint subtrees once, splitting the larger subtree first.
    // For distinct meshes, triangle indices are local and never identify adjacency.
    fn between(&mut self, a: &Bvh, b: &Bvh) -> Result<(), String> {
        self.tick()?;
        if !self.overlaps(a.bounds, b.bounds) {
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
        if i.is_multiple_of(512) {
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
    Ok(self_contact_summary(m, stop)?.count)
}

/// Like [`nonadjacent_contacts`], also returning the approximate place of the first contact (mm).
pub fn nonadjacent_contact_site(
    m: &Mesh,
    stop: &dyn Fn() -> bool,
) -> Result<(usize, Option<P>), String> {
    let summary = self_contact_summary(m, stop)?;
    Ok((summary.count, summary.first.map(|w| w.position)))
}

/// Self contact count with the first contacting face pair as a bounded witness.
pub fn self_contact_summary(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<ContactSummary, String> {
    let mut boxes = triangle_boxes(m, stop)?;
    if boxes.is_empty() {
        return Ok(ContactSummary::default());
    }
    let tree = Bvh::build(&mut boxes, 0, stop)?;
    let mut search = ContactSearch {
        a: m,
        b: m,
        a_boxes: &boxes,
        b_boxes: &boxes,
        self_contact: true,
        exact: false,
        stop,
        work: 0,
        candidates: 0,
        hits: 0,
        first: None,
    };
    search.within(&tree)?;
    cancelled(stop)?;
    Ok(ContactSummary {
        count: search.hits,
        first: search.first,
    })
}

/// Count approximate contacting triangle pairs across two independent meshes.
/// Includes coplanar overlap and point/edge contact. Open meshes are allowed.
/// Zero contacts does not distinguish containment from separation and is not a
/// Boolean result. Uses the same SAT tolerance and budgets as self contact.
pub fn mesh_contacts(a: &Mesh, b: &Mesh, stop: &dyn Fn() -> bool) -> Result<usize, String> {
    Ok(part_contact_summary(a, b, stop)?.count)
}

/// Contact count between two parts with the first contacting face pair as a witness.
pub fn part_contact_summary(
    a: &Mesh,
    b: &Mesh,
    stop: &dyn Fn() -> bool,
) -> Result<ContactSummary, String> {
    mesh_contacts_impl(a, b, false, stop)
}

/// Like [`mesh_contacts`], also returning the approximate place of the first contact (mm).
pub fn mesh_contact_site(
    a: &Mesh,
    b: &Mesh,
    stop: &dyn Fn() -> bool,
) -> Result<(usize, Option<P>), String> {
    let summary = mesh_contacts_impl(a, b, false, stop)?;
    Ok((summary.count, summary.first.map(|w| w.position)))
}

/// Certified closed-triangle overlap count for two meshes passing the ordinary
/// mesh validator. No distance tolerance is used in the overlap classification.
/// Open meshes are allowed. Containment and intersection coordinates are not
/// evaluated. The smaller exact-predicate budget fails closed on exhaustion.
pub fn mesh_exact_contacts(a: &Mesh, b: &Mesh, stop: &dyn Fn() -> bool) -> Result<usize, String> {
    Ok(mesh_contacts_impl(a, b, true, stop)?.count)
}

fn mesh_contacts_impl(
    a: &Mesh,
    b: &Mesh,
    exact: bool,
    stop: &dyn Fn() -> bool,
) -> Result<ContactSummary, String> {
    let mut a_boxes = triangle_boxes(a, stop)?;
    let mut b_boxes = triangle_boxes(b, stop)?;
    if exact {
        for mesh in [a, b] {
            for i in 0..mesh.triangles.len() {
                if i.is_multiple_of(512) {
                    cancelled(stop)?;
                }
                if !exact::nondegenerate(tri(mesh, i)) {
                    return Err("厳密接触検査: 退化した三角形です。".into());
                }
            }
        }
    }
    if a_boxes.is_empty() || b_boxes.is_empty() {
        return Ok(ContactSummary::default());
    }
    let a_tree = Bvh::build(&mut a_boxes, 0, stop)?;
    let b_tree = Bvh::build(&mut b_boxes, 0, stop)?;
    let mut search = ContactSearch {
        a,
        b,
        a_boxes: &a_boxes,
        b_boxes: &b_boxes,
        self_contact: false,
        exact,
        stop,
        work: 0,
        candidates: 0,
        hits: 0,
        first: None,
    };
    search.between(&a_tree, &b_tree)?;
    cancelled(stop)?;
    Ok(ContactSummary {
        count: search.hits,
        first: search.first,
    })
}
// A bounded first plane-split kernel. A cut must be transverse to all
// vertices; the cap path accepts zero or one simple section ring per side.
const MAX_SPLIT_FACES: usize = 80_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CutVertex {
    Original(u32),
    Edge(u32, u32),
}

#[derive(Default)]
struct CutSide {
    mesh: Mesh,
    indices: BTreeMap<CutVertex, u32>,
}

impl CutSide {
    fn vertex(&mut self, key: CutVertex, source: &Mesh, distances: &[f64]) -> Result<u32, String> {
        if let Some(&index) = self.indices.get(&key) {
            return Ok(index);
        }
        let p = match key {
            CutVertex::Original(i) => source.vertices[i as usize],
            CutVertex::Edge(i, j) => {
                let a = source.vertices[i as usize];
                let b = source.vertices[j as usize];
                let da = distances[i as usize];
                let db = distances[j as usize];
                let t = da / (da - db);
                if !(0.0 < t && t < 1.0) {
                    return Err("平面切断: 交点を確定できません。".into());
                }
                add(a, mul(sub(b, a), t))
            }
        };
        if self.mesh.vertices.len() >= 250_000 {
            return Err("平面切断: 頂点数が上限を超えました。".into());
        }
        let index = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(p);
        self.indices.insert(key, index);
        Ok(index)
    }

    fn clip(
        &mut self,
        triangle: [u32; 3],
        source: &Mesh,
        distances: &[f64],
        positive: bool,
    ) -> Result<(), String> {
        let inside = |i: u32| (distances[i as usize] > 0.) == positive;
        let mut polygon = [0_u32; 4];
        let mut n = 0;
        // Retain input winding. Both sides compute a crossing vertex in the
        // same canonical source-edge order, even when face order is reversed.
        for k in 0..3 {
            let a = triangle[k];
            let b = triangle[(k + 1) % 3];
            if inside(a) {
                polygon[n] = self.vertex(CutVertex::Original(a), source, distances)?;
                n += 1;
            }
            if inside(a) != inside(b) {
                polygon[n] = self.vertex(CutVertex::Edge(a.min(b), a.max(b)), source, distances)?;
                n += 1;
            }
        }
        for k in 1..n.saturating_sub(1) {
            self.mesh
                .triangles
                .push([polygon[0], polygon[k], polygon[k + 1]]);
        }
        Ok(())
    }
}

fn cap_one_ring(
    mesh: &mut Mesh,
    origin: P,
    normal: P,
    positive: bool,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    if mesh.triangles.is_empty() {
        return Ok(());
    }
    let edges = crate::mesh_tools::edge_map(&mesh.triangles, stop)?;
    let mut next = BTreeMap::new();
    for (i, uses) in edges.values().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        match uses.as_slice() {
            [u] => {
                if [u.from, u.to]
                    .iter()
                    .any(|&v| dot(sub(mesh.vertices[v as usize], origin), normal).abs() > TOL)
                {
                    return Err("平面切断: 切断面以外に開いた辺があります。".into());
                }
                // Cap runs in the opposite direction to the remaining surface.
                if next.insert(u.to, u.from).is_some() {
                    return Err("平面切断: 分岐する境界は未対応です。".into());
                }
                if next.len() > crate::polygon_triangulation::MAX_POLYGON_VERTICES {
                    return Err("平面切断: 断面の頂点数が上限を超えました。".into());
                }
            }
            [a, b] if a.from == b.to && a.to == b.from => {}
            _ => return Err("平面切断: 面の接続が不正です。".into()),
        }
    }
    let Some((&start, _)) = next.first_key_value() else {
        return Ok(());
    };
    let mut ring = Vec::with_capacity(next.len());
    let mut v = start;
    while let Some(w) = next.remove(&v) {
        ring.push(v as usize);
        v = w;
        if v == start {
            break;
        }
    }
    if v != start || !next.is_empty() {
        return Err("平面切断: 複数輪郭・穴付き・開いた断面は未対応です。".into());
    }
    let triangles = crate::polygon_triangulation::triangulate_indexed(&mesh.vertices, &ring, stop)?;
    for t in triangles {
        let [a, b, c] = t.map(|i| mesh.vertices[i]);
        let direction = dot(cross(sub(b, a), sub(c, a)), normal);
        if !direction.is_finite() || (if positive { -direction } else { direction }) <= 0. {
            return Err("平面切断: 断面の向きが不正です。".into());
        }
        mesh.triangles.push(t.map(|i| i as u32));
    }
    Ok(())
}

/// Split a triangular mesh into (positive side, negative side). Empty sides
/// are empty meshes. Without caps, open inputs and multiple section rings
/// are supported; no watertightness is promised. With caps, require a closed
/// oriented positive-volume input and at most one simple ring per side.
/// Distances within TOL (1e-8 model units) are ambiguous and rejected.
/// This is a floating-point transverse cut, not a general mesh Boolean.
pub fn split_by_plane(
    mesh: &Mesh,
    origin: P,
    normal: P,
    cap: bool,
    stop: &dyn Fn() -> bool,
) -> Result<(Mesh, Mesh), String> {
    use crate::mesh_fabrication::{audit, signed_volume};
    validate_mesh(mesh, stop)?;
    cancelled(stop)?;
    if mesh.triangles.is_empty() || mesh.triangles.len() > MAX_SPLIT_FACES {
        return Err("平面切断: 1〜80000 面のメッシュが必要です。".into());
    }
    if origin.iter().any(|x| !x.is_finite() || x.abs() > 1e9)
        || normal.iter().any(|x| !x.is_finite())
    {
        return Err("平面切断: 平面の座標・法線が無効です。".into());
    }
    let scale = normal.iter().map(|x| x.abs()).fold(0., f64::max);
    if scale == 0. {
        return Err("平面切断: 法線がゼロです。".into());
    }
    let normal = normal.map(|x| x / scale);
    let normal = mul(normal, 1. / length(normal));
    let input_volume = if cap {
        let report = audit(mesh, stop)?;
        if !report.closed_oriented()
            || report.duplicate_vertices != 0
            || report.isolated_vertices != 0
            || nonadjacent_contacts(mesh, stop)? != 0
        {
            return Err("平面切断: 閉じた接触のない一貫したメッシュが必要です。".into());
        }
        let volume = signed_volume(mesh, stop)?;
        if volume <= 0. {
            return Err("平面切断: 正の体積が必要です。".into());
        }
        Some(volume)
    } else {
        None
    };
    let mut distances = Vec::with_capacity(mesh.vertices.len());
    for (i, &p) in mesh.vertices.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        let d = dot(sub(p, origin), normal);
        if !d.is_finite() || d.abs() <= TOL {
            return Err("平面切断: 平面上または公差内に頂点があります。".into());
        }
        distances.push(d);
    }
    let mut positive = CutSide::default();
    let mut negative = CutSide::default();
    for (i, &t) in mesh.triangles.iter().enumerate() {
        if i.is_multiple_of(512) {
            cancelled(stop)?;
        }
        positive.clip(t, mesh, &distances, true)?;
        negative.clip(t, mesh, &distances, false)?;
    }
    let (mut positive, mut negative) = (positive.mesh, negative.mesh);
    if cap {
        cap_one_ring(&mut positive, origin, normal, true, stop)?;
        cap_one_ring(&mut negative, origin, normal, false, stop)?;
    }
    validate_mesh(&positive, stop)?;
    validate_mesh(&negative, stop)?;
    if let Some(expected) = input_volume {
        let mut sum = 0.;
        for side in [&positive, &negative] {
            if !side.triangles.is_empty() {
                let volume = signed_volume(side, stop)?;
                if volume <= 0. || nonadjacent_contacts(side, stop)? != 0 {
                    return Err("平面切断: 結果の体積または接触が不正です。".into());
                }
                sum += volume;
            }
        }
        if !sum.is_finite() || (sum - expected).abs() > expected * 1e-8 {
            return Err("平面切断: 切断前後の体積が一致しません。".into());
        }
    }
    cancelled(stop)?;
    Ok((positive, negative))
}

pub(crate) fn ray_triangle(origin: P, d: P, t: [P; 3]) -> Option<f64> {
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
        let (nearest, _) = inward_face_sample(m, i, stop)?;
        minimum = minimum.min(nearest);
    }
    Ok((minimum, samples))
}

/// Largest triangle count accepted by [`wall_distances`].
pub const MAX_WALL_FACES: usize = 100_000;
/// Bounded BVH node visits for one [`wall_distances`] call.
const MAX_WALL_VISITS: usize = 200_000_000;

/// Slab test: does the ray `origin + t * dir` meet the box within `(TOL, limit]`?
fn ray_box(origin: P, dir: P, lo: P, hi: P, limit: f64) -> bool {
    let mut near = TOL;
    let mut far = limit;
    for (((o, d), l), h) in origin.iter().zip(dir).zip(lo).zip(hi) {
        if d.abs() < 1e-15 {
            if *o < l - TOL || *o > h + TOL {
                return false;
            }
        } else {
            let inv = 1. / d;
            let (mut t1, mut t2) = ((l - o) * inv, (h - o) * inv);
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            near = near.max(t1);
            far = far.min(t2);
            if near > far {
                return false;
            }
        }
    }
    true
}

/// Shared state for the sampled wall rays of one [`wall_distances`] call.
struct WallRays<'a> {
    m: &'a Mesh,
    boxes: &'a [Box3],
    tree: &'a Bvh,
    stop: &'a dyn Fn() -> bool,
    visits: usize,
}

impl WallRays<'_> {
    /// Distance to the nearest surface hit along `dir` from `origin`, skipping face `skip`.
    /// `None` when the nearest hit is an entry (the origin is outside material) or nothing is hit.
    fn nearest_exit(&mut self, skip: usize, origin: P, dir: P) -> Result<Option<f64>, String> {
        let mut best = f64::INFINITY;
        let mut exit = false;
        let mut stack: Vec<&Bvh> = vec![self.tree];
        while let Some(node) = stack.pop() {
            self.visits += 1;
            if self.visits.is_multiple_of(4096) {
                cancelled(self.stop)?;
            }
            if self.visits > MAX_WALL_VISITS {
                return Err("肉厚検査の計算上限です。形状を簡略化してください。".into());
            }
            if !ray_box(origin, dir, node.bounds.lo, node.bounds.hi, best) {
                continue;
            }
            if let Some(pair) = &node.children {
                stack.push(&pair[0]);
                stack.push(&pair[1]);
                continue;
            }
            for b in node.faces(self.boxes) {
                if b.face == skip || !ray_box(origin, dir, b.lo, b.hi, best) {
                    continue;
                }
                let u = tri(self.m, b.face);
                if let Some(d) = ray_triangle(origin, dir, u)
                    && d < best
                {
                    best = d;
                    exit = dot(cross(sub(u[1], u[0]), sub(u[2], u[0])), dir) > 0.;
                }
            }
        }
        Ok((best.is_finite() && exit).then_some(best))
    }
}

/// For each triangle, the shortest inward distance to the opposite wall, taken over the
/// centroid and the three edge midpoints of that triangle. `None` when no exit is found.
/// Outward-oriented closed input is expected; the caller checks that. This is a sampled
/// estimate: a thin region that lies inside a large triangle away from these samples
/// can be missed.
pub fn wall_distances(m: &Mesh, stop: &dyn Fn() -> bool) -> Result<Vec<Option<f64>>, String> {
    let n = m.triangles.len();
    if n > MAX_WALL_FACES {
        return Err(format!(
            "三角形数が上限の {MAX_WALL_FACES} を超えるため、肉厚を計算しません。"
        ));
    }
    let mut boxes = triangle_boxes(m, stop)?;
    if boxes.is_empty() {
        return Ok(Vec::new());
    }
    let tree = Bvh::build(&mut boxes, 0, stop)?;
    let mut rays = WallRays {
        m,
        boxes: &boxes,
        tree: &tree,
        stop,
        visits: 0,
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        cancelled(stop)?;
        let t = tri(m, i);
        let normal = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        let len = length(normal);
        if !(len.is_finite() && len > 0.) {
            out.push(None);
            continue;
        }
        let dir = mul(normal, -1. / len);
        let samples = [
            mul(add(add(t[0], t[1]), t[2]), 1. / 3.),
            mul(add(t[0], t[1]), 0.5),
            mul(add(t[1], t[2]), 0.5),
            mul(add(t[2], t[0]), 0.5),
        ];
        let mut best: Option<f64> = None;
        for origin in samples {
            if let Some(d) = rays.nearest_exit(i, origin, dir)? {
                best = Some(best.map_or(d, |b| b.min(d)));
            }
        }
        out.push(best);
    }
    Ok(out)
}

/// Shared centroid-ray implementation. Caller must validate the closed mesh
/// and enforce an aggregate ray/triangle work limit before invoking it.
pub(crate) fn inward_face_sample(
    m: &Mesh,
    i: usize,
    stop: &dyn Fn() -> bool,
) -> Result<(f64, P), String> {
    let n = m.triangles.len();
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
    Ok((nearest, origin))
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
    fn exact_contacts_distinguish_small_gap_from_contact() {
        let mut a = Mesh::default();
        add_triangle(&mut a, [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]]);
        let mut b = a.clone();
        assert_eq!(mesh_exact_contacts(&a, &b, &no).unwrap(), 1);
        for p in &mut b.vertices {
            p[2] = 1e-10;
        }
        assert_eq!(mesh_contacts(&a, &b, &no).unwrap(), 1);
        assert_eq!(mesh_exact_contacts(&a, &b, &no).unwrap(), 0);
        b.vertices = vec![[2., 0., 0.], [3., 0., 0.], [2., 1., 0.]];
        assert_eq!(mesh_exact_contacts(&a, &b, &no).unwrap(), 1);
        b.triangles[0][0] = 99;
        assert!(mesh_exact_contacts(&a, &b, &no).is_err());
        assert!(mesh_exact_contacts(&a, &a, &|| true).is_err());
    }

    #[test]
    fn exact_triangle_contact_analytic_cases() {
        let a = [[0., 0., 0.], [4., 0., 0.], [0., 4., 0.]];
        for (b, expected) in [
            ([[1., 1., 0.], [2., 1., 0.], [1., 2., 0.]], true),
            ([[3., 3., 0.], [4., 3., 0.], [3., 4., 0.]], false),
            ([[1., 1., -1.], [1., 1., 1.], [3., 1., 0.]], true),
            ([[3., 3., -1.], [3., 3., 1.], [4., 3., 0.]], false),
            ([[1., 1., 0.], [1., 1., 1.], [2., 1., 1.]], true),
            ([[1., 0., 0.], [2., 0., 0.], [2., 0., 1.]], true),
            ([[-1., 1., 0.], [3., 1., 0.], [2., 1., 1.]], true),
        ] {
            assert_eq!(triangle_contact(a, b), Some(expected));
            assert_eq!(triangle_contact(b, a), Some(expected));
            assert_eq!(triangle_contact([a[1], a[0], a[2]], b), Some(expected));
        }
        assert_eq!(triangle_contact(a, [[0.; 3]; 3]), None);
        assert_eq!(triangle_contact(a, [[f64::NAN; 3]; 3]), None);
        let tiny = 2_f64.powi(-400);
        let scale = |t: [P; 3]| t.map(|p| p.map(|x| x * tiny));
        assert_eq!(
            triangle_contact(scale(a), scale([[1., 1., -1.], [1., 1., 1.], [3., 1., 0.]])),
            Some(true)
        );
    }

    // Independent integer SAT oracle: it constructs projection axes instead of
    // classifying segment/plane orientations. Coordinates stay in [-12,12].
    type I3 = [i64; 3];

    fn i_sub(a: I3, b: I3) -> I3 {
        std::array::from_fn(|i| a[i] - b[i])
    }

    fn i_cross(a: I3, b: I3) -> I3 {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    fn i_dot(a: I3, b: I3) -> i64 {
        (0..3).map(|i| a[i] * b[i]).sum()
    }

    fn integer_sat(a: [I3; 3], b: [I3; 3]) -> Option<bool> {
        let ea: [I3; 3] = std::array::from_fn(|i| i_sub(a[(i + 1) % 3], a[i]));
        let eb: [I3; 3] = std::array::from_fn(|i| i_sub(b[(i + 1) % 3], b[i]));
        let na = i_cross(ea[0], ea[1]);
        let nb = i_cross(eb[0], eb[1]);
        if na == [0; 3] || nb == [0; 3] {
            return None;
        }
        let mut axes = vec![na, nb];
        for e in ea {
            axes.push(i_cross(na, e));
            for f in eb {
                axes.push(i_cross(e, f));
            }
        }
        for e in eb {
            axes.push(i_cross(nb, e));
        }
        Some(!axes.into_iter().any(|axis| {
            let mut x = a.map(|p| i_dot(p, axis));
            let mut y = b.map(|p| i_dot(p, axis));
            x.sort_unstable();
            y.sort_unstable();
            x[2] < y[0] || y[2] < x[0]
        }))
    }

    #[test]
    fn exact_triangle_contacts_match_integer_sat_oracle() {
        let mut seed = 109_u64;
        let mut point = || {
            std::array::from_fn(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((seed >> 32) % 9) as i64 - 4
            })
        };
        let to_f64 = |t: [I3; 3]| t.map(|p| p.map(|x| x as f64));
        let mut valid = 0;
        for i in 0..2048 {
            let mut a = [point(), point(), point()];
            let mut b = [point(), point(), point()];
            match i % 4 {
                0 => {
                    let plane = |[x, y, _]: I3| [x, y, 2 * x - y];
                    a = a.map(plane);
                    b = b.map(plane);
                }
                1 => b[0] = a[0],
                2 => {
                    b[0] = a[0];
                    b[1] = a[1];
                }
                _ => {}
            }
            let expected = integer_sat(a, b);
            valid += usize::from(expected.is_some());
            let (a, b) = (to_f64(a), to_f64(b));
            assert_eq!(triangle_contact(a, b), expected, "fixture {i}");
            assert_eq!(triangle_contact(b, a), expected, "reversed fixture {i}");
        }
        assert!(valid > 1900);
    }

    #[test]
    fn bvh_overlapping_candidate_limit_fails_closed() {
        let mut m = Mesh::default();
        for _ in 0..2 {
            add_triangle(&mut m, [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]]);
        }
        let tree_boxes = triangle_boxes(&m, &no).unwrap();
        let mut search = ContactSearch {
            a: &m,
            b: &m,
            a_boxes: &tree_boxes,
            b_boxes: &tree_boxes,
            self_contact: false,
            exact: false,
            stop: &no,
            work: 0,
            candidates: MAX_PAIRS,
            hits: 0,
            first: None,
        };
        // Exercise the same guard without executing four million SAT tests.
        assert!(search.pair(tree_boxes[0], tree_boxes[1]).is_err());
        assert_eq!(search.hits, 0);
        search.work = MAX_TRAVERSAL_WORK;
        assert!(search.tick().is_err());
    }

    #[test]
    #[ignore = "Opt-in BVH fixture timing; run in release mode"]
    fn bvh_sliver_stress() {
        for n in [3_200, 32_000] {
            let mut m = Mesh::default();
            for i in 0..n {
                let y = ((i * 1597) % n) as f64 * 2.;
                add_triangle(&mut m, [[0., y, 0.], [100_000., y, 0.], [0., y + 0.5, 0.]]);
            }
            let start = std::time::Instant::now();
            let mut boxes = triangle_boxes(&m, &no).unwrap();
            let tree = Bvh::build(&mut boxes, 0, &no).unwrap();
            let mut search = ContactSearch {
                a: &m,
                b: &m,
                a_boxes: &boxes,
                b_boxes: &boxes,
                self_contact: true,
                exact: false,
                stop: &no,
                work: 0,
                candidates: 0,
                hits: 0,
                first: None,
            };
            search.within(&tree).unwrap();
            assert_eq!(search.hits, 0);
            assert_eq!(search.candidates, 0);
            eprintln!(
                "{n} faces, traversal work {}, narrow pairs {}, {:?}",
                search.work,
                search.candidates,
                start.elapsed()
            );
        }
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
